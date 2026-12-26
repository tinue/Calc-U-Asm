#!/usr/bin/env python3
"""The built-in includes: cuasm's copy of the ROM-Dev includes is current, and a program needs no `-I` for them.

- Every include the ROM-Dev projects generate (`disasm/rom/<machine>/*.inc` in PC-1403-ROM-Dev and
  PC-1600-ROM-Dev; release.yaml's ROM-Dev lines run first and make them current) is byte-identical to its file in
  `crates/cuasm/include/<machine>/` and to `cuasm include NAME`, and every built-in has such a source. A new or
  removed include needs a line in `crates/cuasm/src/builtin.rs`.
- Each SDK template that includes one (`machines/*/templates/*/NAME.asm`) assembles without `-I` to the same
  bytes as with `-I <SDK>/machines/<machine>/include`. The SC61860 models' one template has `{{machine}}` for the
  model: it is assembled for the PC-1403H, and its include takes PC1403.inc, so both folders are given.

Usage: oracle/includes.py [--cuasm PATH]
Env:   CUASM_SHARP (default ~/Development/sharp), CUASM_SDK (default ../Calc-U-SDK)
"""

import argparse
import sys
import tempfile
from pathlib import Path

from common import CUASM, REPO, SDK, SHARP, run

ROM_DEV = [SHARP / "PC-1403" / "PC-1403-ROM-Dev", SHARP / "PC-1600" / "PC-1600-ROM-Dev"]
# The machine the peripherals' includes belong to.
MACHINE_OF = {"ce150": "pc1500", "ce158": "pc1500"}


def machine_of(inc: Path) -> str:
    """The machine of an include: its file name up to the first dash (`PC1350-V0.inc`)."""
    name = inc.stem.split("-")[0].lower()
    return MACHINE_OF.get(name, name)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--cuasm", default=CUASM)
    cuasm = ap.parse_args().cuasm
    fails = []

    listed = run([cuasm, "include"])
    if listed.returncode != 0:
        sys.exit(f"cuasm include: {listed.stderr.strip()}")
    built_in = {(m, n) for m, n, *_ in (line.split() for line in listed.stdout.splitlines())}
    sources = {(machine_of(f), f.name): f
               for rom_dev in ROM_DEV for f in rom_dev.glob("disasm/rom/*/*.inc")}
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
            fails.append(f"{n}: cuasm's copy differs from {src} (docs/development.md, Update the built-in includes)")
        else:
            print(f"  {n:<24} IDENTICAL")

    templates = sorted(p for p in SDK.glob("machines/*/templates/*/NAME.asm") if ".include" in p.read_text())
    for t in templates:
        machine = t.parents[2].name
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            (d / "NAME.asm").write_text(t.read_text().replace("{{machine}}", "pc1403h"))
            folders = [machine, "pc1403"] if machine == "sc61860" else [machine]
            dirs = [a for m in folders for a in ("-I", SDK / "machines" / m / "include")]
            with_i = run([cuasm, *dirs, "-o", "with.bin", "NAME.asm"], d)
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
