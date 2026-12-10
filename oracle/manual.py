#!/usr/bin/env python3
"""The manual's examples: every ```asm block of docs/manual.md and README.md assembles, without a warning.

A block is assembled on its own, as `example.asm` in a scratch folder; `PC1600.inc` and the like are cuasm's
built-in includes. An HTML comment on the line before the block's fence changes that:

    <!-- check: skip -->           not a cuasm source (another assembler's), or a fragment that cannot stand alone
    <!-- check: cpu z80 -->        a fragment without `.cpu`: assembled with `--cpu z80`
    <!-- check: error "text" -->   must fail with a message that contains "text"

Usage: oracle/manual.py [--cuasm PATH] [-v]
"""

import argparse
import re
import shlex
import sys
import tempfile
from pathlib import Path

from common import CUASM, REPO, run

FILES = [REPO / "docs" / "manual.md", REPO / "README.md"]
CHECK = re.compile(r"^<!--\s*check:\s*(.*?)\s*-->\s*$")


def blocks(path: Path):
    """(line number, check words, text) of each ```asm block."""
    lines = path.read_text(encoding="utf-8").splitlines()
    i = 0
    while i < len(lines):
        if lines[i].strip() == "```asm":
            start = i + 1
            marker = CHECK.match(lines[i - 1].strip()) if i > 0 else None
            j = start
            while j < len(lines) and lines[j].strip() != "```":
                j += 1
            yield start, shlex.split(marker.group(1)) if marker else [], "\n".join(lines[start:j]) + "\n"
            i = j
        i += 1


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--cuasm", default=CUASM)
    ap.add_argument("-v", action="store_true", help="print every block's result")
    args = ap.parse_args()

    bad = total = skipped = 0
    for path in FILES:
        rel = path.relative_to(REPO)
        for line, check, text in blocks(path):
            total += 1
            where = f"{rel}:{line}"
            if check[:1] == ["skip"]:
                skipped += 1
                continue
            opts, expect = [], None
            if check[:1] == ["cpu"]:
                opts = ["--cpu", check[1]]
            elif check[:1] == ["error"]:
                expect = check[1]
            elif check:
                print(f"{where}: unknown check {check}")
                bad += 1
                continue
            with tempfile.TemporaryDirectory() as d:
                (Path(d) / "example.asm").write_text(text, encoding="utf-8")
                r = run([args.cuasm, *opts, "--list", "example.asm"], cwd=Path(d))
            msg = r.stderr.strip()
            if expect is not None:
                ok = r.returncode == 1 and expect in msg
                why = f"expected an error with {expect!r}, got exit {r.returncode}: {msg}"
            else:
                ok = r.returncode == 0 and not msg
                why = f"exit {r.returncode}: {msg}"
            if not ok:
                bad += 1
                print(f"{where}: FAIL {why}")
            elif args.v:
                print(f"{where}: ok")
    print(f"manual: {total - skipped - bad}/{total - skipped} examples assemble as shown ({skipped} skipped)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
