#!/usr/bin/env python3
"""M4 gate 3 (PLAN §11): the corpus. Every instruction line of the SDK's `machines/*/disasm/**/*.asm` (sc61860,
lh5801, lh5803, z80: the ROM disassemblies, written by ROM-Dev's emitters) carries its address and bytes in a
trailing comment, `insn ; AAAA  BYTES …`. Each file is assembled by cuasm (its symbols, from the debug info), its
instruction lines' bytes (from the comments) are put at their addresses, and `cuasm disasm --cpu (the file's .cpu)
--names THE_FILE --json --at …` decodes each one. The decoded text must equal the line's instruction, up to white
space and the case of hex digits, with the same length.

Operands are compared one by one (split at the commas outside parentheses). Where the texts differ, both are
evaluated with the file's symbols (`$` is the line's address; names, numbers, `+`, `-`, `lo()`, `hi()`, inside
the same `(…)` or `#(…)`):

- **The name rule:** an operand that is a name in the source and a number in cuasm's text is equal when the name's
  value equals the number. The decoder names only words (targets, 16-bit immediates, absolute addresses), never a
  byte, a Z80 port or an LH5801 ME1 address (disasm.rs `Names`), while the corpus writes Z80 ports by name
  (`out (P_CGC), a`), LH5801 ME1 registers by name (`sta #(CE150_MSK_REG)`), and now and then a byte constant.
- **The allow-list** (`ALLOW`, a class each with its reason): other differences of spelling whose values are
  equal. A class no line needs any more fails the gate.

Anything else is a disagreement: listed, and the gate fails. Lines that are not instructions (`.db`, `.dw`,
constants, labels, comments, and the SC61860 `.case` entries after `dtc`, which carry no address comment and which
a linear decode does not reach: `decode_case` is the library's) are not compared.

Usage: oracle/m4_corpus.py [--cuasm PATH] [-v]
Env:   CUASM_SDK (default ../Calc-U-SDK beside this repo)
"""

import argparse
import json
import re
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO / "oracle"))
from common import SDK  # noqa: E402

LINE = re.compile(r"^\s*(?:([A-Za-z_]\w*):\s*)?([a-z][a-z0-9]*)\b([^;=]*);\s*([0-9A-Fa-f]{4})\s+([0-9A-Fa-f]+)\b")
NAME = re.compile(r"[A-Za-z_]\w*")
NUM = re.compile(r"(?:0[xX][0-9A-Fa-f]+|\d+)")
TOKEN = re.compile(r"\s*(0[xX][0-9A-Fa-f]+|\d+|[A-Za-z_]\w*|\$|[-+()])")

# Spellings of one value that differ otherwise than by the name rule: class -> reason.
ALLOW = {
    "lo/hi": "the source writes a byte as `lo(NAME)` / `hi(NAME)` (the CE-158 sources' address halves); the decoder "
             "never names a byte, it prints the number",
    "expression": "the source writes a word as an expression (`PWR10W - 4`, `$ + 84`: the emitters' offsets into "
                  "a table and relative jumps into unnamed bytes); the decoder prints the value (a name or a number)",
    "number->name": "the source writes a word as a number where the file has a name of that value (`ld hl, "
                    "0x0014` with the port `P_DIVRST = 0x14`); the decoder names every word the names know, the "
                    "emitters only the words their .ann marks as addresses",
    "alias": "two constants of one value (`call nz, EXROMCAL` with the port `P_SERU = 0x15`, both constants in "
             "PC1600.inc, the entry point being in another bank): `cuasm disasm --names` puts a label before a "
             "constant, but between two constants it takes the first the file gives, the emitters the entry point",
}


def operands(text: str) -> list[str]:
    """The operands of an instruction's text (after the mnemonic), split at the commas outside parentheses."""
    out, depth, cur = [], 0, ""
    for ch in text:
        if ch == "," and depth == 0:
            out.append(cur.strip())
            cur = ""
            continue
        depth += (ch == "(") - (ch == ")")
        cur += ch
    return out + [cur.strip()] if cur.strip() else out


