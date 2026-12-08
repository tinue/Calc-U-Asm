#!/usr/bin/env python3
"""M4 gate 2 (PLAN §11): the decoder against the frozen oracles. `cuasm disasm --json --at …` decodes each case at
its address; mnemonic, operands, length and target must be the oracle's (numbers compared by value, spaces ignored).

(a) Z80, z80dasm: m3_roundtrip.py's image (every row of tables/z80.toml, documented and undocumented, every bit /
    `rst` / `im` value), decoded by z80dasm 1.2.0 `-u` and recorded in oracle/expected/m3_roundtrip_z80dasm.txt.
    Under `.cpu z80u` every case must decode as z80dasm did, with z80dasm's spellings read as cuasm's
    (m3_roundtrip's `Z80DASM`: `sli` is `sll`, `in f,(c)` is `in (c)`, `rlc (ix+d) & ld b,(ix+d)` is
    `rlc (ix + d), b`), its jump/call/`rst` operand the target, and `undoc` set exactly on the undocumented rows'
    cases. Under `.cpu z80` the documented cases decode the same, the undocumented ones as `.db` (`data`) with the
    same instruction in the comment.
(b) LH5801, lh5801.py (PC-1600-ROM-Dev `tools/romdis/lh5801.py`): every opcode of its `PRI` and `FD` tables (the
    undocumented V rows included) with three operand samples (`LH_SAMPLES`), placed 8 bytes apart; lh5801.py's
    `decode` of each (mnemonic, operand kinds, values, length, target, vector, undocumented) is recorded in
    oracle/expected/m4_lh5801.txt. Both `.cpu lh5801` and `lh5803` must decode the same; a backward branch over 0
    bytes is `.db` (`data`, PLAN's invariant) but still the same instruction.
(c) SC61860, the Ref CSV (PC-1403-Ref `CPU/data/sc61860-opcodes.csv`): its columns op, mnemonic, operand, bytes,
    operation and status are recorded in oracle/expected/m4_sc61860_ref.csv. Every opcode (the `LP`/`CAL` ranges
    expanded) with two operand samples: the CSV's mnemonic (`?` dropped; CASE1 is `ptc`, CASE2 `dtc`), operand
    values (n, nm big-endian, l = op & 3F, ln = (op & 1F) * 256 + n, CASE1's count and address), byte count,
    status (`undoc`, `unknown` → `.db` without a mnemonic) and the target its operation writes to PC
    (`PC+1±n→PC`, `nm→PC`). Of a mnemonic with several opcodes (`nopw`, `nopt`, `liih`) exactly one decodes as an
    instruction, the others as `.db` (alternates, PLAN's invariant).

Genuine disagreements are on `ALLOW` (each with its reason); an entry no longer needed fails the gate.

The gate reads only recorded answers. `--lh5801 PATH --write-expected` records lh5801.py's answers again,
`--ref PATH --write-expected` the CSV (z80dasm's answers are m3_roundtrip.py's to record).

Usage: oracle/m4_oracles.py [--cuasm PATH] [--lh5801 PATH] [--ref CSV] [--write-expected] [-v]
"""

import argparse
import csv
import importlib.util
import json
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

import m3_roundtrip
import m3_sweep

REPO = Path(__file__).resolve().parent.parent
EXPECTED = REPO / "oracle" / "expected"
LH_FILE = EXPECTED / "m4_lh5801.txt"
REF_FILE = EXPECTED / "m4_sc61860_ref.csv"
REF_COLUMNS = ["op", "mnemonic", "operand", "bytes", "operation", "status"]
STEP = 8
# lh5801 samples: (origin, n, nn, m/M address, branch distance, vector byte).
LH_SAMPLES = [(0x4000, 0xA5, 0x3456, 0x789A, 0x12, 0x3E), (0x8000, 0x00, 0x0000, 0x0000, 0x00, 0x00),
              (0x0000, 0xFF, 0xFFFF, 0xFFFF, 0xFF, 0xF6)]
# sc61860 samples: (origin, the three bytes after the opcode); the second makes backward jumps wrap below 0.
SC_SAMPLES = [(0x4000, bytes([0x12, 0x34, 0x56])), (0x0004, bytes([0xFF, 0x80, 0x01]))]

