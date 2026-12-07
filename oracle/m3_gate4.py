#!/usr/bin/env python3
"""M3 gate 4 (PLAN §11): debugger parity. Writes Calc-U-1600's cuasm fixtures, which its test compares with zasm's.

The cases, each with zasm's listing (`.lst`, `zasm -uwy`) and binary frozen in Calc-U-1600's
`tests/fixtures/listings/zasm/`:

- `pc1600-program`, `pc1600-bus-rom`: the SDK's 2 PC-1600 templates at its tag CUASM_SDK_REF (`{{name}}` filled
  with that name), with the zasm `PC1600.inc` the program includes (the zasm reader walks the sources);
- `hostdrive`: Calc-U-1600's host-drive ROM (`firmware/pc1600-hostdrive/hostdrive.asm`), frozen as it was;
- `include_main` (with `include_part.asm`), `page-b`, `pc1600-rom-dumper`: Calc-U's zasm listing fixtures.

For each, this script:

1. converts the source with `cuasm convert --from zasm` (and its include beside it: `PC1600.inc`, whose far-call
   macros become banked constants, `include_part.asm`);
2. assembles it with `cuasm --debug` and checks that its binary equals zasm's;
3. writes the converted source, the binary and the `.dbg.json` into `tests/fixtures/cuasm/`, and where the
   conversion moved lines (zasm's `a \\ b` is two cuasm lines), `NAME.lines`: for each line of the converted source,
   the zasm line it came from.

The comparison itself is Calc-U-1600's test `cuasm_listing_parity_with_zasm` (tests/cuasm_listing_tests.cpp): both
listings read through the product's listing formats, the maps address → (file name, line, bytes) and the symbols
equal (cuasm's lines through `NAME.lines`; zasm's segment symbols `CODE`, `CODE_end`, `CODE_size` and cuasm's banked
constants for zasm's far-call macros are the known differences).

Frozen (PLAN §8.1): zasm's outputs are the fixtures' `.lst` and `.bin`. `--zasm PATH` makes the templates' and
hostdrive's again (from the SDK's tag and Calc-U's firmware), and the `.bin` of include_main and page-b (their
`.lst` belong to Calc-U's listing tests and are only read).

Usage: oracle/m3_gate4.py [--cuasm PATH] [--check] [--zasm PATH]   (--check: write nothing, only report differences)
Env:   CALCU_DIR (default ../Calc-U), CUASM_SDK (default ../Calc-U-SDK), CUASM_SDK_REF (default v0.3.0; both only
       with --zasm)
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
CALCU = Path(os.environ.get("CALCU_DIR", REPO.parent / "Calc-U"))
SDK = Path(os.environ.get("CUASM_SDK", REPO.parent / "Calc-U-SDK"))
SDK_REF = os.environ.get("CUASM_SDK_REF", "v0.3.0")
PRODUCT = CALCU / "products" / "calc-u-1600"
FIXTURES = PRODUCT / "tests" / "fixtures"
ZASM_DIR = FIXTURES / "listings" / "zasm"
TEMPLATES = ["pc1600-program", "pc1600-bus-rom"]
HOSTDRIVE = PRODUCT / "firmware" / "pc1600-hostdrive" / "hostdrive.asm"
# name: the includes it needs converted beside it
CASES = {
    "pc1600-program": ["PC1600.inc"],
    "pc1600-bus-rom": [],
    "hostdrive": [],
    "include_main": ["include_part.asm"],
    "page-b": [],
    "pc1600-rom-dumper": [],
}


def run(cmd: list, cwd: Path) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], cwd=cwd, capture_output=True, text=True, encoding="latin-1")


def freeze(zasm: Path) -> bool:
    """zasm's listing and binary of the templates and hostdrive (with their sources and `PC1600.inc`) and the
    binaries of include_main and page-b, into ZASM_DIR."""
    def git_show(path: str) -> str:
        return subprocess.run(["git", "-C", str(SDK), "show", f"{SDK_REF}:{path}"], capture_output=True, text=True,
                              check=True, encoding="latin-1").stdout

    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        (work / "PC1600.inc").write_text(git_show("machines/pc1600/include/PC1600.inc"), encoding="latin-1")
        for name in TEMPLATES:
            src = git_show(f"machines/pc1600/templates/{name}/NAME.asm").replace("{{name}}", name)
            (work / f"{name}.asm").write_text(src, encoding="latin-1")
        shutil.copy(HOSTDRIVE, work / "hostdrive.asm")
        for name in ("include_main", "include_part", "page-b"):
            shutil.copy(ZASM_DIR / f"{name}.asm", work / f"{name}.asm")
        made = TEMPLATES + ["hostdrive", "include_main", "page-b"]
        for name in made:
            r = run([zasm, "-uwy", f"{name}.asm", f"{name}.lst", f"{name}.bin"], work)
            if r.returncode != 0 or not (work / f"{name}.bin").exists():
                print(f"{name:18} zasm FAILED\n{r.stdout}{r.stderr}")
                return False
        files = ["PC1600.inc"] + [f"{n}.{e}" for n in TEMPLATES + ["hostdrive"] for e in ("asm", "lst", "bin")]
        files += ["include_main.bin", "page-b.bin"]
        for f in files:
            shutil.copy(work / f, ZASM_DIR / f)
    print(f"zasm's listings and binaries written to {ZASM_DIR}")
    return True


def comment_at(s: str) -> int:
    """The index of the comment's `;` in a zasm line, outside strings (zasm.rs `comment_at`, `af'` included)."""
    i = 0
    while i < len(s):
        c = s[i]
        if c == ";":
            return i
        if c == "'" and i >= 2 and s[i - 2:i].lower() == "af" and (i == 2 or not (s[i - 3].isalnum() or s[i - 3] in "_.")):
            i += 1
        elif c in "\"'":
            j = s.find(c, i + 1)
            i = len(s) if j < 0 else j + 1
        else:
            i += 1
    return len(s)


def statements(line: str) -> int:
    """How many cuasm lines the zasm converter makes of a zasm line: one per non-empty `\\` part of a statement line."""
    code = line[:comment_at(line)]
    t = code.strip()
    if not t or t.startswith("#") or re.match(r"^\w+:{0,2}\s+(equ|defl|set|macro)\b|^\w+:{0,2}\s*=", code, re.I):
        return 1
    parts, depth, cur, i = [], 0, "", 0
    while i < len(code):
        c = code[i]
        if c in "\"'" and not (c == "'" and code[max(0, i - 2):i].lower() == "af"):
            j = code.find(c, i + 1)
            j = len(code) if j < 0 else j + 1
            cur += code[i:j]
            i = j
            continue
        if c == "\\":
            parts.append(cur)
            cur = ""
        else:
            cur += c
        i += 1
    parts.append(cur)
    # The label (or nothing) stays with the first part; later empty parts give no line.
    return max(1, 1 + sum(1 for p in parts[1:] if p.strip()))


def line_map(zasm_src: str, cuasm_src: str) -> list[int] | None:
    """For each line of the converted source, the zasm line it came from; None when no line moved. Raises when the
    two do not line up (the comment of a line that stayed one line must be the same)."""
    z = zasm_src.splitlines()
    c = cuasm_src.splitlines()
    if len(z) == len(c):
        return None
    out: list[int] = []
    i = 0
    for j, zl in enumerate(z, 1):
        if i < len(c) and c[i].strip() == ".cpu z80" and "#target" not in zl.lower() and zl.strip():
            out.append(j)  # inserted before the first `org`: no empty line was there to take it
            i += 1
        k = statements(zl)
        if k == 1 and i < len(c):
            zc, cc = zl[comment_at(zl):], c[i][comment_at(c[i]):]
            if zc.strip() != cc.strip():
                raise ValueError(f"zasm line {j} and cuasm line {i + 1} do not line up: {zl!r} / {c[i]!r}")
        out.extend([j] * k)
        i += k
    if i != len(c):
        raise ValueError(f"{len(z)} zasm lines give {i} cuasm lines, the converted source has {len(c)}")
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--check", action="store_true", help="write nothing into Calc-U")
    ap.add_argument("--zasm", help="make the frozen zasm listings and binaries again with this zasm")
    args = ap.parse_args()
    if not FIXTURES.exists():
        print(f"missing: {FIXTURES}", file=sys.stderr)
        return 2
    if args.zasm and not args.check and not freeze(Path(args.zasm).resolve()):
        return 1

    bad = 0
    outputs: dict[str, list[str]] = {}
    maps: dict[str, list[int] | None] = {}
    with tempfile.TemporaryDirectory() as tmp:
        cu = Path(tmp)
        for name, includes in CASES.items():
            ok = True
            for inc in includes:
                conv = run([args.cuasm, "convert", "--from", "zasm", ZASM_DIR / inc, "-o", cu / inc], cu)
                if conv.returncode != 0:
                    print(f"{inc} convert FAILED\n{conv.stderr}")
                    ok = False
            src = ZASM_DIR / f"{name}.asm"
            conv = run([args.cuasm, "convert", "--from", "zasm", src, "-o", cu / f"{name}.asm"], cu)
            asm = ok and conv.returncode == 0 and run([args.cuasm, "--debug", f"{name}.asm"], cu)
            if not asm or asm.returncode != 0:
                print(f"{name:18} FAILED\n{conv.stderr}{asm.stderr if asm else ''}")
                bad += 1
                continue
            files = [o["file"] for o in json.loads((cu / f"{name}.dbg.json").read_text())["outputs"]]
            outputs[name] = files
            same = len(files) == 1 and (cu / files[0]).read_bytes() == (ZASM_DIR / f"{name}.bin").read_bytes()
            try:
                maps[name] = line_map(src.read_text(encoding="latin-1"), (cu / f"{name}.asm").read_text())
            except ValueError as e:
                print(f"{name:18} line map FAILED: {e}")
                bad += 1
                continue
            moved = "" if maps[name] is None else f" (lines moved: {name}.lines)"
            print(f"{name:18} {'IDENTICAL' if same else 'DIFFERENT'} binary{moved}")
            bad += not same
        if bad or args.check:
            print(f"{len(CASES) - bad}/{len(CASES)} IDENTICAL" + ("" if bad else "; nothing written (--check)"))
            return 1 if bad else 0
        out = FIXTURES / "cuasm"
        out.mkdir(exist_ok=True)
        for name in CASES:
            for f in [f"{name}.asm", f"{name}.dbg.json"] + outputs[name]:
                shutil.copy(cu / f, out / f)
            lines = out / f"{name}.lines"
            if maps[name] is None:
                lines.unlink(missing_ok=True)
            else:
                lines.write_text("".join(f"{z}\n" for z in maps[name]))
    print(f"{len(CASES)}/{len(CASES)} IDENTICAL; written to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
