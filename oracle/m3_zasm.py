#!/usr/bin/env python3
"""M3 gate 3 (PLAN §8.1): every Z80 corpus source, converted from zasm and assembled by cuasm, gives its dump.

The 14 sources are the SDK's `machines/pc1600/disasm/{new,old}/PC1600-P*.asm` and
`machines/pc1600/disasm/ce1600p/{new,old}/PC1600-P*.asm` (the PC-1600's Z80 ROM banks and the CE-1600P's), in zasm's
dialect, as the SDK's ref CUASM_SDK_REF has them (read with `git show`, nothing checked out); their header names the
dump and its MD5: `; ROM file: PC-1600-ROM/dumps/new/PC1600-P0-B0.BIN  (MD5 …)`. Each is run through
`cuasm convert --from zasm` and assembled; the binary's MD5 must equal the header's, and so must the debug info's
`outputs[].md5`. Outputs are not kept, unless --keep.

Usage: oracle/m3_zasm.py [--cuasm PATH] [--keep] [NAME ...]
Env:   CUASM_SDK (default ../Calc-U-SDK), CUASM_SDK_REF (default v0.3.0, the SDK's last zasm sources), CUASM_SHARP
       (default ~/Development/sharp; only to name the first differing address)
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
SDK_REF = os.environ.get("CUASM_SDK_REF", "v0.3.0")
SHARP = Path(os.environ.get("CUASM_SHARP", Path.home() / "Development" / "sharp"))
HEADER = re.compile(r"^; ROM file: (\S+)\s+\(MD5 ([0-9a-f]{32})\)", re.M)
SOURCE = re.compile(r"machines/pc1600/disasm/(?:ce1600p/)?[^/]+/PC1600-P[^/]*\.asm")


def git(*argv: str) -> str:
    return subprocess.run(["git", "-C", str(SDK), *argv], capture_output=True, text=True, check=True,
                          encoding="latin-1").stdout


def sources() -> list[tuple[str, str]]:
    """(name, text) of the 14 zasm sources at SDK_REF; the name is `[ce1600p/]dir/stem`."""
    names = git("ls-tree", "-r", "--name-only", SDK_REF, "machines/pc1600/disasm").split()
    keep = sorted(n for n in names if SOURCE.fullmatch(n))
    return [(n.removeprefix("machines/pc1600/disasm/").removesuffix(".asm"), git("show", f"{SDK_REF}:{n}"))
            for n in keep]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--keep", action="store_true", help="keep the converted sources and outputs in oracle/out/m3")
    ap.add_argument("names", nargs="*", help="only these sources (e.g. new/PC1600-P0-B0, ce1600p/old/PC1600-P1-B4-CE1600P)")
    args = ap.parse_args()

    srcs = sources()
    if args.names:
        srcs = [(n, t) for n, t in srcs if n in args.names]
    if not srcs:
        print(f"no sources under {SDK}/machines/pc1600/disasm at {SDK_REF}", file=sys.stderr)
        return 2
    out = REPO / "oracle" / "out" / "m3"
    out.mkdir(parents=True, exist_ok=True)

    good = 0
    for name, text in srcs:
        stem = name.replace("/", "-")
        m = HEADER.search(text[:2000])
        if not m:
            print(f"{name:44} NO HEADER")
            continue
        md5 = m.group(2)
        conv, binf, orig = out / f"{stem}.asm", out / f"{stem}.bin", out / f"{stem}.zasm.asm"
        orig.write_text(text, encoding="latin-1")
        r = subprocess.run([args.cuasm, "convert", "--from", "zasm", str(orig), "-o", str(conv)],
                           capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{name:44} CONVERT FAILED\n{r.stderr[-1500:]}")
            continue
        r = subprocess.run([args.cuasm, str(conv), "-o", str(binf), "--debug"], capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{name:44} ASSEMBLY FAILED\n{r.stderr[-1500:]}")
            continue
        data = binf.read_bytes()
        got = hashlib.md5(data).hexdigest()
        dbg = json.loads((out / f"{stem}.dbg.json").read_text())
        dbg_md5 = [o.get("md5") for o in dbg.get("outputs", [])]
        if got == md5 and dbg_md5 == [md5]:
            good += 1
            print(f"{name:44} IDENTICAL")
        else:
            where = ""
            dump = next((p for p in SHARP.glob(f"*/{m.group(1)}") if p.is_file()), None)
            if dump:
                ref = dump.read_bytes()
                diff = next((i for i in range(min(len(ref), len(data))) if ref[i] != data[i]), None)
                where = f", first difference at byte {diff:#x}" if diff is not None else f", length {len(ref)}"
            print(f"{name:44} DIFFERENT (length {len(data)}, md5 {got}, debug {dbg_md5}{where})")
        if not args.keep:
            for f in out.glob(f"{stem}.*"):
                f.unlink()
    print(f"{good}/{len(srcs)} IDENTICAL")
    return 0 if good == len(srcs) else 1


if __name__ == "__main__":
    sys.exit(main())
