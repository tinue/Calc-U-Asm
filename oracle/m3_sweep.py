#!/usr/bin/env python3
"""M3 gate 1 (PLAN §8.1): every Z80 instruction form with boundary operands, assembled by zasm and by cuasm, must
give the same bytes, or be refused by both. No corpus covers the Z80 table fully, so this sweep is its main proof.

Cases, each a one-instruction source at 0x4000; operands are plain numbers and `$`, so the line is the same in both
syntaxes (zasm gets `org 4000h`, cuasm `.cpu z80` + `.org`):
- every row of tables/z80.toml, with each value operand at its bounds and one beyond: a byte 0, 0xFF, 0x100, -1,
  -128, -129; a word 0, 0xFFFF, 0x10000, -1; a port (0), (0xFF), (0x100); an address (0), (0xFFFF), (0x10000);
  a displacement (ix), (ix + 0), (ix + 127), (ix + 128), (ix - 128), (ix - 129); a relative jump at distances 0,
  1, 127, 128, -1, -128, -129 from the next instruction; every bit number and 8; every `rst` target, 0x40 and
  1..7; `im` 0..3;
- spellings and undocumented forms zasm takes and cuasm does not (the allow-list below says why).

Disagreements must be on the written allow-list, each with its reason; any other one fails the gate, and so does an
allow-list entry that no longer occurs.

zasm's answer for every case is kept in oracle/expected/m3_sweep_zasm.txt; the gate compares cuasm against that
file and needs no zasm. A case without a line there fails. `--zasm PATH --write-expected` writes the file again
from that zasm (the SDK's toolchain/bin/zasm), until zasm goes in the cleanup after M3.

Usage: oracle/m3_sweep.py [--cuasm PATH] [--zasm PATH [--write-expected]] [-v]
"""

import argparse
import re
import subprocess
import sys
import tomllib
from pathlib import Path

from m2_sweep import run_all

REPO = Path(__file__).resolve().parent.parent
EXPECTED = REPO / "oracle" / "expected" / "m3_sweep_zasm.txt"
TABLE = REPO / "tables" / "z80.toml"
ORG = 0x4000

# Known disagreements, line -> reason.
ALLOW = {}
# zasm truncates an out-of-range byte silently (-129 -> 7F), cuasm refuses (no silent truncation, syntax §5).
TRUNC_WHY = "zasm truncates the out-of-range value silently; cuasm refuses (no silent truncation, syntax §5)"
TRUNC = re.compile(r"(?<![\w$])-129\b")

SPELLING = "zasm also takes this spelling; cuasm takes Zilog's only (UM0080)"
UNDOC = "undocumented: zasm takes it, cuasm only behind `.cpu z80u` (not built yet; the corpus uses none)"
RST_N = "zasm takes `rst 1..7` as `rst 8*n`; cuasm takes the target address only, as Zilog writes it"
EXTRA = {
    "sub a, b": SPELLING, "and a, b": SPELLING, "xor a, (hl)": SPELLING, "or a, 5": SPELLING, "cp a, c": SPELLING,
    "ex hl, de": SPELLING, "jp (ix + 0)": SPELLING,
    "ld ixh, 5": UNDOC, "ld a, iyl": UNDOC, "sll b": UNDOC, "in (c)": UNDOC, "in f, (c)": UNDOC,
    "out (c), 0": UNDOC,
}


def rows():
    out = []
    for r in tomllib.loads(TABLE.read_text())["op"]:
        ops = [o.strip() for o in r.get("ops", "").split(",") if o.strip()]
        out.append((r["prefix"], r["code"], r["mnem"], ops))
    return out


def size(prefix, ops):
    pre = 0 if prefix == 0 else 1 if prefix <= 0xFF else 2
    return pre + 1 + sum({"n": 1, "(n)": 1, "rel": 1, "(ix+d)": 1, "(iy+d)": 1, "nn": 2, "(nn)": 2}.get(o, 0)
                         for o in ops)


def variants(prefix, ops):
    """Operand texts for one row: every value operand at its bounds, the others at a middle value."""
    n = size(prefix, ops)
    rel = lambda d: f"$ {'-' if n + d < 0 else '+'} {abs(n + d)}"
    mid = {"n": "0x5A", "nn": "0x1234", "(n)": "(0x40)", "(nn)": "(0x789A)", "rel": rel(0x12), "bit": "5",
           "rst": "0x20", "im": "1"}
    bounds = {"n": ["0x00", "0xFF", "0x100", "-1", "-128", "-129"], "nn": ["0x0000", "0xFFFF", "0x10000", "-1"],
              "(n)": ["(0x00)", "(0xFF)", "(0x100)"], "(nn)": ["(0x0000)", "(0xFFFF)", "(0x10000)"],
              "rel": [rel(d) for d in (0, 1, 127, 128, -1, -128, -129)], "bit": [str(b) for b in range(9)],
              "rst": [f"0x{v:02X}" for v in range(0, 0x48, 8)] + [str(v) for v in range(1, 8)], "im": ["0", "1", "2", "3"]}
    for x in ("ix", "iy"):
        mid[f"({x}+d)"] = f"({x} + 0x12)"
        bounds[f"({x}+d)"] = [f"({x})", f"({x} + 0)", f"({x} + 127)", f"({x} + 128)", f"({x} - 128)", f"({x} - 129)"]
    out = []
    for i, o in enumerate(ops):
        for b in bounds.get(o, []):
            out.append(", ".join(b if j == i else mid.get(p, p) for j, p in enumerate(ops)))
    return out or [", ".join(mid.get(p, p) for p in ops)]


