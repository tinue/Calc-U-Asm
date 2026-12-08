#!/usr/bin/env python3
"""The sdas converter on the LH5801/LH5803 corpus: every source, converted from sdas and assembled by cuasm, gives
its dump.

The 8 sources are the SDK's `machines/pc1500/disasm/*/*.asm` (PC-1500 A01, A03, A04, CE-150, CE-158 low and high)
and `machines/pc1600/disasm/{new,old}/PC1600-LH5803-C000-FFFF.asm`, in sdas's dialect, as the SDK's tag v0.2.0 has
them (read with `git show`, nothing checked out: the SDK's current sources are cuasm); their header names the
dump and its MD5: `; ROM file: PC-1500-ROM/dumps/a03/PC-1500-A03.BIN  (MD5 …)`. Each is run through
`cuasm convert --from sdas` and assembled; the binary's MD5 must equal the header's, and so must the debug info's
`outputs[].md5`. Outputs are not kept, unless --keep.

Usage: oracle/convert_sdas.py [--cuasm PATH] [--keep] [NAME ...]
Env:   CUASM_SDK (default ../Calc-U-SDK), CUASM_SDK_REF (default v0.2.0, the SDK's last sdas sources), CUASM_SHARP
       (default ~/Development/sharp; only to name the first differing address)
"""

import argparse
import os
import re
import sys
from pathlib import Path

from common import CUASM, REPO, SDK, corpus_gate, sdk_git, sdk_show

SDK_REF = os.environ.get("CUASM_SDK_REF", "v0.2.0")


def sources() -> list[tuple[str, str]]:
    """(name, text) of the 8 sdas sources at SDK_REF; the name is `dir/stem`."""
    names = sdk_git("ls-tree", "-r", "--name-only", SDK_REF, "machines/pc1500/disasm", "machines/pc1600/disasm").split()
    keep = sorted(n for n in names if re.fullmatch(r"machines/pc1500/disasm/[^/]+/[^/]+\.asm", n)) + sorted(
        n for n in names if re.fullmatch(r"machines/pc1600/disasm/[^/]+/PC1600-LH5803-C000-FFFF\.asm", n))
    return [(f"{Path(n).parent.name}/{Path(n).stem}", sdk_show(SDK_REF, n)) for n in keep]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=CUASM)
    ap.add_argument("--keep", action="store_true", help="keep the converted sources and outputs in oracle/out/sdas")
    ap.add_argument("names", nargs="*", help="only these sources (`dir/stem`, e.g. new/PC1600-LH5803-C000-FFFF)")
    args = ap.parse_args()

    srcs = sources()
    if args.names:
        srcs = [(n, t) for n, t in srcs if n in args.names]
    if not srcs:
        print(f"no sources under {SDK}/machines at {SDK_REF}", file=sys.stderr)
        return 2
    return corpus_gate(args.cuasm, "sdas", srcs, REPO / "oracle" / "out" / "sdas", 36, args.keep)


if __name__ == "__main__":
    sys.exit(main())
