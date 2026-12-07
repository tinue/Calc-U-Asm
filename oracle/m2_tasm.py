#!/usr/bin/env python3
"""M2, the tasm converter's proof (PLAN §8.2, decision 17): Jeff Birt's TASM sources, converted and assembled by
cuasm with each variant's flags, give the binaries committed in his repositories.

The sources come from local clones of github.com/Jeff-Birt/Sharp_CE-158 and Sharp_PC-1500_ROM_Disassembly (no
licence: they are read where they are, and nothing of them goes into this repository; the converted text and the
outputs go to oracle/out/m2tasm and are removed unless --keep).

- CE-158 ORIG (no flag): both banks (low then high, each 8000-9FFF) give `CE-158_ROM_ORIG.bin`. Each bank includes
  the other's `.exp` (TASM's `.EXPORT`): it is written from the other bank's `.sym`, and both banks are assembled
  again until it no longer changes.
- CE-158 PJA, PJB, BPA, BPB: the high bank gives the second half of `CE-158_ROM_<R>.bin`. The low bank cannot: those
  binaries (and the `.FMap`s built with them) predate the low bank's last edits (PJA's lacks the 6 bytes
  `BII (SETDEV_REG),$20 / BZS BRANCH_8222` that the source's CE158V2 branch has; the FMap line numbers are 13 lower
  from RXCOM on), so the low-bank addresses the high bank needs come from Jeff's `CE-158_ROM_LOW.exp` and that
  build's `CE-158_ROM_LOW.<R>.FMap`. The low bank is still assembled and reported, not counted. The flags are the
  recipes of the source's header, except that BPB's high bank was built without HANDSHAKE (it differs from BPA's
  in one byte, an address from the low bank).
- PC-1500: `PC-1500_ROM-A0x.lh5801.asm` with `-D A01`, `-D A03`, `-D A04` gives `PC-1500_ROM-A0x.bin` (which equal
  the dumps in `Original_ROMs/`).

Usage: oracle/m2_tasm.py [--cuasm PATH] [--src DIR] [--keep]
Env:   CUASM_BIRT, the folder holding both clones (default ~/Development/3rdparty/jeff-birt)
"""

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SRC = Path(os.environ.get("CUASM_BIRT", Path.home() / "Development" / "3rdparty" / "jeff-birt"))

CE158_FLAGS = ["BUGFIX", "CE158_48", "CE158V2", "CE158V2_F", "ENBPD", "HANDSHAKE", "LPTIN"]
# The recipes of CE-158_ROM_LOW.lh5801.asm's header ("BPA … with hanshaking" is BPB, as DARFiles.txt orders them).
CE158_RECIPES = {
    "ORIG": [],
    "PJA": ["BUGFIX", "CE158V2"],
    "PJB": ["BUGFIX", "CE158V2", "CE158V2_F"],
    "BPA": ["BUGFIX", "CE158V2", "CE158V2_F", "ENBPD", "LPTIN"],
    "BPB": ["BUGFIX", "CE158V2", "CE158V2_F", "ENBPD", "HANDSHAKE", "LPTIN"],
}
# What the committed high banks were built with, where it is not the recipe.
CE158_HIGH = {"BPB": CE158_RECIPES["BPA"]}
PC1500_VERSIONS = ["A01", "A03", "A04"]


def run(cmd: list[str], cwd: Path | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, capture_output=True, text=True, cwd=cwd)


def convert(cuasm: str, src_dir: Path, out_dir: Path, files: list[str]) -> bool:
    ok = True
    for f in files:
        dst = out_dir / f
        dst.parent.mkdir(parents=True, exist_ok=True)
        r = run([cuasm, "convert", "--from", "tasm", str(src_dir / f), "-o", str(dst)])
        if r.returncode != 0:
            print(f"  convert {f}: FAILED\n{r.stderr[-2000:]}")
            ok = False
    return ok


def assemble(cuasm: str, src: Path, out: Path, flags: dict[str, int]) -> str | None:
    """Assembles; returns the error text, or None."""
    cmd = [cuasm, str(src), "-o", str(out), "--sym", "--list"]
    for k, v in flags.items():
        cmd += ["-D", f"{k}={v}"]
    r = run(cmd)
    return None if r.returncode == 0 else r.stderr[-2500:]


