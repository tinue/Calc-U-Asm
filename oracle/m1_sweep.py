#!/usr/bin/env python3
"""M1 gate 1 (PLAN §8.1): every sc61 instruction form with boundary operands, assembled by sc61 and by cuasm
(through `cuasm convert --from sc61`), must give the same bytes, or be refused by both.

Cases, each a one-instruction source at ORG $1000 in sc61 syntax:
- every mnemonic of sc61's own table (aliases included), with operands at 0, the maximum and maximum + 1;
- relative jumps with displacements 0, 1, 255 and 256 in their direction, and 1 in the other;
- `LP` 0, 63, 64; `CAL` 0000, 1FFF, 2000; `CASE1` key and address bounds; `DB`, `DW`, `DL`;
- a negative byte operand (-1).

Disagreements must be on the written allow-list below, each with its reason; any other one fails the gate, and so
does an allow-list entry that no longer occurs.

Frozen (PLAN §8.1, at the PC-1403's switch, 2026-12-07): sc61's answer for every case, its bytes or "refused", is
in oracle/expected/m1_sweep_sc61.txt, and the gate compares cuasm against that file; it needs no sc61. A case
without a line there fails. `--sc61 PATH --write-expected` writes the file again from a running sc61 (the copy
PC-1403-ROM-Dev builds with disasm/tools/build-sc61.sh), until sc61 goes in the cleanup after M3.

Usage: oracle/m1_sweep.py [--cuasm PATH] [--sc61 PATH [--write-expected]] [-v]
"""

import argparse
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
EXPECTED = REPO / "oracle" / "expected" / "m1_sweep_sc61.txt"
ORG = 0x1000

# sc61's table (SC61860.h, Rev 0.04): mnemonic -> operand kind.
NUL = """IX DX IY DY MVW EXW MVB EXB ADN SBN ADW SBW ADB SBB MVWD EXWD MVBD EXBD SRW SLW FILM FILD LDP LDQ LDR CLRA
IXL DXL IYS DYS STP STQ STR PUSH RST DATA MVWP RTN INCI DECI INCA DECA ADM SBM ANMA ORMA INCK DECK INCM DECM INA
NOPW CUP INCP DECP STD MVDM READM MVMP MVMD READ LDPC LDD SWP LDM SL POP OUTA OUTF CDN HALT INCJ DECJ INCB DECB ADCM
SBCM TSMA CPMA INCL DECL INCN DECN INB NOPT SC RC SR LEAVE EXAB EXAM OUTB OUTC CASE CASE2""".split()
IMM8 = """LII LIJ LIA LIB LIDL LIP LIQ WAIT ANIM ORIM TSIM CPIM ANIA ORIA TSIA CPIA TEST ADIM SBIM LIIH ADIA SBIA ANID
ORID TSID CPID""".split()
IMM16 = "LIDP CALL JP JPNZ JPNC JPZ JPC".split()
REL_FWD = "JRNZP JRNCP JRP JRZP JRCP".split()
REL_BACK = "JRNZM JRNCM JRM LOOP JRZM JRCM".split()
CASE1 = "CASE1 SET PTC".split()

# Known disagreements: (source line, what sc61 does, what cuasm does, why).
ALLOW = {
    "CPID $00": "sc61 writes D6 (= TSID), the Ref says D7; the converter writes `tsid`, so the bytes agree",
}
ALLOW_DIFF = {
    # line -> reason; the outcomes may differ
    "LIA -1": "cuasm takes -128..-1 as a byte (two's complement, syntax §5); sc61 refuses negative operands",
}
# sc61 bug: for backward jumps it takes n = 1..256 and writes 256 as 00. The CPU (PC-1403-Ref
# CPU/SC61860-Assembly-Guide.md, [S:SHARP-1350-MLRM p.56]) jumps to address + 1 - n with n = 0..255, so 00 goes to
# the operand byte: sc61 refuses a valid n = 0 and miscodes a 256-byte jump that cannot be written.
for _m in REL_BACK:
    ALLOW_DIFF[f"{_m} ${ORG + 1:04X}"] = "sc61 refuses n = 0 (valid: PC+1-0, the Ref and the MLRM say 0..255)"
    ALLOW_DIFF[f"{_m} ${ORG + 1 - 256:04X}"] = "sc61 writes a 256-byte backward jump as 00, which jumps to PC+1"
# sc61 truncates the CASE1 key silently; cuasm never truncates (syntax §5).
for _m in CASE1:
    ALLOW_DIFF[f"{_m} 256,$0000"] = "sc61 truncates the key 256 to 00; cuasm refuses (no silent truncation)"


