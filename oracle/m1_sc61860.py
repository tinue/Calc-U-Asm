#!/usr/bin/env python3
"""M1 gate 3 (PLAN §8.1): every SC61860 corpus source, assembled by cuasm, gives its dump.

The sources are PC-1403-ROM-Dev `disasm/rom/**/*.asm`, whose header names the image and its MD5:
`; Image: roms/X.rom  (N bytes at AAAA), MD5 …`. Since ROM-Dev's switch (2026-12-07) they are in cuasm's syntax and
are assembled as they are; a source still in sc61's (no `.cpu` line) is first run through `cuasm convert --from sc61`.
The binary's MD5 must equal the header's, and so must the debug info's `outputs[].md5`. The converter on the whole
corpus is ROM-Dev's `disasm/tools/cuasm-gate.py` now (both of the generator's emitters, through the converter).
Outputs are not kept, unless --keep.

Usage: oracle/m1_sc61860.py [--cuasm PATH] [--keep] [NAME ...]
Env:   CUASM_SHARP (default ~/Development/sharp)
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SHARP = Path(os.environ.get("CUASM_SHARP", Path.home() / "Development" / "sharp"))
ROM_DEV = SHARP / "PC-1403" / "PC-1403-ROM-Dev"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--keep", action="store_true", help="keep the converted sources and outputs in oracle/out/m1")
    ap.add_argument("names", nargs="*", help="only these images (file stems)")
    args = ap.parse_args()

    sources = sorted((ROM_DEV / "disasm" / "rom").rglob("*.asm"))
    if args.names:
        sources = [s for s in sources if s.stem in args.names]
    if not sources:
        print(f"no sources under {ROM_DEV}/disasm/rom", file=sys.stderr)
        return 2
    out = REPO / "oracle" / "out" / "m1"
    out.mkdir(parents=True, exist_ok=True)

    good = 0
    for src in sources:
        head = src.read_text(errors="replace")[:2000]
        m = re.search(r"^; Image: (\S+)\s+\((\d+) bytes at ([0-9A-Fa-f]+)\), MD5 ([0-9a-f]{32})", head, re.M)
        if not m:
            print(f"{src.stem:16} NO HEADER")
            continue
        size, md5 = int(m.group(2)), m.group(4)
        conv = out / f"{src.stem}.asm"
        binf = out / f"{src.stem}.bin"
        if re.search(r"^\s*\.cpu\b", head, re.M):
            conv.write_text(src.read_text())
        else:
            r = subprocess.run([args.cuasm, "convert", "--from", "sc61", str(src), "-o", str(conv)],
                               capture_output=True, text=True)
            if r.returncode != 0:
                print(f"{src.stem:16} CONVERT FAILED\n{r.stderr[-1500:]}")
                continue
        r = subprocess.run([args.cuasm, str(conv), "-o", str(binf), "--debug"], capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{src.stem:16} ASSEMBLY FAILED\n{r.stderr[-1500:]}")
            continue
        data = binf.read_bytes()
        got = hashlib.md5(data).hexdigest()
        dbg = json.loads((out / f"{src.stem}.dbg.json").read_text())
        dbg_md5 = [o.get("md5") for o in dbg.get("outputs", [])]
        if got == md5 and len(data) == size and dbg_md5 == [md5]:
            good += 1
            print(f"{src.stem:16} IDENTICAL")
        else:
            dump = ROM_DEV / m.group(1)
            where = ""
            if dump.exists():
                ref = dump.read_bytes()
                diff = next((i for i in range(min(len(ref), len(data))) if ref[i] != data[i]), None)
                base = int(m.group(3), 16)
                where = f", first difference at {base + diff:04X}" if diff is not None else ""
            print(f"{src.stem:16} DIFFERENT (length {len(data)} vs {size}, md5 {got}, debug {dbg_md5}{where})")
        if not args.keep:
            for f in out.glob(f"{src.stem}.*"):
                f.unlink()
    print(f"{good}/{len(sources)} IDENTICAL")
    return 0 if good == len(sources) else 1


if __name__ == "__main__":
    sys.exit(main())