def cases():
    out = []
    for prefix, code, mnem, ops in rows():
        for v in variants(prefix, ops):
            line = f"{mnem} {v}".strip()
            if line not in out:
                out.append(line)
            if mnem == "rst" and re.fullmatch(r"rst [1-7]", line):
                ALLOW[line] = RST_N
    for line, why in EXTRA.items():
        out.append(line)
        ALLOW[line] = why
    out += [".db 0x00, 0xFF", ".db 256", ".dw 0x1234", ".dw 0xFFFF"]
    return out


def zasm(tool, d: Path, line: str):
    zline = line.replace(".db", "defb").replace(".dw", "defw")
    (d / "z.asm").write_text(f"\torg 0x{ORG:04X}\n\t{zline}\n")
    out = d / "z.bin"
    out.unlink(missing_ok=True)
    r = subprocess.run([tool, "-l0", "-v0", str(d / "z.asm"), "-o", str(out)], capture_output=True)
    if r.returncode != 0 or not out.exists():
        return None
    return out.read_bytes()


def cuasm(tool, d: Path, line: str):
    (d / "c.asm").write_text(f".cpu z80\n.org 0x{ORG:04X}\n        {line}\n")
    out = d / "c.bin"
    out.unlink(missing_ok=True)
    r = subprocess.run([tool, str(d / "c.asm"), "-o", str(out)], capture_output=True, text=True)
    if r.returncode != 0:
        return None, r.stderr.strip().splitlines()[0]
    return out.read_bytes(), ""


def read_expected() -> dict:
    out = {}
    for row in EXPECTED.read_text().splitlines():
        if row and not row.startswith("#"):
            line, ans = row.split("\t")
            out[line] = None if ans == "refused" else bytes.fromhex(ans)
    return out


def write_expected(answers: dict):
    rows_ = ["# zasm's answer per oracle/m3_sweep.py case (source line, TAB, bytes in hex or `refused`).",
             "# Written by m3_sweep.py --zasm PATH --write-expected; frozen at the PC-1600's switch to cuasm (PLAN §8.1)."]
    rows_ += [f"{line}\t{b.hex().upper() if b is not None else 'refused'}" for line, b in answers.items()]
    EXPECTED.write_text("\n".join(rows_) + "\n")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--zasm", help="the zasm to ask instead of the expected file")
    ap.add_argument("--write-expected", action="store_true")
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    if a.write_expected and not a.zasm:
        ap.error("--write-expected needs --zasm")
    lines = cases()
    if a.zasm:
        tool = str(Path(a.zasm).resolve())
        theirs = run_all(lambda d, l: zasm(tool, d, l), lines)
        if a.write_expected:
            write_expected(theirs)
    else:
        theirs = read_expected()
    ours = run_all(lambda d, l: cuasm(a.cuasm, d, l), lines)
    bad, used = 0, set()
    fmt = lambda b: "refused" if b is None else b.hex().upper()
    for line in lines:
        if line not in theirs:
            print(f"MISSING  {line}: no zasm answer in {EXPECTED.name} (run with --zasm PATH --write-expected)")
            bad += 1
            continue
        t, (o, why) = theirs[line], ours[line]
        same = t == o
        truncated = t is not None and o is None and "not" in why and TRUNC.search(line)
        if not same and truncated:
            if a.v:
                print(f"allowed  {line}: zasm {fmt(t)}, cuasm refused ({TRUNC_WHY})")
        elif not same and line in ALLOW:
            used.add(line)
            if a.v:
                print(f"allowed  {line}: zasm {fmt(t)}, cuasm {fmt(o)} ({ALLOW[line]})")
        elif not same:
            bad += 1
            print(f"DIFFER   {line}: zasm {fmt(t)}, cuasm {fmt(o)} {why}")
        elif a.v:
            print(f"same     {line}: {fmt(o)}")
    for line in sorted(set(ALLOW) - used):
        print(f"UNUSED   allow-list entry `{line}`: the outcomes agree now")
        bad += 1
    print(f"gate 1: {len(lines)} cases, {bad} disagreement(s) outside the allow-list ({len(used)} allowed)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
