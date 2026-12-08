"""Helpers the oracle gates share: the SDK's sources at a tag, the corpus gate (convert, assemble, compare MD5s), the
sweeps' recorded answers, their parallel runner and their comparison."""

import hashlib
import json
import os
import re
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SDK = Path(os.environ.get("CUASM_SDK", REPO.parent / "Calc-U-SDK"))
SHARP = Path(os.environ.get("CUASM_SHARP", Path.home() / "Development" / "sharp"))
CUASM = str(REPO / "target" / "release" / "cuasm")
# A corpus source's header: `; ROM file: PC-1500-ROM/dumps/a03/PC-1500-A03.BIN  (MD5 …)`.
HEADER = re.compile(r"^; ROM file: (\S+)\s+\(MD5 ([0-9a-f]{32})\)", re.M)


def run(cmd: list, cwd: Path | None = None) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], cwd=cwd, capture_output=True, text=True, encoding="latin-1")


def disasm_at(cuasm, d: Path, cpu: str, image: dict, at, extra=()):
    """`cuasm disasm --json --at` over the sparse image {address: byte} (gaps 0xFF): (address -> decoded object,
    None), or (None, cuasm's message)."""
    lo, hi = min(image), max(image) + 1
    data = bytearray(b"\xFF" * (hi - lo))
    for a, b in image.items():
        data[a - lo] = b
    (d / "img.bin").write_bytes(data)
    r = run([cuasm, "disasm", "--cpu", cpu, "--org", hex(lo), *extra, "--json", "--at", ",".join(hex(a) for a in at),
             d / "img.bin"])
    if r.returncode:
        return None, r.stderr.strip()
    return {i["addr"]: i for i in json.loads(r.stdout)}, None


def sdk_git(*argv: str) -> str:
    """`git` in the SDK, its output (latin-1)."""
    return subprocess.run(["git", "-C", str(SDK), *argv], capture_output=True, text=True, check=True,
                          encoding="latin-1").stdout


def sdk_show(ref: str, path: str) -> str:
    """A file of the SDK at `ref`, nothing checked out."""
    return sdk_git("show", f"{ref}:{path}")


