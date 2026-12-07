#!/usr/bin/env python3
"""M2 gate 3 (PLAN §8.1): every LH5801/LH5803 corpus source, converted from sdas and assembled by cuasm, gives its dump.

The 8 sources are the SDK's `machines/pc1500/disasm/*/*.asm` (PC-1500 A01, A03, A04, CE-150, CE-158 low and high)
and `machines/pc1600/disasm/{new,old}/PC1600-LH5803-C000-FFFF.asm`, in sdas's dialect; their header names the dump
and its MD5: `; ROM file: PC-1500-ROM/dumps/a03/PC-1500-A03.BIN  (MD5 …)`. Each is run through
`cuasm convert --from sdas` and assembled; the binary's MD5 must equal the header's, and so must the debug info's
`outputs[].md5`. Outputs are not kept, unless --keep.

Usage: oracle/m2_sdas.py [--cuasm PATH] [--keep] [NAME ...]
Env:   CUASM_SDK (default ../Calc-U-SDK), CUASM_SHARP (default ~/Development/sharp; only to name the first
       differing address)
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
SDK = Path(os.environ.get("CUASM_SDK", REPO.parent / "Calc-U-SDK"))
SHARP = Path(os.environ.get("CUASM_SHARP", Path.home() / "Development" / "sharp"))
HEADER = re.compile(r"^; ROM file: (\S+)\s+\(MD5 ([0-9a-f]{32})\)", re.M)


def sources() -> list[Path]:
    m = SDK / "machines"
    return sorted((m / "pc1500" / "disasm").glob("*/*.asm")) + sorted(
        (m / "pc1600" / "disasm").glob("*/PC1600-LH5803-C000-FFFF.asm"))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--keep", action="store_true", help="keep the converted sources and outputs in oracle/out/m2")
    ap.add_argument("names", nargs="*", help="only these sources (`dir/stem`, e.g. new/PC1600-LH5803-C000-FFFF)")
    args = ap.parse_args()

    srcs = sources()
    if args.names:
        srcs = [s for s in srcs if f"{s.parent.name}/{s.stem}" in args.names]
    if not srcs:
        print(f"no sources under {SDK}/machines", file=sys.stderr)
        return 2
    out = REPO / "oracle" / "out" / "m2"
    out.mkdir(parents=True, exist_ok=True)

    good = 0
    for src in srcs:
        name = f"{src.parent.name}/{src.stem}"
        stem = f"{src.parent.name}-{src.stem}"
        m = HEADER.search(src.read_text(errors="replace")[:2000])
        if not m:
            print(f"{name:36} NO HEADER")
            continue
        md5 = m.group(2)
        conv, binf = out / f"{stem}.asm", out / f"{stem}.bin"
        r = subprocess.run([args.cuasm, "convert", "--from", "sdas", str(src), "-o", str(conv)],
                           capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{name:36} CONVERT FAILED\n{r.stderr[-1500:]}")
            continue
        r = subprocess.run([args.cuasm, str(conv), "-o", str(binf), "--debug"], capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{name:36} ASSEMBLY FAILED\n{r.stderr[-1500:]}")
            continue
        data = binf.read_bytes()
        got = hashlib.md5(data).hexdigest()
        dbg = json.loads((out / f"{stem}.dbg.json").read_text())
        dbg_md5 = [o.get("md5") for o in dbg.get("outputs", [])]
        if got == md5 and dbg_md5 == [md5]:
            good += 1
            print(f"{name:36} IDENTICAL")
        else:
            where = ""
            dump = next((p for p in SHARP.glob(f"*/{m.group(1)}") if p.is_file()), None)
            if dump:
                ref = dump.read_bytes()
                diff = next((i for i in range(min(len(ref), len(data))) if ref[i] != data[i]), None)
                where = f", first difference at byte {diff:#x}" if diff is not None else f", length {len(ref)}"
            print(f"{name:36} DIFFERENT (length {len(data)}, md5 {got}, debug {dbg_md5}{where})")
        if not args.keep:
            for f in out.glob(f"{stem}.*"):
                f.unlink()
    print(f"{good}/{len(srcs)} IDENTICAL")
    return 0 if good == len(srcs) else 1


if __name__ == "__main__":
    sys.exit(main())
