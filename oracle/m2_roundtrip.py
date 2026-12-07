#!/usr/bin/env python3
"""M2 gate 2 (PLAN §8.1): every opcode of lh5801.py's `PRI` and `FD` (the undocumented V rows included) is written
as a cuasm instruction, assembled by cuasm, and decoded again by lh5801.py's own `decode`; mnemonic, operands,
values, length and branch target must come back unchanged. This also catches rows sdaslh5801 lacks (gate 1
cannot reach them). Before that, tables/lh5801.toml must equal a fresh export (tools/lh5801-table.py --check).

Usage: oracle/m2_roundtrip.py [--cuasm PATH] [--lh5801 PATH] [-v]
"""

import argparse
import importlib.util
import os
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DEFAULT = Path("~/Development/sharp/PC-1600/PC-1600-ROM-Dev/tools/romdis/lh5801.py").expanduser()
ORG = 0x4000
IMM8, IMM16, ADDR, VEC, DIST = 0xA5, 0x3456, 0x789A, 0x3E, 0x12
STEP = 8  # each case at its own address, so that one bad length cannot shift the others

# Known lh5801.py bugs: (fd, code) -> why. The row is checked by the expected bytes instead.
ALLOW = {
    (0, c): "lh5801.py's decode reads a value byte after the register operand `v` (it takes `v` for a vector "
            "index), so it gives this one-byte undocumented opcode two bytes"
    for c in (0x71, 0x73, 0x75, 0x77)
}


def load(path):
    spec = importlib.util.spec_from_file_location("lh5801", path)
    mod = importlib.util.module_from_spec(spec)
    sys.path.insert(0, str(Path(path).parent))
    spec.loader.exec_module(mod)
    return mod


def length(ops, fd):
    return 1 + fd + sum({"n": 1, "v": 1, "b": 1, "nn": 2, "m": 2, "M": 2}.get(o, 0) for o in ops)


def case(fd, code, entry):
    """(cuasm line, expected decode values, expected target or None)."""
    mnem, ops, flow, back = entry
    if mnem == "vej":
        return f"vej 0x{code:02X}", [], None
    text, vals, target = [], [], None
    n = length(ops, fd)
    for o in ops:
        if o == "n":
            text.append(f"0x{IMM8:02X}")
            vals.append(IMM8)
        elif o == "v" and flow in ("vmj", "vcc"):
            text.append(f"0x{VEC:02X}")
            vals.append(VEC)
        elif o == "nn":
            text.append(f"0x{IMM16:04X}")
            vals.append(IMM16)
        elif o == "m":
            text.append(f"(0x{ADDR:04X})")
            vals.append(ADDR)
        elif o == "M":
            text.append(f"#(0x{ADDR:04X})")
            vals.append(ADDR)
        elif o == "b":
            text.append(f"$ + {n} {'-' if back else '+'} 0x{DIST:02X}")
            vals.append(DIST)
        else:
            text.append(o)
            vals.append(None)
    if "b" in ops:
        target = DIST  # checked relative to the next instruction below
    return (f"{mnem} {', '.join(text)}".strip(), vals, target)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--lh5801", default=os.environ.get("LH5801_PY", str(DEFAULT)))
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    if not Path(a.lh5801).is_file():
        sys.exit(f"{a.lh5801}: not found (--lh5801 or $LH5801_PY)")
    r = subprocess.run([sys.executable, str(REPO / "tools" / "lh5801-table.py"), "--lh5801", a.lh5801, "--check"])
    if r.returncode:
        return 1
    L = load(a.lh5801)
    cases = [(fd, code, *case(fd, code, t[code])) for fd, t in ((0, L.PRI), (1, L.FD)) for code in sorted(t)]
    with tempfile.TemporaryDirectory() as d:
        src, out = Path(d) / "rt.asm", Path(d) / "rt.bin"
        src.write_text(".cpu lh5801\n" + "".join(
            f".org 0x{ORG + i * STEP:04X}\n        {c[2]}\n" for i, c in enumerate(cases)))
        r = subprocess.run([a.cuasm, str(src), "-o", str(out)], capture_output=True, text=True)
        if r.returncode:
            print(r.stderr, file=sys.stderr)
            return 1
        image = out.read_bytes()
    L.rom[ORG:ORG + len(image)] = image
    bad = 0
    for i, (fd, code, line, vals, dist) in enumerate(cases):
        pc = ORG + i * STEP
        if (fd, code) in ALLOW:
            got = image[i * STEP:i * STEP + 1 + fd]
            ok = got == (bytes([0xFD, code]) if fd else bytes([code]))
            print(f"{'FD ' if fd else ''}{code:02X}  {line}: {'opcode ok' if ok else 'WRONG ' + got.hex()}; allowed: "
                  f"{ALLOW[(fd, code)]}")
            bad += not ok
            continue
        d = L.decode(pc)
        entry = (L.FD if fd else L.PRI)[code]
        want_ops = entry[1]
        problems = []
        if d is None:
            problems.append("does not decode")
        else:
            if (rom_fd := L.rom[pc] == 0xFD) != bool(fd) or L.rom[pc + fd] != code:
                problems.append(f"opcode {'FD ' if rom_fd else ''}{L.rom[pc + rom_fd]:02X}")
            if (d.mnem, d.ops) != (entry[0], want_ops):
                problems.append(f"decodes as {d.mnem} {d.ops}")
            if [v for v in d.vals if v is not None] != [v for v in vals if v is not None]:
                problems.append(f"values {d.vals}")
            if dist is not None and d.target != (pc + d.len + (-dist if entry[3] else dist)) & 0xFFFF:
                problems.append(f"target {d.target}")
            if d.len != length(entry[1], fd) or image[i * STEP + d.len:(i + 1) * STEP].strip(b"\xff"):
                problems.append(f"length: decoded {d.len}")
        if problems:
            bad += 1
            print(f"{'FD ' if fd else ''}{code:02X}  {line}: {'; '.join(problems)}")
        elif a.v:
            print(f"{'FD ' if fd else ''}{code:02X}  {line}: ok")
    print(f"gate 2: {len(cases) - bad}/{len(cases)} rows round-trip")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
