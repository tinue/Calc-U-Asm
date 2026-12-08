#!/usr/bin/env python3
"""The Z80 sweep: every Z80 instruction form with boundary operands, assembled by cuasm, gives the bytes zasm
gave, or is refused as zasm refused it. No corpus covers the Z80 table fully, so this sweep is its main proof.

Cases, each a one-instruction source at 0x4000 under `.cpu z80`; operands are plain numbers and `$`:
- every row of tables/z80.toml, with each value operand at its bounds and one beyond: a byte 0, 0xFF, 0x100, -1,
  -128, -129; a word 0, 0xFFFF, 0x10000, -1; a port (0), (0xFF), (0x100); an address (0), (0xFFFF), (0x10000);
  a displacement (ix), (ix + 0), (ix + 127), (ix + 128), (ix - 128), (ix - 129); a relative jump at distances 0,
  1, 127, 128, -1, -128, -129 from the next instruction; every bit number and 8; every `rst` target, 0x40 and
  1..7; `im` 0..3;
- spellings and undocumented forms zasm takes and cuasm does not (the allow-list below says why).

zasm's answer for every case is recorded in oracle/expected/z80_sweep_zasm.txt; a case without a line there fails.
Disagreements must be on the written allow-list, each with its reason; any other one fails the gate, and so does an
allow-list entry that no longer occurs.

Usage: oracle/z80_sweep.py [--cuasm PATH] [-v]
"""

import argparse
import re
import sys
import tomllib

from common import CUASM, REPO, compare, cuasm_case, read_expected, run_all

EXPECTED = REPO / "oracle" / "expected" / "z80_sweep_zasm.txt"
TABLE = REPO / "tables" / "z80.toml"
ORG = 0x4000

# Known disagreements, line -> reason.
ALLOW = {}
# zasm truncates an out-of-range byte silently (-129 -> 7F), cuasm refuses (no silent truncation, syntax §5).
TRUNC_WHY = "zasm truncates the out-of-range value silently; cuasm refuses (no silent truncation, syntax §5)"
TRUNC = re.compile(r"(?<![\w$])-129\b")

SPELLING = "zasm also takes this spelling; cuasm takes Zilog's only (UM0080)"
UNDOC = "undocumented: zasm takes it, cuasm only behind `.cpu z80u` (this sweep is `.cpu z80`)"
IN_F = "zasm's spelling of the undocumented `in (c)`; cuasm writes `in (c)`, behind `.cpu z80u`"
RST_N = "zasm takes `rst 1..7` as `rst 8*n`; cuasm takes the target address only, as Zilog writes it"
EXTRA = {
    "sub a, b": SPELLING, "and a, b": SPELLING, "xor a, (hl)": SPELLING, "or a, 5": SPELLING, "cp a, c": SPELLING,
    "ex hl, de": SPELLING, "jp (ix + 0)": SPELLING,
    "ld ixh, 5": UNDOC, "ld a, iyl": UNDOC, "sll b": UNDOC, "in (c)": UNDOC, "in f, (c)": IN_F,
    "out (c), 0": UNDOC,
}


def rows(undoc=False):
    """(prefix, code, mnem, ops, undoc) of the table's instruction rows (no duplicates): the documented ones, and
    with `undoc` the undocumented ones too."""
    out = []
    for r in tomllib.loads(TABLE.read_text())["op"]:
        if "of" in r or r.get("undoc", False) and not undoc:
            continue
        ops = [o.strip() for o in r.get("ops", "").split(",") if o.strip()]
        out.append((r["prefix"], r["code"], r["mnem"], ops, r.get("undoc", False)))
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
    for prefix, code, mnem, ops, _ in rows():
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


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=CUASM)
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    lines = cases()
    theirs = read_expected(EXPECTED)
    ours = run_all(lambda d, l: cuasm_case(a.cuasm, d, "z80", ORG, l), lines)
    truncated = lambda line, t, o, why: t is not None and o is None and "not" in why and TRUNC.search(line)
    return compare(lines, theirs, ours, tool="zasm", missing=f"no zasm answer in {EXPECTED.name}",
                   allow=ALLOW, truncated=truncated, trunc_why=TRUNC_WHY, verbose=a.v)


if __name__ == "__main__":
    sys.exit(main())