def first_difference(got: bytes, ref: bytes, base: int) -> str:
    n = next((i for i in range(min(len(got), len(ref))) if got[i] != ref[i]), None)
    if n is None:
        return f"length {len(got)}, expected {len(ref)}"
    return f"first difference at {base + n:#06x} (byte {n:#x}): {got[n:n + 4].hex()} for {ref[n:n + 4].hex()}"


def exports(asm: Path) -> list[str]:
    names = []
    for line in asm.read_text().splitlines():
        m = re.match(r"\s*\.EXPORT\s+([^;]*)", line, re.I)
        if m:
            names += [n.strip() for n in m.group(1).split(",") if n.strip()]
    return names


def symbols(sym: Path) -> dict[str, int]:
    out = {}
    for line in sym.read_text().splitlines():
        m = re.match(r"^([0-9A-Fa-f]{4,})\s+(\S+)$", line.strip())
        if m:
            out[m.group(2)] = int(m.group(1), 16)
    return out


def write_exp(path: Path, values: dict[str, int]) -> None:
    path.write_text("".join(f"{n:<16} = 0x{v:04X}\n" for n, v in sorted(values.items())))


def build_banks(cuasm: str, out: Path, flags: dict[str, int], exported: dict[str, list[str]]) -> str | None:
    """Both banks, with the `.exp` loop closed; returns the error text, or None."""
    banks = ["LOW", "HIGH"]
    for _ in range(4):
        before = {b: (out / f"CE-158_ROM_{b}.exp").read_text() for b in banks}
        for b in banks:
            err = assemble(cuasm, out / f"CE-158_ROM_{b}.lh5801.asm", out / f"{b}.bin", flags)
            if err:
                return err
            syms = symbols(out / f"{b}.sym")
            write_exp(out / f"CE-158_ROM_{b}.exp", {n: syms[n] for n in exported[b] if n in syms})
        if all((out / f"CE-158_ROM_{b}.exp").read_text() == before[b] for b in banks):
            return None
    return "the .exp files do not settle"


def low_exports(src: Path, recipe: str) -> dict[str, int]:
    """The low bank's addresses for the high bank of a committed build: Jeff's .exp, then that build's FMap."""
    values = {}
    for line in (src / "CE-158_ROM_LOW.exp").read_text().splitlines():
        m = re.match(r"\s*(\w+)\s+\.EQU\s+\$([0-9A-Fa-f]+)", line)
        if m:
            values[m.group(1)] = int(m.group(2), 16)
    for line in (src / f"CE-158_ROM_LOW.{recipe}.FMap").read_text().splitlines():
        m = re.match(r"\s*\d+\s+([0-9A-Fa-f]{4})\s+;%\s*(\w+)\s+START", line)
        if m and m.group(2) in values:
            values[m.group(2)] = int(m.group(1), 16)
    return values