def norm(text: str) -> str:
    """No white space, hex digits in lower case."""
    return re.sub(r"0[xX][0-9A-Fa-f]+", lambda m: m.group(0).lower(), re.sub(r"\s", "", text))


def evaluate(text: str, syms: dict, here: int):
    """The value of a small expression (names, numbers, `$`, `+`, `-`, `lo()`, `hi()`, parentheses), or None."""
    toks, pos = [], 0
    while pos < len(text.rstrip()):
        m = TOKEN.match(text, pos)
        if not m:
            return None
        toks.append(m.group(1))
        pos = m.end()

    def term(i):
        if i >= len(toks):
            raise ValueError
        t = toks[i]
        if t == "-":
            v, i = term(i + 1)
            return -v, i
        if t == "(":
            v, i = expr(i + 1)
            if toks[i:i + 1] != [")"]:
                raise ValueError
            return v, i + 1
        if t in ("lo", "hi") and toks[i + 1:i + 2] == ["("]:
            v, i = term(i + 1)
            return (v & 0xFF if t == "lo" else v >> 8 & 0xFF), i
        if t == "$":
            return here, i + 1
        if NUM.fullmatch(t):
            return int(t, 0), i + 1
        if t in syms:
            return syms[t], i + 1
        raise ValueError

    def expr(i):
        v, i = term(i)
        while i < len(toks) and toks[i] in "+-":
            w, j = term(i + 1)
            v, i = (v + w if toks[i] == "+" else v - w), j
        return v, i

    try:
        v, i = expr(0)
    except (ValueError, IndexError):
        return None
    return v & 0xFFFF if i == len(toks) else None


def unwrap(s: str, c: str):
    """The two operands without a common `#(…)` / `(…)`, and that wrapper."""
    for pre in ("#(", "("):
        if s.startswith(pre) and c.startswith(pre) and s.endswith(")") and c.endswith(")"):
            return s[len(pre):-1].strip(), c[len(pre):-1].strip(), pre
    return s, c, ""


def classify(s: str, c: str, syms: dict, here: int, mnem: str):
    """How the source operand `s` and cuasm's `c` differ: None if they are equal as written, `rule:…` for the name
    rule, an `ALLOW` class, or `differ` when their values are not equal (or not known)."""
    if norm(s) == norm(c):
        return None
    si, ci, wrap = unwrap(s, c)
    vs, vc = evaluate(si, syms, here), evaluate(ci, syms, here)
    if vs is None or vs != vc:
        return "differ"
    s_name, c_name = NAME.fullmatch(si) and si in syms, NAME.fullmatch(ci) and ci in syms
    if s_name and NUM.fullmatch(ci):
        return "rule: Z80 port" if mnem in ("in", "out") else "rule: ME1 address" if wrap == "#(" else "rule: other"
    if re.search(r"\b(lo|hi)\s*\(", si) and NUM.fullmatch(ci):
        return "lo/hi"
    if NUM.fullmatch(si) and c_name:
        return "number->name"
    if s_name and c_name:
        return "alias"
    if not s_name and not NUM.fullmatch(si):
        return "expression"
    return "differ"


