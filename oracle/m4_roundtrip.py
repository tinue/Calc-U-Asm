#!/usr/bin/env python3
"""M4 gate 1 (PLAN §11): the decoder's invariant, assemble(render(decode(bytes))) == bytes, over every opcode.

For each CPU (sc61860, lh5801, lh5803, z80, z80u) and each of its prefix pages (sc61860: one; lh5801/lh5803: 00 and
FD; z80/z80u: 00, CB, DD, ED, FD, DD CB, FD CB) every opcode byte becomes a case: the prefix, the opcode and as
many operand bytes as the page's longest instruction takes, from a sample (`SAMPLES`: zeros, ones, a pattern, the
sign bits; for DD CB / FD CB the sample's first byte is the displacement before the opcode). Each case is followed
by `PAD` one-byte no-ops, more than the longest instruction, so a decode that went out of step is back in step
before the next case. One image per CPU and sample, the first at 0x0000, the last ending at 0xFFFF (relative
jumps that wrap around), the others at 0x4000. Each image is:

- decoded by `cuasm disasm --json` (a linear sweep): every case must start an instruction (proves the sweep
  decoded each opcode at its own address);
- written by `cuasm disasm` as text and assembled again by `cuasm --raw`: the bytes must equal the image.

Then the 69 corpus images of M0 (oracle/m0_dumps.py's list) take the same round trip: plain, with their own ROM
source as `--names` (where there is one), and the Z80 images under z80u as well.

No oracle tool: the gate needs the release cuasm, and for the corpus part the dumps and sources M0 reads.

Usage: oracle/m4_roundtrip.py [--cuasm PATH] [-v]
Env:   CUASM_SHARP (default ~/Development/sharp), CUASM_SDK (default ../Calc-U-SDK beside this repo)
"""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

import m0_dumps

REPO = Path(__file__).resolve().parent.parent
PAD = 6
# Operand bytes after the opcode (the DD CB / FD CB pages take the first one as the displacement).
SAMPLES = [bytes([0x00] * 4), bytes([0xFF] * 4), bytes([0x12, 0x34, 0x56, 0x78]), bytes([0x80, 0x7F, 0x80, 0x7F]),
           bytes([0xA5, 0x5A, 0xC3, 0x3C])]
# Per CPU: the no-op that pads, and the pages: (prefix bytes, operand bytes after the opcode, displacement first).
Z80_PAGES = [(b"", 2, False), (b"\xCB", 0, False), (b"\xDD", 2, False), (b"\xED", 2, False), (b"\xFD", 2, False),
             (b"\xDD\xCB", 0, True), (b"\xFD\xCB", 0, True)]
LH5801_PAGES = [(b"", 3, False), (b"\xFD", 3, False)]
CPUS = {
    "sc61860": (0x4D, [(b"", 3, False)]),  # nopw
    "lh5801": (0x38, LH5801_PAGES),  # nop
    "lh5803": (0x38, LH5801_PAGES),
    "z80": (0x00, Z80_PAGES),
    "z80u": (0x00, Z80_PAGES),
}


def image(cpu: str, sample: bytes):
    """The image's bytes and the offset of every case's first byte."""
    nop, pages = CPUS[cpu]
    out, starts = bytearray(), []
    for prefix, n, disp in pages:
        for code in range(256):
            starts.append(len(out))
            out += prefix + (sample[:1] + bytes([code]) if disp else bytes([code]) + sample[:n])
            out += bytes([nop]) * PAD
    return bytes(out), starts


def run(cmd):
    return subprocess.run([str(c) for c in cmd], capture_output=True, text=True)


def trip(cuasm, d: Path, cpu: str, data: Path, org: int, extra=()):
    """disasm, then assemble: None when the bytes come back, else what went wrong."""
    asm, out = d / "rt.asm", d / "rt.bin"
    r = run([cuasm, "disasm", "--cpu", cpu, "--org", hex(org), *extra, data, "-o", asm])
    if r.returncode:
        return f"disasm failed: {r.stderr.strip()[:300]}"
    r = run([cuasm, "--raw", "-o", out, asm])
    if r.returncode:
        return f"assembly failed: {r.stderr.strip()[:300]}"
    a, b = data.read_bytes(), out.read_bytes()
    if a != b:
        at = next((i for i in range(min(len(a), len(b))) if a[i] != b[i]), min(len(a), len(b)))
        return f"bytes differ at {org + at:04X} (image {len(a)} bytes, assembled {len(b)})"
    return None


def opcodes(cuasm, d: Path, verbose: bool):
    """The opcode sweep: (cases, failures)."""
    cases = bad = 0
    for cpu in CPUS:
        for k, sample in enumerate(SAMPLES):
            img, starts = image(cpu, sample)
            org = 0 if k == 0 else 0x10000 - len(img) if k == len(SAMPLES) - 1 else 0x4000
            data = d / f"{cpu}-{k}.bin"
            data.write_bytes(img)
            cases += len(starts)
            problems = []
            r = run([cuasm, "disasm", "--cpu", cpu, "--org", hex(org), "--json", data])
            if r.returncode:
                problems.append(f"disasm --json failed: {r.stderr.strip()[:300]}")
            else:
                at = {i["addr"] for i in json.loads(r.stdout)}
                lost = [org + s for s in starts if org + s not in at]
                if lost:
                    problems.append(f"{len(lost)} case(s) not decoded at their address, first {lost[0]:04X}")
            if e := trip(cuasm, d, cpu, data, org):
                problems.append(e)
            bad += bool(problems)
            label = f"{cpu:8} sample {k} ({sample.hex()}) at {org:04X}: {len(starts)} cases"
            if problems:
                print(f"{label}: {'; '.join(problems)}")
            elif verbose:
                print(f"{label}: ok")
    return cases, bad


def corpus(cuasm, d: Path, verbose: bool):
    """The M0 images: (runs, failures)."""
    srcs = {}
    for src in sorted((m0_dumps.ROM_DEV_1403 / "disasm" / "rom").rglob("*.asm")):
        srcs[src.stem] = src
    for machine in ("pc1500", "pc1600"):
        root = m0_dumps.SDK / "machines" / machine / "disasm"
        for src in sorted(root.rglob("*.asm")):
            srcs[f"{machine}-" + str(src.relative_to(root).with_suffix("")).replace("/", "-")] = src
    runs = bad = 0
    for name, cpu, dump, base, _md5 in m0_dumps.corpus():
        variants = [(cpu, [], "plain")]
        if cpu == "z80":
            variants.append(("z80u", [], "plain"))
        if name in srcs:
            variants.append((cpu, ["--names", srcs[name]], "names"))
        for c, extra, tag in variants:
            runs += 1
            e = trip(cuasm, d, c, dump, base, extra)
            if e:
                bad += 1
                print(f"{name} {c} {tag}: {e}")
            elif verbose:
                print(f"{name} {c} {tag}: ok")
    return runs, bad


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    with tempfile.TemporaryDirectory() as d:
        cases, bad_images = opcodes(a.cuasm, Path(d), a.v)
        runs, bad_runs = corpus(a.cuasm, Path(d), a.v)
    images = len(CPUS) * len(SAMPLES)
    print(f"gate 1: {cases} opcode cases in {images - bad_images}/{images} images, "
          f"{runs - bad_runs}/{runs} corpus round trips")
    return 1 if bad_images or bad_runs else 0


if __name__ == "__main__":
    sys.exit(main())
