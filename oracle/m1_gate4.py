#!/usr/bin/env python3
"""M1 gate 4 (PLAN §11): debugger parity. Writes Calc-U's cuasm fixtures, which its test compares with sc61's.

For each of Calc-U-1403's sc61 fixtures (`products/calc-u-1403/tests/fixtures/sc61/NAME.asm`), `count` among them
(the c1403 template in its sc61 form, as the SDK had it until it switched to cuasm), this script:

1. converts the source with `cuasm convert --from sc61`, with the include they were made with beside it
   (oracle/expected/m1_gate4_PC1403.inc: the SDK's PC1403.inc at its switch, cuasm syntax; the SDK's own has
   moved on since, e.g. FAR_LCD_CURSOR is FAR_LCD_DRAW_CURSOR there, which sc61's frozen listings cannot know);
2. assembles it with `cuasm --debug` and checks that its binary equals sc61's (the fixture's `.bin`);
3. writes the converted source, the binary and the `.dbg.json` into `fixtures/cuasm/`.

Frozen (PLAN §8.1): sc61's outputs are the fixtures' `.bin` and `.lst`; sc61 itself no longer runs.

The comparison itself is Calc-U's test `cuasm_listing_parity` (products/calc-u-1403/tests): both listings loaded
through the emulator's listing reader, the maps address → (file name, line, bytes) and the symbols equal.
PC1403.inc is not copied into the fixtures: neither reader reads sources, and the binaries are checked here.

Usage: oracle/m1_gate4.py [--cuasm PATH] [--check]   (--check: write nothing, only report differences)
Env:   CALCU_DIR (default ../Calc-U)
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
CALCU = Path(os.environ.get("CALCU_DIR", REPO.parent / "Calc-U"))
FIXTURES = CALCU / "products" / "calc-u-1403" / "tests" / "fixtures"
INCLUDE = REPO / "oracle" / "expected" / "m1_gate4_PC1403.inc"
NAMES = ["count", "dapdemo", "data", "farcall", "opcodes", "rom0a"]


def run(cmd: list, cwd: Path) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], cwd=cwd, capture_output=True, text=True)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--check", action="store_true", help="write nothing into Calc-U")
    args = ap.parse_args()
    for p in (FIXTURES / "sc61", INCLUDE):
        if not p.exists():
            print(f"missing: {p}", file=sys.stderr)
            return 2

    bad = 0
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        cases = [(FIXTURES / "sc61", n) for n in NAMES]
        cu = work / "cuasm"
        cu.mkdir()
        shutil.copy(INCLUDE, cu / "PC1403.inc")
        for src_dir, name in cases:
            conv = run([args.cuasm, "convert", "--from", "sc61", src_dir / f"{name}.asm", "-o", cu / f"{name}.asm"], work)
            asm = conv.returncode == 0 and run([args.cuasm, "--debug", f"{name}.asm"], cu)
            if not asm or asm.returncode != 0:
                print(f"{name:10} FAILED\n{conv.stderr}{asm.stderr if asm else ''}")
                bad += 1
                continue
            same = (cu / f"{name}.bin").read_bytes() == (src_dir / f"{name}.bin").read_bytes()
            print(f"{name:10} {'IDENTICAL' if same else 'DIFFERENT'} binary")
            bad += not same
        if bad or args.check:
            print(f"{len(cases) - bad}/{len(cases)} IDENTICAL" + ("" if bad else "; nothing written (--check)"))
            return 1 if bad else 0
        out = FIXTURES / "cuasm"
        out.mkdir(exist_ok=True)
        for _, name in cases:
            for ext in ("asm", "bin", "dbg.json"):
                shutil.copy(cu / f"{name}.{ext}", out / f"{name}.{ext}")
    print(f"{len(cases)}/{len(cases)} IDENTICAL; written to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