# Genuine disagreements: (oracle, opcode as the oracle names it) -> reason.
ALLOW = {
    ("ref", "69"): "CASE2 (`dtc`): the CSV counts its jump table (`4+3d` bytes); the decoder reads the opcode alone "
                   "(1 byte) and the entries one by one with `decode_case`, since a linear decode cannot tell a "
                   "table from code (PLAN §11, M4)",
}


def cuasm_decode(cuasm, d: Path, cpu: str, image: dict, at) -> dict:
    """`cuasm disasm --json --at` over the sparse image {address: byte}: address -> decoded object."""
    lo, hi = min(image), max(image) + 1
    data = bytearray(b"\xFF" * (hi - lo))
    for a, b in image.items():
        data[a - lo] = b
    (d / "img.bin").write_bytes(data)
    r = subprocess.run([cuasm, "disasm", "--cpu", cpu, "--org", hex(lo), "--json", "--at",
                        ",".join(hex(a) for a in at), str(d / "img.bin")], capture_output=True, text=True)
    if r.returncode:
        sys.exit(f"cuasm disasm --cpu {cpu}: {r.stderr.strip()[:500]}")
    return {i["addr"]: i for i in json.loads(r.stdout)}


def number(text: str):
    """A cuasm number (`0x1A`, `-0x7E`, `18`) as an int, wrapped to 16 bits; None if it is none."""
    try:
        return int(text.replace(" ", ""), 0) & 0xFFFF
    except ValueError:
        return None


class Verdict:
    def __init__(self, verbose):
        self.bad, self.used, self.verbose = 0, set(), verbose

    def case(self, key, label, problems):
        """One case's problems; allowed when `key` is on `ALLOW`."""
        if problems and key in ALLOW:
            self.used.add(key)
            if self.verbose:
                print(f"allowed  {label}: {'; '.join(problems)} ({ALLOW[key]})")
        elif problems:
            self.bad += 1
            if self.bad <= 40:
                print(f"DIFFER   {label}: {'; '.join(problems)}")
        elif self.verbose:
            print(f"same     {label}")
        return not problems or key in ALLOW


# ---------------------------------------------------------------------------------------------- (a) z80dasm

def z80_cases():
    """(cuasm line, size, undoc) as m3_roundtrip.cases() builds them, in its order."""
    out = []
    for r in tomllib.loads(m3_sweep.TABLE.read_text())["op"]:
        if "of" in r:
            continue
        ops = [o.strip() for o in r.get("ops", "").split(",") if o.strip()]
        texts = [[]]
        for o in ops:
            texts = [t + [v] for t in texts for v in m3_roundtrip.EVERY.get(o, [m3_roundtrip.VALUE.get(o, o)])]
        out += [(f"{r['mnem']} {', '.join(t)}".strip(), m3_sweep.size(r["prefix"], ops), r.get("undoc", False))
                for t in texts]
    assert [c[:2] for c in out] == m3_roundtrip.cases(), "m3_roundtrip.cases() changed its order"
    return out


def z80dasm_absolute(addr: int, text: str) -> str:
    """z80dasm writes some relative jumps from `$` (`jr nz,$+20`): the target as an address instead."""
    return re.sub(r"\$([+-]\d+)$", lambda m: f"0{(addr + int(m.group(1))) & 0xFFFF:04x}h", text)


def z80dasm_target(text: str):
    """The target z80dasm's text names: the number after jp/jr/call/djnz/rst (not `jp (hl)`)."""
    m = re.fullmatch(r"(jp|jr|call|djnz|rst)\s+(?:\w+,)?([0-9a-f]+h?)", text)
    if not m:
        return None
    v = m.group(2)
    return int(v[:-1], 16) if v.endswith("h") else int(v)


