#!/usr/bin/env python3
"""The Z80 round trip: every row of tables/z80.toml, documented and undocumented (not the duplicates), is written
as a cuasm instruction (a bit number, `rst` target and `im` mode: every value), assembled by cuasm under
`.cpu z80u`, and compared with z80dasm's decoding of that image (`-u`: undocumented instructions as instructions),
recorded in oracle/expected/z80_roundtrip_z80dasm.txt (one decoded line per case); the text must come back
unchanged (numbers compared by value, spaces ignored), each instruction at the address its row's size says.

z80dasm spells three undocumented forms otherwise than cuasm (and Calc-U's Z80 disassembler); the gate reads them
as cuasm's (`Z80DASM`): `sli` is `sll`, `in f,(c)` is `in (c)`, and a DD CB / FD CB register copy
`rlc (ix+d) & ld b,(ix+d)` is `rlc (ix + d), b` (z80dasm's form does not reassemble).

Usage: oracle/z80_roundtrip.py [--cuasm PATH] [-v]
"""

import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from common import CUASM, REPO
from z80_sweep import rows, size

EXPECTED = REPO / "oracle" / "expected" / "z80_roundtrip_z80dasm.txt"
ORG = 0x4000
VALUE = {"n": "0xA5", "nn": "0x3456", "(n)": "(0x40)", "(nn)": "(0x789A)", "rel": "$ + 0x14",
         "(ix+d)": "(ix + 0x12)", "(iy+d)": "(iy - 0x12)"}
EVERY = {"bit": [str(b) for b in range(8)], "rst": [f"0x{v:02X}" for v in range(0, 0x40, 8)], "im": ["0", "1", "2"]}


def cases():
    """(cuasm line, size, undocumented) for every row and every folded value."""
    out = []
    for prefix, code, mnem, ops, undoc in rows(undoc=True):
        texts = [[]]
        for o in ops:
            texts = [t + [v] for t in texts for v in EVERY.get(o, [VALUE.get(o, o)])]
        out += [(f"{mnem} {', '.join(t)}".strip(), size(prefix, ops), undoc) for t in texts]
    return out


def assemble(cuasm, cs) -> bytes:
    """The cases assembled under `.cpu z80u` at ORG (exits with cuasm's messages if they do not assemble)."""
    with tempfile.TemporaryDirectory() as d:
        src, out = Path(d) / "rt.asm", Path(d) / "rt.bin"
        src.write_text(f".cpu z80u\n.org 0x{ORG:04X}\n" + "".join(f"        {c}\n" for c, _, _ in cs))
        r = subprocess.run([cuasm, str(src), "-o", str(out)], capture_output=True, text=True)
        if r.returncode:
            sys.exit(r.stderr)
        return out.read_bytes()


def recorded():
    """z80dasm's recorded answers: (address, text) per case."""
    return [(int(p, 16), t) for p, t in (l.split("\t") for l in EXPECTED.read_text().splitlines()
                                        if l and not l.startswith("#"))]


# z80dasm's spellings of undocumented forms → cuasm's (see the header).
Z80DASM = [
    (re.compile(r"^sli\b"), "sll"),
    (re.compile(r"^in f,\(c\)$"), "in (c)"),
    (re.compile(r"^(\w+ (?:\d,)?)(\(i[xy][+-]\w+\)) & ld (\w),\2$"), r"\1\2,\3"),
]


def cuasm_spelling(text: str) -> str:
    """A z80dasm line in cuasm's spelling."""
    for pat, rep in Z80DASM:
        text = pat.sub(rep, text)
    return text


NUM = re.compile(r"\b(0x[0-9a-f]+|[0-9][0-9a-f]*h|[0-9]+)\b")


def canon(text: str) -> str:
    """Lower case, no spaces, every number in decimal."""
    def num(m):
        s = m.group(1)
        if s.startswith("0x"):
            return str(int(s, 16))
        if s.endswith("h"):
            return str(int(s[:-1], 16))
        return str(int(s))
    t = NUM.sub(num, text.lower())
    return re.sub(r"\s", "", t).replace("+-", "-")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=CUASM)
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    cs = cases()
    image = assemble(a.cuasm, cs)
    decoded = recorded()
    bad, pc = 0, ORG
    if len(decoded) != len(cs):
        print(f"{len(decoded)} decoded instructions for {len(cs)} cases")
        bad += 1
    for (line, n, _), (at, text) in zip(cs, decoded):
        problems = []
        if at != pc:
            problems.append(f"decoded at {at:04X}, expected {pc:04X}")
        if canon(cuasm_spelling(text)) != canon(line):
            problems.append(f"decodes as `{text}`")
        if problems:
            bad += 1
            print(f"{pc:04X}  {line}: {'; '.join(problems)}")
            if bad > 20:
                break
        elif a.v:
            print(f"{pc:04X}  {line}: ok ({text})")
        pc += n
    if pc - ORG != len(image) and bad == 0:
        print(f"image is {len(image)} bytes, the rows' sizes add up to {pc - ORG}")
        bad += 1
    print(f"round trip: {len(cs) - bad}/{len(cs)} cases round-trip")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
