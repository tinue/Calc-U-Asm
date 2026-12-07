#!/usr/bin/env python3
"""M1 gate 4 (PLAN §11): debugger parity. Writes Calc-U's cuasm fixtures, which its test compares with sc61's.

For each of Calc-U-1403's sc61 fixtures (`products/calc-u-1403/tests/fixtures/sc61/NAME.asm`) and the c1403
template (Calc-U-SDK `machines/pc1403/templates/pc1403h-program`, as `count.asm`), this script:

1. for the template only: assembles it with sc61 (`sc61 count.asm /b`) into the sc61 fixtures, so that there is an
   old listing to compare with;
2. converts the source with `cuasm convert --from sc61` (and the template's PC1403.inc beside it);
3. assembles it with `cuasm --debug` and checks that its binary equals sc61's;
4. writes the converted source, the binary and the `.dbg.json` into `fixtures/cuasm/`.

The comparison itself is Calc-U's test `cuasm_listing_parity` (products/calc-u-1403/tests): both listings loaded
through the emulator's listing reader, the maps address → (file name, line, bytes) and the symbols equal.
PC1403.inc is not copied into the fixtures: neither reader reads sources, and the binaries are checked here.

Usage: oracle/m1_gate4.py [--cuasm PATH] [--check]   (--check: write nothing, only report differences)
Env:   CUASM_SHARP (default ~/Development/sharp), CALCU_DIR (default ../Calc-U), CALCU_SDK_DIR (../Calc-U-SDK)
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SHARP = Path(os.environ.get("CUASM_SHARP", Path.home() / "Development" / "sharp"))
SC61 = SHARP / "PC-1403" / "PC-1403-ROM-Dev" / "disasm" / "tools" / "bin" / "sc61"
CALCU = Path(os.environ.get("CALCU_DIR", REPO.parent / "Calc-U"))
SDK = Path(os.environ.get("CALCU_SDK_DIR", REPO.parent / "Calc-U-SDK"))
FIXTURES = CALCU / "products" / "calc-u-1403" / "tests" / "fixtures"
TEMPLATE = SDK / "machines" / "pc1403" / "templates" / "pc1403h-program" / "NAME.asm"
INCLUDE = SDK / "machines" / "pc1403" / "include" / "PC1403.inc"
NAMES = ["dapdemo", "data", "farcall", "opcodes", "rom0a"]


def run(cmd: list, cwd: Path) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], cwd=cwd, capture_output=True, text=True)


def sc61_template(work: Path) -> Path:
    """The template as count.asm, assembled by sc61 in `work`; returns the directory."""
    d = work / "sc61"
    d.mkdir()
    (d / "count.asm").write_text(TEMPLATE.read_text().replace("{{name}}", "count"))
    shutil.copy(INCLUDE, d / "PC1403.inc")
    r = run([SC61, "count.asm", "/b"], d)  # sc61 exits 2 even on success
    if "NO ERRORS" not in r.stdout or not (d / "count.bin").is_file():
        sys.exit(f"sc61 failed on the template:\n{r.stdout}{r.stderr}")
    return d


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--check", action="store_true", help="write nothing into Calc-U")
    args = ap.parse_args()
    for p in (SC61, FIXTURES / "sc61", TEMPLATE, INCLUDE):
        if not p.exists():
            print(f"missing: {p}", file=sys.stderr)
            return 2

    bad = 0
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        tpl = sc61_template(work)
        cases = [(FIXTURES / "sc61", n) for n in NAMES] + [(tpl, "count")]
        cu = work / "cuasm"
        cu.mkdir()
        conv = run([args.cuasm, "convert", "--from", "sc61", INCLUDE, "-o", cu / "PC1403.inc"], work)
        if conv.returncode != 0:
            sys.exit(f"converting PC1403.inc failed:\n{conv.stderr}")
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
        for ext in ("asm", "lst", "bin"):
            shutil.copy(tpl / f"count.{ext}", FIXTURES / "sc61" / f"count.{ext}")
    print(f"{len(cases)}/{len(cases)} IDENTICAL; written to {out} (and the template's sc61 files to sc61/)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
