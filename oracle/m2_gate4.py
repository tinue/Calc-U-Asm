#!/usr/bin/env python3
"""M2 gate 4 (PLAN §11): debugger parity. Writes Calc-U-1600's cuasm fixtures, which its test compares with sdas's.

The cases, each with sdas's listing (`.rst`) and binary frozen in Calc-U-1600's `tests/fixtures/`:

- `pc1500a-program`, `pc1500-bus-rom`: the SDK's 2 PC-1500 templates (`{{name}}` filled with that name), in
  `listings/sdas-lh5801/` with the `PC1500.inc` they include (sdas syntax; the sdas reader walks the sources);
- `memtest` (`listings/sdas-lh5801/memtest.*`, binary `memtest_stock.bin`);
- `rom`, the DAP fixture (`dap/pc1500-bus-rom/rom.*`).

For each, this script:

1. converts the source with `cuasm convert --from sdas` (and the template's `PC1500.inc` beside it);
2. assembles it with `cuasm --debug` and checks that its binary equals sdas's;
3. writes the converted source, the binary and the `.dbg.json` into `tests/fixtures/cuasm/`.

The comparison itself is Calc-U-1600's test `cuasm_listing_parity_with_sdas` (tests/cuasm_listing_tests.cpp): both
listings read through the product's listing formats, the maps address → (file name, line, bytes) and the symbols
equal.

Frozen (PLAN §8.1): sdas's outputs are the fixtures' `.rst` and `.bin`. `--sdas DIR` made the templates' ones
from the SDK's templates and include, with sdaslh5801 and sdld in DIR (the SDK's toolchain/bin), and wrote them into
Calc-U; since the SDK's switch (SDK `10eba98`) its templates are cuasm, so it works only on an SDK checkout before
that. memtest's and rom's were made by Calc-U and are only read.

Usage: oracle/m2_gate4.py [--cuasm PATH] [--check] [--sdas DIR]   (--check: write nothing, only report differences)
Env:   CALCU_DIR (default ../Calc-U), CUASM_SDK (default ../Calc-U-SDK; only with --sdas)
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
SDK = Path(os.environ.get("CUASM_SDK", REPO.parent / "Calc-U-SDK"))
FIXTURES = CALCU / "products" / "calc-u-1600" / "tests" / "fixtures"
SDAS_DIR = FIXTURES / "listings" / "sdas-lh5801"
TEMPLATES = ["pc1500a-program", "pc1500-bus-rom"]
# name: (directory of sdas's source and listing, sdas's binary)
CASES = {
    "pc1500a-program": (SDAS_DIR, "pc1500a-program.bin"),
    "pc1500-bus-rom": (SDAS_DIR, "pc1500-bus-rom.bin"),
    "memtest": (SDAS_DIR, "memtest_stock.bin"),
    "rom": (FIXTURES / "dap" / "pc1500-bus-rom", "rom.bin"),
}


def run(cmd: list, cwd: Path) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], cwd=cwd, capture_output=True, text=True, encoding="latin-1")


def ihx_image(path: Path) -> bytes:
    """An Intel HEX file's bytes from its lowest to its highest address, gaps 0xFF (as the SDK's tools/check)."""
    mem = {}
    for line in path.read_text().splitlines():
        if line.startswith(":") and line[7:9] == "00":
            n, a = int(line[1:3], 16), int(line[3:7], 16)
            for i in range(n):
                mem[a + i] = int(line[9 + 2 * i:11 + 2 * i], 16)
    return bytes(mem.get(a, 0xFF) for a in range(min(mem), max(mem) + 1)) if mem else b""


def freeze_templates(bindir: Path) -> bool:
    """sdas's listing and binary of the SDK's templates, with their source and include, into SDAS_DIR."""
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        files = [SDK / "machines" / "pc1500" / "include" / "PC1500.inc"]
        shutil.copy(files[0], work / "PC1500.inc")
        for name in TEMPLATES:
            src = SDK / "machines" / "pc1500" / "templates" / name / "NAME.asm"
            (work / f"{name}.asm").write_text(src.read_text(encoding="latin-1").replace("{{name}}", name),
                                              encoding="latin-1")
            r = run([bindir / "sdaslh5801", "-plosgff", f"{name}.asm"], work)
            if r.returncode == 0:
                (work / f"{name}.lnk").write_text(f"-muwx\n-i {name}\n{name}.rel\n\n-e\n")
                r = run([bindir / "sdld", "-nf", name], work)
            if r.returncode != 0 or not (work / f"{name}.rst").exists():
                print(f"{name:16} sdas FAILED\n{r.stdout}{r.stderr}")
                return False
            (work / f"{name}.bin").write_bytes(ihx_image(work / f"{name}.ihx"))
        for f in ["PC1500.inc"] + [f"{n}.{e}" for n in TEMPLATES for e in ("asm", "rst", "bin")]:
            shutil.copy(work / f, SDAS_DIR / f)
    print(f"sdas's listings of {', '.join(TEMPLATES)} written to {SDAS_DIR}")
    return True


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--check", action="store_true", help="write nothing into Calc-U")
    ap.add_argument("--sdas", help="make the templates' sdas listings again with sdaslh5801 and sdld in this directory")
    args = ap.parse_args()
    if not FIXTURES.exists():
        print(f"missing: {FIXTURES}", file=sys.stderr)
        return 2
    if args.sdas and not args.check and not freeze_templates(Path(args.sdas).resolve()):
        return 1

    bad = 0
    with tempfile.TemporaryDirectory() as tmp:
        cu = Path(tmp)
        conv = run([args.cuasm, "convert", "--from", "sdas", SDAS_DIR / "PC1500.inc", "-o", cu / "PC1500.inc"], cu)
        if conv.returncode != 0:
            print(f"PC1500.inc convert FAILED\n{conv.stderr}")
            return 1
        for name, (src_dir, binary) in CASES.items():
            conv = run([args.cuasm, "convert", "--from", "sdas", src_dir / f"{name}.asm", "-o", cu / f"{name}.asm"], cu)
            asm = conv.returncode == 0 and run([args.cuasm, "--debug", f"{name}.asm"], cu)
            if not asm or asm.returncode != 0:
                print(f"{name:16} FAILED\n{conv.stderr}{asm.stderr if asm else ''}")
                bad += 1
                continue
            same = (cu / f"{name}.bin").read_bytes() == (src_dir / binary).read_bytes()
            print(f"{name:16} {'IDENTICAL' if same else 'DIFFERENT'} binary")
            bad += not same
        if bad or args.check:
            print(f"{len(CASES) - bad}/{len(CASES)} IDENTICAL" + ("" if bad else "; nothing written (--check)"))
            return 1 if bad else 0
        out = FIXTURES / "cuasm"
        out.mkdir(exist_ok=True)
        for name in CASES:
            for ext in ("asm", "bin", "dbg.json"):
                shutil.copy(cu / f"{name}.{ext}", out / f"{name}.{ext}")
    print(f"{len(CASES)}/{len(CASES)} IDENTICAL; written to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