def gate_z80(cuasm, d: Path, v: Verdict) -> int:
    cs = z80_cases()
    src, out = d / "rt.asm", d / "rt.bin"
    src.write_text(f".cpu z80u\n.org 0x{m3_roundtrip.ORG:04X}\n" + "".join(f"        {c}\n" for c, _, _ in cs))
    r = subprocess.run([cuasm, str(src), "-o", str(out)], capture_output=True, text=True)
    if r.returncode:
        sys.exit(r.stderr)
    data = out.read_bytes()
    image = {m3_roundtrip.ORG + i: b for i, b in enumerate(data)}
    rec = [(int(p, 16), t) for p, t in (l.split("\t") for l in m3_roundtrip.EXPECTED.read_text().splitlines()
                                        if l and not l.startswith("#"))]
    if len(rec) != len(cs):
        sys.exit(f"{m3_roundtrip.EXPECTED.name}: {len(rec)} answers for {len(cs)} cases")
    at = [a for a, _ in rec]
    u = cuasm_decode(cuasm, d, "z80u", image, at)
    z = cuasm_decode(cuasm, d, "z80", image, at)
    ends = at[1:] + [m3_roundtrip.ORG + len(data)]
    good = 0
    for (addr, text), end, (line, _, undoc) in zip(rec, ends, cs):
        text, problems = z80dasm_absolute(addr, text), []
        i, j = u.get(addr), z.get(addr)
        if i is None or j is None:
            problems.append("not decoded")
        else:
            if m3_roundtrip.canon(m3_roundtrip.cuasm_spelling(text)) != m3_roundtrip.canon(i["text"]):
                problems.append(f"z80u `{i['text']}`, z80dasm `{text}`")
            if i["len"] != end - addr:
                problems.append(f"length {i['len']}, z80dasm {end - addr}")
            if i["target"] != z80dasm_target(text):
                problems.append(f"target {i['target']}, z80dasm {z80dasm_target(text)}")
            if i["data"] or i["undoc"] != undoc:
                problems.append(f"z80u data {i['data']}, undoc {i['undoc']}")
            if not undoc and j != i:
                problems.append(f"z80 decodes `{j['text']}`")
            if undoc and not (j["data"] and j["undoc"] and (j["mnem"], j["ops"], j["len"], j["target"]) ==
                              (i["mnem"], i["ops"], i["len"], i["target"])):
                problems.append(f"z80 decodes `{j['text']}` (want .db of the same)")
        good += v.case(("z80dasm", f"{addr:04X}"), f"z80 {addr:04X} {line}", problems)
    print(f"(a) z80dasm: {good}/{len(rec)} cases agree (z80u and z80)")
    return len(rec) - good


# ---------------------------------------------------------------------------------------------- (b) lh5801.py

def load_lh5801(path):
    spec = importlib.util.spec_from_file_location("lh5801", path)
    mod = importlib.util.module_from_spec(spec)
    sys.path.insert(0, str(Path(path).parent))
    spec.loader.exec_module(mod)
    return mod


def record_lh5801(path):
    """Every opcode of lh5801.py × LH_SAMPLES decoded by lh5801.py, written to LH_FILE."""
    L = load_lh5801(path)
    rows = []
    for org, n, nn, m, b, vec in LH_SAMPLES:
        pc = org
        for fd, table in ((0, L.PRI), (1, L.FD)):
            for code in sorted(table):
                mnem, ops, flow, _back = table[code]
                bs = bytearray([0xFD] if fd else []) + bytes([code])
                for o in ops:
                    if o == "n":
                        bs.append(n)
                    elif o == "v" and flow in ("vmj", "vcc"):
                        bs.append(vec)
                    elif o == "nn":
                        bs += nn.to_bytes(2, "big")
                    elif o in ("m", "M"):
                        bs += m.to_bytes(2, "big")
                    elif o == "b":
                        bs.append(b)
                L.rom[pc:pc + len(bs)] = bs
                dd = L.decode(pc)
                hx = lambda x: "-" if x is None else f"{x:04X}"
                rows.append("\t".join([f"{pc:04X}", bs.hex().upper(), dd.mnem, ",".join(dd.ops) or ".",
                                       ",".join("-" if x is None else f"{x:X}" for x in dd.vals) or ".",
                                       str(dd.len), hx(None if dd.vec is not None else dd.target), hx(dd.vec),
                                       "undoc" if dd.undoc else "doc"]))
                pc += STEP
    LH_FILE.write_text(
        "# lh5801.py's decode of every PRI/FD opcode with oracle/m4_oracles.py's three operand samples:\n"
        "# address, bytes, mnemonic, operand kinds, values (hex; - for a register), length, target, vector, status\n"
        "# (TAB-separated; `.` an empty list, `-` none).\n"
        "# Written by m4_oracles.py --lh5801 PATH --write-expected (PC-1600-ROM-Dev tools/romdis/lh5801.py); frozen\n"
        "# at M4 (PLAN §8.1). A vector call's target is its vector (lh5801.py's own target is the handler).\n"
        + "".join(r + "\n" for r in rows))