def ce158(cuasm: str, src: Path, out: Path) -> tuple[int, int]:
    banks = ["LOW", "HIGH"]
    files = [p.relative_to(src).as_posix() for p in sorted((src / "lib").glob("*.lib"))]
    files += [f"CE-158_ROM_{b}.exp" for b in banks] + [f"CE-158_ROM_{b}.lh5801.asm" for b in banks]
    if not convert(cuasm, src, out, files):
        return 0, len(CE158_RECIPES)
    exported = {b: exports(src / f"CE-158_ROM_{b}.lh5801.asm") for b in banks}
    good = 0
    for name, on in CE158_RECIPES.items():
        ref = (src / f"CE-158_ROM_{name}.bin").read_bytes()
        flags = {f: int(f in on) for f in CE158_FLAGS}
        if name == "ORIG":
            err = build_banks(cuasm, out, flags, exported)
            if err:
                print(f"CE-158 {name:5} ASSEMBLY FAILED\n{err}")
                continue
            data = (out / "LOW.bin").read_bytes() + (out / "HIGH.bin").read_bytes()
            if data == ref:
                good += 1
                print(f"CE-158 {name:5} IDENTICAL  (both banks, no flag)")
            else:
                print(f"CE-158 {name:5} DIFFERENT  ({first_difference(data, ref, 0x8000)})")
            continue
        high_on = CE158_HIGH.get(name, on)
        write_exp(out / "CE-158_ROM_LOW.exp", low_exports(src, name))
        err = assemble(cuasm, out / "CE-158_ROM_HIGH.lh5801.asm", out / "HIGH.bin",
                       {f: int(f in high_on) for f in CE158_FLAGS})
        if err:
            print(f"CE-158 {name:5} HIGH BANK ASSEMBLY FAILED\n{err}")
        else:
            data = (out / "HIGH.bin").read_bytes()
            if data == ref[0x2000:]:
                good += 1
                print(f"CE-158 {name:5} IDENTICAL  (high bank: {', '.join(high_on)})")
            else:
                print(f"CE-158 {name:5} DIFFERENT  (high bank: {first_difference(data, ref[0x2000:], 0x8000)})")
        # The low bank, for the record.
        syms = symbols(out / "HIGH.sym") if not err else {}
        write_exp(out / "CE-158_ROM_HIGH.exp", {n: syms[n] for n in exported["HIGH"] if n in syms})
        lerr = assemble(cuasm, out / "CE-158_ROM_LOW.lh5801.asm", out / "LOW.bin", flags)
        if lerr:
            first = next((l for l in lerr.splitlines() if "error:" in l), lerr.splitlines()[0])
            print(f"       {'':5} (low bank, not counted: does not assemble from today's source: {first.split('error: ')[-1]})")
        else:
            low = (out / "LOW.bin").read_bytes()
            state = "identical" if low == ref[:0x2000] else first_difference(low, ref[:0x2000], 0x8000)
            print(f"       {'':5} (low bank, not counted: {state})")
    return good, len(CE158_RECIPES)


def pc1500(cuasm: str, src: Path, out: Path) -> tuple[int, int]:
    files = [p.relative_to(src).as_posix() for p in sorted((src / "lib").glob("*.lib"))]
    files += ["PC-1500_ROM-A0x.lh5801.asm"]
    if not convert(cuasm, src, out, files):
        return 0, len(PC1500_VERSIONS)
    good = 0
    for v in PC1500_VERSIONS:
        flags = {x: int(x == v) for x in PC1500_VERSIONS}
        err = assemble(cuasm, out / "PC-1500_ROM-A0x.lh5801.asm", out / f"{v}.bin", flags)
        if err:
            print(f"PC-1500 {v}  ASSEMBLY FAILED\n{err}")
            continue
        data = (out / f"{v}.bin").read_bytes()
        ref = (src / f"PC-1500_ROM-{v}.bin").read_bytes()
        if data == ref:
            good += 1
            print(f"PC-1500 {v}  IDENTICAL")
        else:
            print(f"PC-1500 {v}  DIFFERENT  ({first_difference(data, ref, 0xC000)})")
    return good, len(PC1500_VERSIONS)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--src", default=str(SRC), help="the folder holding both clones")
    ap.add_argument("--keep", action="store_true", help="keep the converted sources and outputs")
    args = ap.parse_args()
    src = Path(args.src)
    repos = {"ce158": src / "Sharp_CE-158", "pc1500": src / "Sharp_PC-1500_ROM_Disassembly"}
    missing = [str(p) for p in repos.values() if not p.is_dir()]
    if missing:
        print(f"no clone at {', '.join(missing)} (set CUASM_BIRT or --src)", file=sys.stderr)
        return 2
    out = REPO / "oracle" / "out" / "m2tasm"
    shutil.rmtree(out, ignore_errors=True)
    g1, n1 = ce158(args.cuasm, repos["ce158"], out / "ce158")
    g2, n2 = pc1500(args.cuasm, repos["pc1500"], out / "pc1500")
    if not args.keep:
        shutil.rmtree(out, ignore_errors=True)
    print(f"{g1 + g2}/{n1 + n2} IDENTICAL")
    return 0 if g1 + g2 == n1 + n2 else 1


if __name__ == "__main__":
    sys.exit(main())
