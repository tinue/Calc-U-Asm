#!/usr/bin/env python3
"""M2 gate 1 (PLAN §8.1): every LH5801 instruction form with boundary operands, assembled by sdaslh5801 (+ sdld) and
by cuasm, must give the same bytes, or be refused by both.

Cases, each a one-instruction source at 0x4000; operands are plain numbers, so the line is the same in both syntaxes
(sdas gets `.area CODE (ABS)` + `.org`, cuasm `.cpu lh5801` + `.org`), except a branch target: `$ + k` for cuasm,
`. + k` for sdas, which refuses a number there ("Branches Must Target A Symbol In The Same Area"):
- every row of tables/lh5801.toml (the undocumented V rows too: sdas lacks them), with each value operand at 0, its
  maximum and maximum + 1, and -1 for a byte;
- branches with distances 0, 1, 255 and 256 from the next instruction, forward and backward;
- `vej` with every even vector C0..F6, and C1, BE, F8.

Disagreements must be on the written allow-list below, each with its reason; any other one fails the gate, and so
does an allow-list entry that no longer occurs.

sdas's answer for every case is kept in oracle/expected/m2_sweep_sdas.txt; the gate compares cuasm against that
file and needs no sdas. A case without a line there fails. `--sdas DIR --write-expected` writes the file again from
the sdaslh5801 and sdld in DIR (the SDK's toolchain/bin), until sdas goes in the cleanup after M3.

Usage: oracle/m2_sweep.py [--cuasm PATH] [--sdas DIR [--write-expected]] [-v]
"""

import argparse
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
EXPECTED = REPO / "oracle" / "expected" / "m2_sweep_sdas.txt"
TABLE = REPO / "tables" / "lh5801.toml"
ORG = 0x4000

ROW = re.compile(r'page = 0x(\w+), code = 0x(\w+),(?: last = 0x\w+,)? mnem = "(\w+)", ops = "([^"]*)"'
                 r'(?:, dir = "(\w+)")?(, undoc = true)?')

UNDOC_WHY = "an undocumented V-register opcode: sdaslh5801 does not know it, cuasm has it (lh5801.py's UNDOC)"
# Known disagreements, line -> reason. Filled from the rows below and the cases that follow.
ALLOW = {}
# sdas truncates an out-of-range byte or word silently on most forms (0x100 -> 00, 0x10000 -> 0000) and refuses it
# on others; cuasm never truncates (syntax §5). A case with a maximum + 1 operand may differ in exactly that way:
# sdas wrote bytes, cuasm refused with "does not fit".
TRUNC_WHY = "sdas truncates the out-of-range value silently; cuasm refuses (no silent truncation, syntax §5)"
TRUNC = re.compile(r"(?<![0-9A-Fa-fx])(0x100|0x10000|256)(?![0-9A-Fa-f])")


def rows():
    out = []
    for m in ROW.finditer(TABLE.read_text()):
        page, code, mnem, ops, dir_, undoc = m.groups()
        ops = [o.strip() for o in ops.split(",") if o.strip()]
        out.append((int(page, 16), int(code, 16), mnem, ops, dir_, bool(undoc)))
    return out


def size(page, ops):
    return 1 + (page == 0xFD) + sum({"imm8": 1, "vec": 1, "rel": 1, "imm16": 2, "(abs)": 2, "#(abs)": 2}.get(o, 0)
                                    for o in ops)


def variants(page, ops, dir_):
    """Operand texts for one row: every value operand at its bounds, the others at a middle value."""
    n = size(page, ops)
    mid = {"imm8": "0x5A", "vec": "0x3E", "imm16": "0x1234", "(abs)": "(0x789A)", "#(abs)": "#(0x789A)"}
    bounds = {"imm8": ["0x00", "0xFF", "0x100", "-1"], "vec": ["0x00", "0xFF", "0x100"],
              "imm16": ["0x0000", "0xFFFF", "0x10000"], "(abs)": ["(0x0000)", "(0xFFFF)", "(0x10000)"],
              "#(abs)": ["#(0x0000)", "#(0xFFFF)", "#(0x10000)"]}
    sign = -1 if dir_ == "back" else 1
    rel = lambda k: f"$ {'-' if k < 0 else '+'} {abs(k)}"  # sdas: `.` (it refuses a number as a branch target)
    bounds["rel"] = [rel(n + sign * d) for d in (0, 1, 255, 256)] + [rel(n - sign)]
    mid["rel"] = rel(n + sign * 0x12)
    out = []
    for i, o in enumerate(ops):
        for b in bounds.get(o, []):
            out.append(", ".join(b if j == i else mid.get(p, p) for j, p in enumerate(ops)))
    return out or [", ".join(mid.get(p, p) for p in ops)]