def gate_lh5801(cuasm, d: Path, v: Verdict) -> int:
    rec = [l.split("\t") for l in LH_FILE.read_text().splitlines() if l and not l.startswith("#")]
    image, at = {}, []
    for addr, hexb, *_ in rec:
        a = int(addr, 16)
        at.append(a)
        for k, b in enumerate(bytes.fromhex(hexb)):
            image[a + k] = b
    good = 0
    for cpu in ("lh5801", "lh5803"):
        dec = cuasm_decode(cuasm, d, cpu, image, at)
        for addr, hexb, mnem, kinds, vals, n, target, vec, status in rec:
            a, bs = int(addr, 16), bytes.fromhex(hexb)
            kinds = [] if kinds == "." else kinds.split(",")
            vals = [] if vals == "." else [None if x == "-" else int(x, 16) for x in vals.split(",")]
            want_target = int(vec, 16) if vec != "-" else int(target, 16) if target != "-" else None
            i, problems = dec.get(a), []
            if i is None:
                problems.append("not decoded")
            else:
                if i["mnem"] != mnem:
                    problems.append(f"mnemonic `{i['mnem']}`, lh5801.py `{mnem}`")
                want = [("num", bs[-1])] if mnem == "vej" else []
                for k, x in zip(kinds, vals):
                    if k == "b":
                        want.append(("num", want_target))
                    elif x is None:
                        want.append(("text", k))
                    else:
                        want.append(("wrap", ("#(" if k == "M" else "(" if k == "m" else "", x)))
                if len(i["ops"]) != len(want):
                    problems.append(f"operands {i['ops']}, lh5801.py {kinds} {vals}")
                for op, (how, w) in zip(i["ops"], want):
                    o = op.replace(" ", "")
                    if how == "text":
                        ok = o == w
                    elif how == "num":
                        ok = number(o) == w
                    else:
                        pre, x = w
                        ok = o.startswith(pre) and (not pre or o.endswith(")")) and \
                            number(o[len(pre):len(o) - bool(pre)]) == x
                    if not ok:
                        problems.append(f"operand `{op}`, lh5801.py {w}")
                if i["len"] != int(n) or bytes(i["bytes"]) != bs[:int(n)]:
                    problems.append(f"length {i['len']}, lh5801.py {n}")
                if i["target"] != want_target:
                    problems.append(f"target {i['target']}, lh5801.py {want_target}")
                if i["undoc"] != (status == "undoc"):
                    problems.append(f"undoc {i['undoc']}, lh5801.py {status}")
                zero_back = i["data"] and mnem in ("bch", "bcs", "bcr", "bhs", "bhr", "bvs", "bvr", "bzs", "bzr",
                                                    "lop") and bs[-1] == 0 and (bs[0] & 0x10 or mnem == "lop")
                if i["data"] and not zero_back:
                    problems.append("written as .db")
            label = f"{cpu} {addr} {hexb} {mnem}"
            good += v.case(("lh5801.py", hexb), label, problems)
    print(f"(b) lh5801.py: {good}/{2 * len(rec)} cases agree (lh5801 and lh5803)")
    return 2 * len(rec) - good


# ---------------------------------------------------------------------------------------------- (c) the Ref CSV

