#!/usr/bin/env python3
"""The built-in includes: cuasm's copy of the ROM-Dev includes is current, and a program needs no `-I` for them.

- Every include the ROM-Dev projects generate (PC-1403-ROM-Dev `disasm/rom/{pc1360,pc1401,pc1403,pc1421}/*.inc`, PC-1600-ROM-Dev
  `disasm/rom/{pc1500,ce150,ce158,pc1600}/*.inc`; release.yaml's ROM-Dev lines run first and make them current)
  is byte-identical to its file in `crates/cuasm/include/<machine>/` and to `cuasm include NAME`, and every
  built-in has such a source. A new or removed include needs a line in `crates/cuasm/src/builtin.rs`.
- Each SDK template that includes one (`machines/*/templates/*/NAME.asm`) assembles without `-I` to the same
  bytes as with `-I <SDK>/machines/<machine>/include`.

Usage: oracle/includes.py [--cuasm PATH]
Env:   CUASM_SHARP (default ~/Development/sharp), CUASM_SDK (default ../Calc-U-SDK)
"""

import argparse
import shutil
import sys
import tempfile
from pathlib import Path

from common import CUASM, REPO, SDK, SHARP, run

ROM_DEV = {
    **{m: [SHARP / "PC-1403" / "PC-1403-ROM-Dev" / "disasm" / "rom" / m] for m in ("pc1360", "pc1401", "pc1403", "pc1421")},
    "pc1500": [SHARP / "PC-1600" / "PC-1600-ROM-Dev" / "disasm" / "rom" / d for d in ("pc1500", "ce150", "ce158")],
    "pc1600": [SHARP / "PC-1600" / "PC-1600-ROM-Dev" / "disasm" / "rom" / "pc1600"],
}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--cuasm", default=CUASM)
    cuasm = ap.parse_args().cuasm
    fails = []

    listed = run([cuasm, "include"])
    if listed.returncode != 0:
        sys.exit(f"cuasm include: {listed.stderr.strip()}")
    built_in = {(m, n) for m, n, *_ in (line.split() for line in listed.stdout.splitlines())}
    sources = {(m, f.name): f for m, dirs in ROM_DEV.items() for d in dirs for f in sorted(d.glob("*.inc"))}
    for missing in sorted(sources.keys() - built_in):
        fails.append(f"{missing[1]}: generated in {sources[missing].parent}, not built into cuasm")
    for extra in sorted(built_in - sources.keys()):
        fails.append(f"{extra[1]}: built into cuasm ({extra[0]}), not generated in ROM-Dev")
    for (m, n), src in sorted(sources.items()):
        if (m, n) not in built_in:
            continue
        want = src.read_bytes()
        copy = (REPO / "crates" / "cuasm" / "include" / m / n).read_bytes()
        out = run([cuasm, "include", n]).stdout.encode("latin-1")
        if copy != want or out != want:
            fails.append(f"{n}: cuasm's copy differs from {src} (run its --export)")
        else:
            print(f"  {n:<24} IDENTICAL")

    templates = sorted(p for p in SDK.glob("machines/*/templates/*/NAME.asm") if ".include" in p.read_text())
    for t in templates:
        machine = t.parents[2].name
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            shutil.copy(t, d / "NAME.asm")
            with_i = run([cuasm, "-I", SDK / "machines" / machine / "include", "-o", "with.bin", "NAME.asm"], d)
            without = run([cuasm, "-o", "without.bin", "NAME.asm"], d)
            name = f"{machine}/{t.parent.name}"
            if with_i.returncode or without.returncode:
                fails.append(f"{name}: {(with_i.stderr or without.stderr).strip()}")
            elif (d / "with.bin").read_bytes() != (d / "without.bin").read_bytes():
                fails.append(f"{name}: different bytes without -I")
            else:
                print(f"  {name:<24} IDENTICAL without -I")

    for f in fails:
        print(f"FAIL {f}")
    print(f"{len(sources)} includes, {len(templates)} templates: {'FAIL' if fails else 'ok'}")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