def check_file(cuasm, d: Path, path: Path, stats: Counter, listed: list, verbose: bool):
    text = path.read_text(encoding="latin-1")
    rel = path.relative_to(SDK / "machines")
    cpu = re.search(r"^\s*\.cpu\s+(\w+)", text, re.M).group(1)
    r = subprocess.run([cuasm, str(path), "--raw", "--debug", "-o", str(d / "f.bin")], capture_output=True, text=True)
    if r.returncode:
        listed.append(f"{rel}: assembly failed: {r.stderr.strip()[:300]}")
        return
    syms = {s["name"]: s["value"] for s in json.loads((d / "f.dbg.json").read_text())["symbols"]}
    lines = []
    for n, l in enumerate(text.splitlines(), 1):
        m = LINE.match(l)
        if m:
            lines.append((n, (m.group(2) + m.group(3)).strip(), int(m.group(4), 16), bytes.fromhex(m.group(5))))
    lo = min(a for _, _, a, _ in lines)
    image = bytearray(b"\xFF" * (max(a + len(b) for _, _, a, b in lines) - lo))
    for _, _, a, b in lines:
        image[a - lo:a - lo + len(b)] = b
    (d / "img.bin").write_bytes(image)
    r = subprocess.run([cuasm, "disasm", "--cpu", cpu, "--org", hex(lo), "--names", str(path), "--json", "--at",
                        ",".join(hex(a) for _, _, a, _ in lines), str(d / "img.bin")], capture_output=True, text=True)
    if r.returncode:
        listed.append(f"{rel}: cuasm disasm failed: {r.stderr.strip()[:300]}")
        return
    dec = {i["addr"]: i for i in json.loads(r.stdout)}
    mine = Counter()
    for n, src, addr, bs in lines:
        i = dec.get(addr)
        problems, classes = [], []
        if i is None:
            problems.append("not decoded")
        else:
            if i["len"] != len(bs):
                problems.append(f"length {i['len']}, the comment {len(bs)}")
            smnem, _, sops = src.partition(" ")
            cmnem, _, cops = i["text"].partition(" ")
            so, co = operands(sops), operands(cops)
            if smnem != cmnem or len(so) != len(co):
                problems.append("text")
            else:
                for s, c in zip(so, co):
                    k = classify(s, c, syms, addr, smnem)
                    if k == "differ":
                        problems.append(f"`{s}` / `{c}`")
                    elif k:
                        classes.append(k)
        mine["lines"] += 1
        if problems:
            mine["differ"] += 1
            listed.append(f"{rel}:{n}  {addr:04X}  `{src}`  cuasm `{i['text'] if i else '-'}`  ({'; '.join(problems)})")
        else:
            mine["identical" if not classes else "by value"] += 1
            for k in set(classes):
                mine[k] += 1
                if verbose:
                    print(f"{k:16} {rel}:{n}  `{src}`  cuasm `{i['text']}`")
    stats.update(mine)
    stats["files"] += 1
    extra = ", ".join(f"{k} {v}" for k, v in sorted(mine.items()) if k not in ("lines", "identical", "differ"))
    print(f"{str(rel):60} {cpu:8} {mine['lines']:6} lines, {mine['identical']} identical"
          f"{', ' + extra if extra else ''}{', ' + str(mine['differ']) + ' DIFFER' if mine['differ'] else ''}")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("-v", action="store_true", help="every line compared by value, with its class")
    a = ap.parse_args()
    files = sorted(SDK.glob("machines/*/disasm/**/*.asm"))
    if not files:
        sys.exit(f"{SDK}: no machines/*/disasm/**/*.asm (set CUASM_SDK)")
    stats, listed = Counter(), []
    with tempfile.TemporaryDirectory() as d:
        for f in files:
            check_file(a.cuasm, Path(d), f, stats, listed, a.v)
    for l in listed:
        print(f"DIFFER   {l}")
    unused = [k for k in ALLOW if not stats[k]]
    for k in unused:
        print(f"UNUSED   allow-list class `{k}`: no line needs it any more")
    rule = sum(v for k, v in stats.items() if k.startswith("rule"))
    allowed = ", ".join(f"{k} {stats[k]}" for k in ALLOW)
    print(f"gate 3: {stats['lines']} instruction lines in {stats['files']}/{len(files)} files: {stats['identical']} "
          f"identical, {stats['by value']} equal by value (name rule {rule}; allowed: {allowed}), "
          f"{len(listed)} disagreement(s)")
    return 1 if listed or unused or stats["files"] != len(files) else 0


if __name__ == "__main__":
    sys.exit(main())