def record_ref(path):
    with open(path, newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    with open(REF_FILE, "w", newline="", encoding="utf-8") as f:
        f.write("# The SC61860 opcode table of PC-1403-Ref CPU/data/sc61860-opcodes.csv, the columns M4's gate 2 reads.\n"
                "# Written by oracle/m4_oracles.py --ref PATH --write-expected; frozen at M4 (PLAN §8.1).\n")
        w = csv.writer(f, lineterminator="\n")
        w.writerow(REF_COLUMNS)
        for r in rows:
            w.writerow([r[c] for c in REF_COLUMNS])


def gate_ref(cuasm, d: Path, v: Verdict) -> int:
    with open(REF_FILE, newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(l for l in f if not l.startswith("#")))
    cases = []  # (address, opcode, row, bytes, sample)
    image = {}
    for k, (org, sample) in enumerate(SC_SAMPLES):
        pc = org
        for r in rows:
            lo, _, hi = r["op"].partition("-")
            for code in range(int(lo, 16), int(hi or lo, 16) + 1):
                n = int(r["bytes"]) if r["bytes"].isdigit() else 1
                bs = bytes([code]) + sample[:n - 1]
                cases.append((pc, code, r, bs, k))
                for j, b in enumerate(bs):
                    image[pc + j] = b
                pc += STEP
    dec = cuasm_decode(cuasm, d, "sc61860", image, [c[0] for c in cases])
    good, real = 0, {}
    for pc, code, r, bs, k in cases:
        i, problems = dec.get(pc), []
        mnem = {"CASE1": "ptc", "CASE2": "dtc"}.get(r["mnemonic"], r["mnemonic"].rstrip("?").lower())
        unknown = r["status"] == "unknown"
        op, n = r["operand"], bs[1] if len(bs) > 1 else None
        want, target = [], None
        if r["mnemonic"] == "CASE1":
            want = [bs[1], bs[2] << 8 | bs[3]]
        elif op == "n":
            want = [n]
        elif op == "nm":
            want = [bs[1] << 8 | bs[2]]
        elif op == "l":
            want = [code & 0x3F]
        elif op == "ln":
            want = [(code & 0x1F) << 8 | n]
        if "PC+1+n→PC" in r["operation"]:
            target = want[0] = (pc + 1 + n) & 0xFFFF
        elif "PC+1-n→PC" in r["operation"]:
            target = want[0] = (pc + 1 - n) & 0xFFFF
        elif "nm→PC" in r["operation"] and op in ("nm", "ln"):
            target = want[0]
        if i is None:
            problems.append("not decoded")
        elif unknown:
            if not (i["data"] and i["mnem"] == "" and i["len"] == 1):
                problems.append(f"`{i['text']}`, the CSV: unknown")
        else:
            if i["mnem"] != mnem:
                problems.append(f"mnemonic `{i['mnem']}`, the CSV `{r['mnemonic']}`")
            if [number(o) for o in i["ops"]] != want:
                problems.append(f"operands {i['ops']}, the CSV {[hex(x) for x in want]}")
            if str(i["len"]) != r["bytes"]:
                problems.append(f"length {i['len']}, the CSV {r['bytes']}")
            if i["target"] != target:
                problems.append(f"target {i['target']}, the CSV {target}")
            if i["undoc"] != (r["status"] == "undoc"):
                problems.append(f"undoc {i['undoc']}, the CSV {r['status']}")
            if "-" not in r["op"]:
                real.setdefault((k, mnem), []).append((code, i["data"]))
        good += v.case(("ref", r["op"]), f"sc61860 {pc:04X} {bs.hex().upper()} {r['mnemonic']}", problems)
    # Alternates: one opcode of a mnemonic is its instruction, the others are .db.
    groups = bad_groups = 0
    for (k, mnem), codes in sorted(real.items()):
        if k:
            continue
        groups += 1
        if sum(not data for _, data in codes) != 1:
            bad_groups += 1
            v.bad += 1
            print(f"DIFFER   sc61860 {mnem}: opcodes {[(f'{c:02X}', 'db' if dt else 'insn') for c, dt in codes]}: "
                  f"want exactly one instruction")
    print(f"(c) the Ref CSV: {good}/{len(cases)} cases agree, {groups - bad_groups}/{groups} mnemonics with one "
          f"instruction opcode")
    return len(cases) - good + bad_groups


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cuasm", default=str(REPO / "target" / "release" / "cuasm"))
    ap.add_argument("--lh5801", help="lh5801.py to record (with --write-expected)")
    ap.add_argument("--ref", help="the Ref CSV to record (with --write-expected)")
    ap.add_argument("--write-expected", action="store_true")
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    if a.write_expected != bool(a.lh5801 or a.ref):
        ap.error("--write-expected goes with --lh5801 PATH and/or --ref PATH")
    if a.lh5801:
        record_lh5801(a.lh5801)
    if a.ref:
        record_ref(a.ref)
    v = Verdict(a.v)
    with tempfile.TemporaryDirectory() as d:
        bad = gate_z80(a.cuasm, Path(d), v) + gate_lh5801(a.cuasm, Path(d), v) + gate_ref(a.cuasm, Path(d), v)
    for key in sorted(set(ALLOW) - v.used):
        print(f"UNUSED   allow-list entry {key}: the decoder agrees now")
        bad += 1
    print(f"gate 2: {v.bad} disagreement(s) outside the allow-list ({len(v.used)} allowed)")
    return 1 if bad or v.bad else 0


if __name__ == "__main__":
    sys.exit(main())
