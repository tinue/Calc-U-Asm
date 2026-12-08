#!/usr/bin/env python3
"""M2 gate 1 (PLAN §8.1): every LH5801 instruction form with boundary operands, assembled by sdaslh5801 (+ sdld) and
by cuasm, must give the same bytes, or be refused by both.

Cases, each a one-instruction source at 0x4000; operands are plain numbers, so the line is the same in both syntaxes
(sdas gets `.area CODE (ABS)` + `.org`, cuasm `.cpu lh5801` + `.org`), except a branch target: `$ + k` for cuasm,
`. + k` for sdas, which refuses a number there ("Branches Must Target A Symbol In The Same Area"):
- every row of tables/lh5801.toml (the undocumented rows too: sdas lacks them), with each value operand at 0, its
  maximum and maximum + 1, and -1 for a byte;
- branches with distances 0, 1, 255 and 256 from the next instruction, forward and backward;
- `vej` with every even vector C0..FE (F8..FE undocumented: sdas refuses them), and C1, BE.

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
import tomllib
from pathlib import Path

from common import CUASM, REPO, compare, cuasm_case, read_expected, run_all, write_expected
from m2_gate4 import ihx_image

EXPECTED = REPO / "oracle" / "expected" / "m2_sweep_sdas.txt"
TABLE = REPO / "tables" / "lh5801.toml"
ORG = 0x4000


UNDOC_WHY = "an undocumented V-register opcode: sdaslh5801 does not know it, cuasm has it (lh5801.py's UNDOC)"
VEJ_WHY = ("an undocumented vej vector (F8..FE, Jeff Birt's tables, Calc-U-1600's core): sdaslh5801 does not know "
           "it, cuasm has it (lh5801.py's UNDOC)")
# Known disagreements, line -> reason. Filled from the rows below and the cases that follow.
ALLOW = {}
# sdas truncates an out-of-range byte or word silently on most forms (0x100 -> 00, 0x10000 -> 0000) and refuses it
# on others; cuasm never truncates (syntax §5). A case with a maximum + 1 operand may differ in exactly that way:
# sdas wrote bytes, cuasm refused with "does not fit".
TRUNC_WHY = "sdas truncates the out-of-range value silently; cuasm refuses (no silent truncation, syntax §5)"
TRUNC = re.compile(r"(?<![0-9A-Fa-fx])(0x100|0x10000|256)(?![0-9A-Fa-f])")


def rows():
    out = []
    for r in tomllib.loads(TABLE.read_text())["op"]:
        ops = [o.strip() for o in r.get("ops", "").split(",") if o.strip()]
        out.append((r["page"], r["code"], r["mnem"], ops, r.get("dir"), r.get("undoc", False)))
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
            if undoc:                   # the second range row (F8..FE): its cases come with the first
                continue
            out += [f"vej 0x{v:02X}" for v in [*range(0xC0, 0x100, 2), 0xC1, 0xBE]]
            ALLOW.update({f"vej 0x{v:02X}": VEJ_WHY for v in range(0xF8, 0x100, 2)})
            continue
        for v in variants(page, ops, dir_):
            line = f"{mnem} {v}".strip()
            if line not in out:
                out.append(line)
            if undoc and not TRUNC.search(line):  # out of range: both refuse
                ALLOW[line] = UNDOC_WHY
    out += [".db 0x00, 0xFF", ".db 256", ".dw 0x1234", ".dw 0xFFFF"]
    return out


HEADER = ["# sdaslh5801 + sdld's answer per oracle/m2_sweep.py case (source line, TAB, bytes in hex or `refused`).",
          "# Written by m2_sweep.py --sdas DIR --write-expected; frozen at the PC-1500's switch to cuasm (PLAN §8.1)."]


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
    return ihx_image(d / "s.ihx")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=CUASM)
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
            write_expected(EXPECTED, HEADER, theirs)
    else:
        theirs = read_expected(EXPECTED)
    ours = run_all(lambda d, l: cuasm_case(a.cuasm, d, "lh5801", ORG, l), lines)
    truncated = lambda line, t, o, why: t is not None and o is None and "does not fit" in why and TRUNC.search(line)
    return compare(lines, theirs, ours, tool="sdas",
                   missing=f"no sdas answer in {EXPECTED.name} (run with --sdas DIR --write-expected)",
                   allow=ALLOW, truncated=truncated, trunc_why=TRUNC_WHY, verbose=a.v)


if __name__ == "__main__":
    sys.exit(main())