def cases():
    out = []
    for m in NUL:
        out.append(f"{m}")
    for m in IMM8:
        out += [f"{m} $00", f"{m} $FF", f"{m} 256"]
    for m in IMM16:
        out += [f"{m} $0000", f"{m} $FFFF"]
    for m in REL_FWD:
        out += [f"{m} ${ORG + 1 + d:04X}" for d in (0, 1, 255, 256, -1)]
    for m in REL_BACK:
        out += [f"{m} ${ORG + 1 - d:04X}" for d in (0, 1, 255, 256, -1)]
    out += ["LP 0", "LP 63", "LP 64", "CAL $0000", "CAL $1FFF", "CAL $2000"]
    for m in CASE1:
        out += [f"{m} 0,$0000", f"{m} 255,$FFFF", f"{m} 256,$0000"]
    out += ["DB $00,$FF", "DB 256", "DW $1234", "DW $FFFF", "DL $41,$1234", "DL 256,$1234", "LIA -1"]
    return out


def sc61(tool, d: Path, line: str):
    src = d / "s.asm"
    src.write_text(f"        ORG ${ORG:04X}\n        {line}\n")
    binf = d / "s.bin"
    binf.unlink(missing_ok=True)
    r = subprocess.run([tool, "s.asm", "/b"], cwd=d, capture_output=True, text=True, errors="replace")
    if "NO ERRORS" in r.stdout and binf.exists():
        return binf.read_bytes()
    return None


def read_expected() -> dict:
    """line -> bytes, or None for refused."""
    out = {}
    for row in EXPECTED.read_text().splitlines():
        if not row or row.startswith("#"):
            continue
        line, ans = row.split("\t")
        out[line] = None if ans == "refused" else bytes.fromhex(ans)
    return out


def write_expected(answers: dict):
    EXPECTED.parent.mkdir(exist_ok=True)
    rows = ["# sc61 Rev 0.04's answer per oracle/m1_sweep.py case (source line, TAB, bytes in hex or `refused`),",
            "# frozen at the PC-1403's switch to cuasm (PLAN §8.1). Written by m1_sweep.py --sc61 PATH --write-expected."]
    rows += [f"{line}\t{b.hex().upper() if b is not None else 'refused'}" for line, b in answers.items()]
    EXPECTED.write_text("\n".join(rows) + "\n")


def cuasm(tool, d: Path, line: str):
    src = d / "c.asm"
    src.write_text(f"        ORG ${ORG:04X}\n        {line}\n")
    conv = d / "n.asm"
    r = subprocess.run([tool, "convert", "--from", "sc61", str(src), "-o", str(conv)], capture_output=True, text=True)
    if r.returncode != 0:
        return None, "convert: " + r.stderr.strip().splitlines()[0]
    binf = d / "n.bin"
    binf.unlink(missing_ok=True)
    r = subprocess.run([tool, str(conv), "-o", str(binf)], capture_output=True, text=True)
    if r.returncode != 0:
        return None, r.stderr.strip().splitlines()[0]
    return binf.read_bytes(), ""


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--sc61", help="ask this sc61 instead of the expected file")
    ap.add_argument("--write-expected", action="store_true", help="with --sc61: write its answers to the expected file")
    ap.add_argument("-v", action="store_true", help="print every case")
    args = ap.parse_args()
    if args.write_expected and not args.sc61:
        ap.error("--write-expected needs --sc61")
    if args.sc61 and not Path(args.sc61).exists():
        print(f"{args.sc61} missing: run PC-1403-ROM-Dev/disasm/tools/build-sc61.sh", file=sys.stderr)
        return 2
    expected = None if args.sc61 else read_expected()
    answers = {}

    d = Path(tempfile.mkdtemp(prefix="cuasm-sweep-"))
    bad, seen_allow, n_same, n_refused = 0, set(), 0, 0
    try:
        for line in cases():
            if expected is not None and line not in expected:
                bad += 1
                print(f"! {line:22} not in {EXPECTED.relative_to(REPO)}")
                continue
            old = expected[line] if expected is not None else sc61(args.sc61, d, line)
            answers[line] = old
            new, why = cuasm(args.cuasm, d, line)
            fmt = lambda b: b.hex().upper() if b is not None else "refused"  # noqa: E731
            if old == new:
                if line in ALLOW:
                    seen_allow.add(line)
                n_same += old is not None
                n_refused += old is None
                if args.v:
                    print(f"  {line:22} {fmt(old)}")
            elif line in ALLOW_DIFF:
                seen_allow.add(line)
                print(f"  {line:22} sc61 {fmt(old)}, cuasm {fmt(new)}  (allowed: {ALLOW_DIFF[line]})")
            else:
                bad += 1
                print(f"! {line:22} sc61 {fmt(old)}, cuasm {fmt(new)}  {why}")
    finally:
        shutil.rmtree(d)
    if args.write_expected:
        write_expected(answers)
        print(f"wrote {EXPECTED.relative_to(REPO)} ({len(answers)} cases)")
    stale = (set(ALLOW) | set(ALLOW_DIFF)) - seen_allow
    for s in sorted(stale):
        print(f"! allow-list entry `{s}` did not occur")
    total = len(cases())
    print(f"{total} cases: {n_same} same bytes, {n_refused} refused by both, "
          f"{len(seen_allow & set(ALLOW_DIFF))} allowed differences, {bad} disagreements")
    return 0 if bad == 0 and not stale else 1


if __name__ == "__main__":
    sys.exit(main())