def corpus_gate(cuasm: str, dialect: str, srcs: list[tuple[str, str]], out: Path, width: int, keep: bool) -> int:
    """Each (name, text) source converted from `dialect` and assembled: the binary's MD5 and the debug
    info's `outputs[].md5` must equal the header's (`; ROM file: DUMP  (MD5 …)`). Prints a line per source and the
    count; the exit code."""
    out.mkdir(parents=True, exist_ok=True)
    good = 0
    for name, text in srcs:
        stem = name.replace("/", "-")
        m = HEADER.search(text[:2000])
        if not m:
            print(f"{name:{width}} NO HEADER")
            continue
        md5 = m.group(2)
        conv, binf, orig = out / f"{stem}.asm", out / f"{stem}.bin", out / f"{stem}.{dialect}.asm"
        orig.write_text(text, encoding="latin-1")
        r = subprocess.run([cuasm, "convert", "--from", dialect, str(orig), "-o", str(conv)],
                           capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{name:{width}} CONVERT FAILED\n{r.stderr[-1500:]}")
            continue
        r = subprocess.run([cuasm, str(conv), "-o", str(binf), "--debug"], capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{name:{width}} ASSEMBLY FAILED\n{r.stderr[-1500:]}")
            continue
        data = binf.read_bytes()
        got = hashlib.md5(data).hexdigest()
        dbg = json.loads((out / f"{stem}.dbg.json").read_text())
        dbg_md5 = [o.get("md5") for o in dbg.get("outputs", [])]
        if got == md5 and dbg_md5 == [md5]:
            good += 1
            print(f"{name:{width}} IDENTICAL")
        else:
            where = ""
            dump = next((p for p in SHARP.glob(f"*/{m.group(1)}") if p.is_file()), None)
            if dump:
                ref = dump.read_bytes()
                diff = next((i for i in range(min(len(ref), len(data))) if ref[i] != data[i]), None)
                where = f", first difference at byte {diff:#x}" if diff is not None else f", length {len(ref)}"
            print(f"{name:{width}} DIFFERENT (length {len(data)}, md5 {got}, debug {dbg_md5}{where})")
        if not keep:
            for f in out.glob(f"{stem}.*"):
                f.unlink()
    print(f"{good}/{len(srcs)} IDENTICAL")
    return 0 if good == len(srcs) else 1


def run_all(fn, items):
    """fn(tmpdir, item) for every item, in parallel, each worker with its own directory."""
    def chunk(part):
        with tempfile.TemporaryDirectory() as d:
            return [fn(Path(d), it) for it in part]
    parts = [items[i::8] for i in range(8)]
    with ThreadPoolExecutor(8) as ex:
        results = list(ex.map(chunk, parts))
    out = {}
    for part, res in zip(parts, results):
        out.update(zip(part, res))
    return out


def read_expected(path: Path) -> dict:
    """A sweep's recorded answers: line -> bytes, or None for refused."""
    out = {}
    for row in path.read_text().splitlines():
        if row and not row.startswith("#"):
            line, ans = row.split("\t")
            out[line] = None if ans == "refused" else bytes.fromhex(ans)
    return out


def write_expected(path: Path, header: list[str], answers: dict):
    """A sweep's answers (line -> bytes or None), after the `#` header lines."""
    path.parent.mkdir(exist_ok=True)
    rows = header + [f"{line}\t{b.hex().upper() if b is not None else 'refused'}" for line, b in answers.items()]
    path.write_text("\n".join(rows) + "\n")


def cuasm_case(tool, d: Path, cpu: str, org: int, line: str):
    """One instruction at `org` assembled by cuasm: (bytes, "") or (None, its first message)."""
    (d / "c.asm").write_text(f".cpu {cpu}\n.org 0x{org:04X}\n        {line}\n")
    out = d / "c.bin"
    out.unlink(missing_ok=True)
    r = subprocess.run([tool, str(d / "c.asm"), "-o", str(out)], capture_output=True, text=True)
    if r.returncode != 0:
        return None, r.stderr.strip().splitlines()[0]
    return out.read_bytes(), ""


def compare(lines, theirs, ours, *, tool: str, missing: str, allow: dict, truncated, trunc_why: str,
            verbose: bool) -> int:
    """A sweep's verdict: each line's answer from `tool` (`theirs`, line -> bytes or None) against cuasm's (`ours`,
    line -> (bytes or None, message)). A disagreement passes when `truncated(line, theirs, ours, message)` (the
    other tool truncated silently) or when the allow-list has the line; an allow-list entry no longer used fails.
    `missing` is the advice for a line without an answer. Prints the findings; the exit code."""
    bad, used = 0, set()
    fmt = lambda b: "refused" if b is None else b.hex().upper()
    for line in lines:
        if line not in theirs:
            print(f"MISSING  {line}: {missing}")
            bad += 1
            continue
        t, (o, why) = theirs[line], ours[line]
        same = t == o
        if not same and truncated(line, t, o, why):
            if verbose:
                print(f"allowed  {line}: {tool} {fmt(t)}, cuasm refused ({trunc_why})")
        elif not same and line in allow:
            used.add(line)
            if verbose:
                print(f"allowed  {line}: {tool} {fmt(t)}, cuasm {fmt(o)} ({allow[line]})")
        elif not same:
            bad += 1
            print(f"DIFFER   {line}: {tool} {fmt(t)}, cuasm {fmt(o)} {why}")
        elif verbose:
            print(f"same     {line}: {fmt(o)}")
    for line in sorted(set(allow) - used):
        print(f"UNUSED   allow-list entry `{line}`: the outcomes agree now")
        bad += 1
    print(f"gate 1: {len(lines)} cases, {bad} disagreement(s) outside the allow-list ({len(used)} allowed)")
    return 1 if bad else 0