def cases():
    out = []
    for page, code, mnem, ops, dir_, undoc in rows():
        if ops == ["vej"]:
            out += [f"vej 0x{v:02X}" for v in [*range(0xC0, 0xF8, 2), 0xC1, 0xBE, 0xF8]]
            continue
        for v in variants(page, ops, dir_):
            line = f"{mnem} {v}".strip()
            if line not in out:
                out.append(line)
            if undoc and not TRUNC.search(line):  # out of range: both refuse
                ALLOW[line] = UNDOC_WHY
    out += [".db 0x00, 0xFF", ".db 256", ".dw 0x1234", ".dw 0xFFFF"]
    return out


def sdas(bindir: Path, d: Path, line: str):
    (d / "s.asm").write_text(f"\t.area CODE (ABS)\n\t.org 0x{ORG:04X}\n\t{line.replace('$', '.')}\n")
    for f in ("s.rel", "s.ihx"):
        (d / f).unlink(missing_ok=True)
    r = subprocess.run([str(bindir / "sdaslh5801"), "-plosgff", "s.asm"], cwd=d, capture_output=True, text=True,
                       encoding="latin-1")
    if r.returncode != 0 or not (d / "s.rel").exists():
        return None
    (d / "s.lnk").write_text("-muwx\n-i s\ns.rel\n\n-e\n")
    r = subprocess.run([str(bindir / "sdld"), "-nf", "s"], cwd=d, capture_output=True, text=True, encoding="latin-1")
    if r.returncode != 0 or not (d / "s.ihx").exists():
        return None
    mem = {}
    for row in (d / "s.ihx").read_text().splitlines():
        if row.startswith(":") and row[7:9] == "00":
            n, a = int(row[1:3], 16), int(row[3:7], 16)
            for i in range(n):
                mem[a + i] = int(row[9 + 2 * i:11 + 2 * i], 16)
    return bytes(mem.get(a, 0xFF) for a in range(min(mem), max(mem) + 1)) if mem else b""


def cuasm(tool, d: Path, line: str):
    (d / "c.asm").write_text(f".cpu lh5801\n.org 0x{ORG:04X}\n        {line}\n")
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
    rows_ = ["# sdaslh5801 + sdld's answer per oracle/m2_sweep.py case (source line, TAB, bytes in hex or `refused`).",
             "# Written by m2_sweep.py --sdas DIR --write-expected; frozen at the PC-1500's switch to cuasm (PLAN §8.1)."]
    rows_ += [f"{line}\t{b.hex().upper() if b is not None else 'refused'}" for line, b in answers.items()]
    EXPECTED.write_text("\n".join(rows_) + "\n")


def run_all(fn, items):
    """fn(tmpdir, item) for every item, in parallel, each worker with its own directory."""
    def chunk(part):
        with tempfile.TemporaryDirectory() as d:
            return [fn(Path(d), it) for it in part]
    parts = [items[i::8] for i in range(8)]
    with ThreadPoolExecutor(8) as ex:
        results = list(ex.map(chunk, parts))
    out = {}
    for part, res in zip(parts, results):
        out.update(zip(part, res))
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--sdas", help="the directory of sdaslh5801 and sdld, asked instead of the expected file")
    ap.add_argument("--write-expected", action="store_true")
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    if a.write_expected and not a.sdas:
        ap.error("--write-expected needs --sdas")
    lines = cases()
    if a.sdas:
        bindir = Path(a.sdas).resolve()
        theirs = run_all(lambda d, l: sdas(bindir, d, l), lines)
        if a.write_expected:
            write_expected(theirs)
    else:
        theirs = read_expected()
    ours = run_all(lambda d, l: cuasm(a.cuasm, d, l), lines)
    bad, used = 0, set()
    for line in lines:
        if line not in theirs:
            print(f"MISSING  {line}: no sdas answer in {EXPECTED.name} (run with --sdas DIR --write-expected)")
            bad += 1
            continue
        t, (o, why) = theirs[line], ours[line]
        same = t == o
        fmt = lambda b: "refused" if b is None else b.hex().upper()
        truncated = t is not None and o is None and "does not fit" in why and TRUNC.search(line)
        if not same and truncated:
            if a.v:
                print(f"allowed  {line}: sdas {fmt(t)}, cuasm refused ({TRUNC_WHY})")
        elif not same and line in ALLOW:
            used.add(line)
            if a.v:
                print(f"allowed  {line}: sdas {fmt(t)}, cuasm {fmt(o)} ({ALLOW[line]})")
        elif not same:
            bad += 1
            print(f"DIFFER   {line}: sdas {fmt(t)}, cuasm {fmt(o)} {why}")
        elif a.v:
            print(f"same     {line}: {fmt(o)}")
    for line in sorted(set(ALLOW) - used):
        print(f"UNUSED   allow-list entry `{line}`: the outcomes agree now")
        bad += 1
    print(f"gate 1: {len(lines)} cases, {bad} disagreement(s) outside the allow-list ({len(used)} allowed)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
