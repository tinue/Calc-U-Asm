#!/usr/bin/env python3
"""The LH5801 sweep: every LH5801 instruction form with boundary operands, assembled by cuasm, gives the bytes
sdaslh5801 (+ sdld) gave, or is refused as sdas refused it.

Cases, each a one-instruction source at 0x4000 under `.cpu lh5801`; operands are plain numbers, and a branch target
is `$ + k` (sdas was given `. + k`, as it refuses a number there):
- every row of tables/lh5801.toml (the undocumented rows too: sdas lacks them), with each value operand at 0, its
  maximum and maximum + 1, and -1 for a byte;
- branches with distances 0, 1, 255 and 256 from the next instruction, forward and backward;
- `vej` with every even vector C0..FE (F8..FE undocumented: sdas refuses them), and C1, BE.

sdas's answer for every case is recorded in oracle/expected/lh5801_sweep_sdas.txt; a case without a line there
fails. Disagreements must be on the written allow-list below, each with its reason; any other one fails the gate,
and so does an allow-list entry that no longer occurs.

Usage: oracle/lh5801_sweep.py [--cuasm PATH] [-v]
"""

import argparse
import re
import sys
import tomllib

from common import CUASM, REPO, compare, cuasm_case, read_expected, run_all

EXPECTED = REPO / "oracle" / "expected" / "lh5801_sweep_sdas.txt"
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
    rel = lambda k: f"$ {'-' if k < 0 else '+'} {abs(k)}"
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


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=CUASM)
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    lines = cases()
    theirs = read_expected(EXPECTED)
    ours = run_all(lambda d, l: cuasm_case(a.cuasm, d, "lh5801", ORG, l), lines)
    truncated = lambda line, t, o, why: t is not None and o is None and "does not fit" in why and TRUNC.search(line)
    return compare(lines, theirs, ours, tool="sdas", missing=f"no sdas answer in {EXPECTED.name}",
                   allow=ALLOW, truncated=truncated, trunc_why=TRUNC_WHY, verbose=a.v)


if __name__ == "__main__":
    sys.exit(main())
