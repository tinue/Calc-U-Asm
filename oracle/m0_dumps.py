#!/usr/bin/env python3
"""M0 proof (PLAN §11): every corpus dump, written as a data-only source, reassembles to its MD5.

The corpus is found through the generated sources that stand for it, whose headers name each dump and its MD5:

- SC61860: PC-1403-ROM-Dev `disasm/rom/**/*.asm` (47 images): `; Image: roms/X.rom  (N bytes at AAAA), MD5 …`
- LH5801 and Z80: the SDK's `machines/pc1500|pc1600/disasm/**/*.asm` (8 + 14):
  `; ROM file: PC-1600-ROM/dumps/X.BIN  (MD5 …)`, load address from the first `org`.

Each dump becomes a source in the new syntax that uses `.cpu none`, a constant and labels, `.bank` with `size=` and
`base=`, `.org`, `.db` (hex, decimal, char and string items), and `.ds` for runs of zeros; runs of FF are left as
gaps that the output's fill byte closes. The generated binary must have the header's MD5, and so must the
`outputs[].md5` of the debug info.

Usage: oracle/m0_dumps.py [--cuasm PATH] [--keep]
Env:   CUASM_SHARP (default ~/Development/sharp), CUASM_SDK (default ../Calc-U-SDK beside this repo)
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
SDK = Path(os.environ.get("CUASM_SDK", REPO.parent / "Calc-U-SDK"))
ROM_DEV_1403 = SHARP / "PC-1403" / "PC-1403-ROM-Dev"
PC1600_DIR = SHARP / "PC-1600"

GAP_MIN = 32  # runs of FF at least this long become gaps
ZERO_MIN = 16  # runs of 00 at least this long become `.ds n, 0`


def corpus():
    """(name, cpu, dump path, load address, md5) for every image."""
    images = []
    for src in sorted((ROM_DEV_1403 / "disasm" / "rom").rglob("*.asm")):
        head = src.read_text(errors="replace")[:2000]
        m = re.search(r"^; Image: (\S+)\s+\((\d+) bytes at ([0-9A-Fa-f]+)\), MD5 ([0-9a-f]{32})", head, re.M)
        if not m:
            raise SystemExit(f"{src}: no image header")
        images.append((src.stem, "sc61860", ROM_DEV_1403 / m.group(1), int(m.group(3), 16), m.group(4)))
    for machine, cpu_guess in (("pc1500", "lh5801"), ("pc1600", None)):
        for src in sorted((SDK / "machines" / machine / "disasm").rglob("*.asm")):
            text = src.read_text(errors="replace")
            m = re.search(r"^; ROM file: (\S+)\s+\(MD5 ([0-9a-f]{32})\)", text[:3000], re.M)
            if not m:
                raise SystemExit(f"{src}: no ROM file header")
            o = re.search(r"^\s*\.?org\s+(0x[0-9A-Fa-f]+|[0-9A-Fa-f]+H)\s*$", text, re.M | re.I)
            if not o:
                raise SystemExit(f"{src}: no org")
            v = o.group(1)
            base = int(v, 16) if v.lower().startswith("0x") else int(v[:-1], 16)
            cpu = cpu_guess or ("lh5803" if "LH5803" in src.name else "z80")
            rel = src.relative_to(SDK / "machines" / machine / "disasm")
            name = str(rel.with_suffix("")).replace("/", "-")
            images.append((f"{machine}-{name}", cpu, PC1600_DIR / m.group(1), base, m.group(2)))
    return images


def item(b):
    """A `.db` item; printable letters as chars now and then, to exercise the lexer."""
    if 0x41 <= b <= 0x5A:
        return f"'{chr(b)}'"
    if b < 10:
        return str(b)
    return f"0x{b:02X}"


def runs(data, value, minimum):
    """Start and end of every run of `value` at least `minimum` long."""
    out, i = [], 0
    while i < len(data):
        if data[i] == value:
            j = i
            while j < len(data) and data[j] == value:
                j += 1
            if j - i >= minimum:
                out.append((i, j))
            i = j
        else:
            i += 1
    return out


def source(name, data, base):
    """The data-only source for one image."""
    lines = [
        f"; {name}: data-only source written by oracle/m0_dumps.py",
        "        .cpu    none",
        f"BASE = 0x{base:04X}",
        f"SIZE = 0x{len(data):X}",
        "        .bank   IMG, size=SIZE, base=BASE",
        "        .org    BASE",
    ]
    gaps = {s: e for s, e in runs(data, 0xFF, GAP_MIN)}
    zeros = {s: e for s, e in runs(data, 0x00, ZERO_MIN)}
    i = 0
    row = []
    row_start = 0

    def flush():
        nonlocal row
        if row:
            label = f"L_{base + row_start:04X}: " if (base + row_start) % 0x100 == 0 else ""
            lines.append(f"{label:16}.db     {', '.join(row)}")
            row = []

    while i < len(data):
        if i in gaps:
            flush()
            i = gaps[i]
            lines.append(f"        .org    BASE + 0x{i:X}")
            continue
        if i in zeros:
            flush()
            n = zeros[i] - i
            lines.append(f"        .ds     {n}, 0")
            i = zeros[i]
            continue
        if not row:
            row_start = i
        # A string item now and then: printable runs of 4+ that are not inside a gap or zero run.
        j = i
        while j < len(data) and 0x20 <= data[j] < 0x7F and data[j] not in b'"\\' and j not in gaps and j not in zeros:
            j += 1
        if j - i >= 4:
            row.append('"' + data[i:j].decode("ascii") + '"')
            i = j
        else:
            row.append(item(data[i]))
            i += 1
        if len(row) >= 12:
            flush()
    flush()
    lines.append(f"        .assert $ <= BASE + SIZE, \"{name} fits\"")
    return "\n".join(lines) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--keep", action="store_true", help="keep oracle/out/")
    args = ap.parse_args()
    out = REPO / "oracle" / "out" / "m0"
    out.mkdir(parents=True, exist_ok=True)

    images = corpus()
    counts = {}
    failures = []
    for name, cpu, dump, base, want in images:
        data = dump.read_bytes()
        if hashlib.md5(data).hexdigest() != want:
            failures.append(f"{name}: the dump {dump} does not have the header's MD5 {want}")
            continue
        asm = out / f"{name}.asm"
        asm.write_text(source(name, data, base))
        binf = out / f"{name}.bin"
        r = subprocess.run([args.cuasm, "--debug", "--list", "-o", f"IMG={binf}", str(asm)], capture_output=True, text=True)
        if r.returncode != 0:
            failures.append(f"{name}: cuasm failed\n{r.stderr}")
            continue
        got = hashlib.md5(binf.read_bytes()).hexdigest()
        dbg = json.loads((out / f"{name}.dbg.json").read_text())
        dbg_md5 = dbg["outputs"][0]["md5"]
        start = dbg["outputs"][0]["start"]
        if got != want or dbg_md5 != want or start != base:
            failures.append(f"{name}: MD5 {got} (debug info {dbg_md5}, start 0x{start:04X}), want {want} at 0x{base:04X}")
            continue
        counts[cpu] = counts.get(cpu, 0) + 1
        print(f"IDENTICAL  {cpu:8} {name}")
    for f in failures:
        print(f"FAIL       {f}")
    total = sum(counts.values())
    detail = ", ".join(f"{k} {v}" for k, v in sorted(counts.items()))
    print(f"\n{total}/{len(images)} IDENTICAL ({detail})")
    return 0 if not failures and total == len(images) else 1


if __name__ == "__main__":
    sys.exit(main())
