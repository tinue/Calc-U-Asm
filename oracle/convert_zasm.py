#!/usr/bin/env python3
"""The zasm converter on the Z80 corpus: every source, converted from zasm and assembled by cuasm, gives its dump.

The 14 sources are the SDK's `machines/pc1600/disasm/{new,old}/PC1600-P*.asm` and
`machines/pc1600/disasm/ce1600p/{new,old}/PC1600-P*.asm` (the PC-1600's Z80 ROM banks and the CE-1600P's), in zasm's
dialect, as the SDK's ref CUASM_SDK_REF has them (read with `git show`, nothing checked out); their header names the
dump and its MD5: `; ROM file: PC-1600-ROM/dumps/new/PC1600-P0-B0.BIN  (MD5 …)`. Each is run through
`cuasm convert --from zasm` and assembled; the binary's MD5 must equal the header's, and so must the debug info's
`outputs[].md5`. Outputs are not kept, unless --keep.

Usage: oracle/convert_zasm.py [--cuasm PATH] [--keep] [NAME ...]
Env:   CUASM_SDK (default ../Calc-U-SDK), CUASM_SDK_REF (default v0.3.0, the SDK's last zasm sources), CUASM_SHARP
       (default ~/Development/sharp; only to name the first differing address)
"""

import argparse
import os
import re
import sys

from common import CUASM, REPO, SDK, corpus_gate, sdk_git, sdk_show

SDK_REF = os.environ.get("CUASM_SDK_REF", "v0.3.0")
SOURCE = re.compile(r"machines/pc1600/disasm/(?:ce1600p/)?[^/]+/PC1600-P[^/]*\.asm")


def sources() -> list[tuple[str, str]]:
    """(name, text) of the 14 zasm sources at SDK_REF; the name is `[ce1600p/]dir/stem`."""
    names = sdk_git("ls-tree", "-r", "--name-only", SDK_REF, "machines/pc1600/disasm").split()
    keep = sorted(n for n in names if SOURCE.fullmatch(n))
    return [(n.removeprefix("machines/pc1600/disasm/").removesuffix(".asm"), sdk_show(SDK_REF, n)) for n in keep]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=CUASM)
    ap.add_argument("--keep", action="store_true", help="keep the converted sources and outputs in oracle/out/zasm")
    ap.add_argument("names", nargs="*", help="only these sources (e.g. new/PC1600-P0-B0, ce1600p/old/PC1600-P1-B4-CE1600P)")
    args = ap.parse_args()

    srcs = sources()
    if args.names:
        srcs = [(n, t) for n, t in srcs if n in args.names]
    if not srcs:
        print(f"no sources under {SDK}/machines/pc1600/disasm at {SDK_REF}", file=sys.stderr)
        return 2
    return corpus_gate(args.cuasm, "zasm", srcs, REPO / "oracle" / "out" / "zasm", 44, args.keep)


if __name__ == "__main__":
    sys.exit(main())
