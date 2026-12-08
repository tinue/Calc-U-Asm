//! Turns the CPU tables (`tables/*.toml` at the repository root) into static Rust tables in `OUT_DIR`.
//!
//! The tables use a small subset of TOML, read here by hand so that the crate keeps no dependencies:
//! comments, `key = [ints]`, and `op = [ { key = value, … }, … ]` with one inline table per line, whose values
//! are strings, integers (decimal or `0x`) and booleans.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

#[derive(Debug, Clone)]
enum Val {
    Str(String),
    Int(i64),
    Bool(bool),
}

fn int(s: &str) -> Result<i64, String> {
    let s = s.trim();
    let r = match s.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16),
        None => s.parse(),
    };
    r.map_err(|_| format!("bad integer `{s}`"))
}

/// `{ a = 1, b = "x, y", c = true }` → map.
fn inline_table(s: &str) -> Result<BTreeMap<String, Val>, String> {
    let body = s
        .trim()
        .trim_end_matches(',')
        .trim()
        .strip_prefix('{')
        .and_then(|b| b.strip_suffix('}'))
        .ok_or_else(|| format!("not an inline table: `{s}`"))?;
    let mut map = BTreeMap::new();
    let mut rest = body.trim();
    while !rest.is_empty() {
        let eq = rest.find('=').ok_or_else(|| format!("missing `=` in `{rest}`"))?;
        let key = rest[..eq].trim().to_string();
        rest = rest[eq + 1..].trim_start();
        let (val, after) = if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').ok_or("unterminated string")?;
            (Val::Str(r[..end].to_string()), &r[end + 1..])
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            let t = rest[..end].trim();
            let v = match t {
                "true" => Val::Bool(true),
                "false" => Val::Bool(false),
                _ => Val::Int(int(t)?),
            };
            (v, &rest[end..])
        };
        if map.insert(key.clone(), val).is_some() {
            return Err(format!("duplicate key `{key}`"));
        }
        rest = after.trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    }
    Ok(map)
}

struct Table {
    lists: BTreeMap<String, Vec<i64>>,
    rows: Vec<BTreeMap<String, Val>>,
}

fn read_table(path: &Path) -> Result<Table, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut t = Table { lists: BTreeMap::new(), rows: Vec::new() };
    let mut in_rows = false;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let at = |e: String| format!("{}:{}: {e}", path.display(), n + 1);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if in_rows {
            if line == "]" {
                in_rows = false;
            } else {
                t.rows.push(inline_table(line).map_err(at)?);
            }
            continue;
        }
        let (key, val) = line.split_once('=').ok_or_else(|| at("expected `key = …`".into()))?;
        let (key, val) = (key.trim(), val.trim());
        if key == "op" && val == "[" {
            in_rows = true;
        } else {
            let inner = val
                .strip_prefix('[')
                .and_then(|v| v.strip_suffix(']'))
                .ok_or_else(|| at("expected a one-line array".into()))?;
            let ints = inner.split(',').filter(|s| !s.trim().is_empty()).map(int).collect::<Result<_, _>>();
            t.lists.insert(key.to_string(), ints.map_err(at)?);
        }
    }
    if in_rows {
        return Err(format!("{}: `op = [` not closed", path.display()));
    }
    Ok(t)
}

type Row = BTreeMap<String, Val>;

fn get_int(r: &Row, k: &str) -> Result<Option<i64>, String> {
    match r.get(k) {
        Some(Val::Int(i)) => Ok(Some(*i)),
        None => Ok(None),
        _ => Err(format!("`{k}` must be an integer in {r:?}")),
    }
}

fn get_bool(r: &Row, k: &str) -> Result<bool, String> {
    match r.get(k) {
        Some(Val::Bool(b)) => Ok(*b),
        None => Ok(false),
        _ => Err(format!("`{k}` must be a boolean in {r:?}")),
    }
}

fn get_str(r: &Row, k: &str) -> Result<Option<String>, String> {
    match r.get(k) {
        Some(Val::Str(v)) => Ok(Some(v.clone())),
        None => Ok(None),
        _ => Err(format!("`{k}` must be a string in {r:?}")),
    }
}

fn check_keys(r: &Row, allowed: &[&str]) -> Result<(), String> {
    match r.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!("unknown key `{k}` in {r:?}")),
        None => Ok(()),
    }
}

/// `code` and `last` (default `code`), checked to be an opcode range.
fn code_range(r: &Row) -> Result<(i64, i64), String> {
    let code = get_int(r, "code")?.ok_or_else(|| format!("missing `code` in {r:?}"))?;
    let last = get_int(r, "last")?.unwrap_or(code);
    if !(0..=255).contains(&code) || !(code..=255).contains(&last) {
        return Err(format!("bad opcode range in {r:?}"));
    }
    Ok((code, last))
}

/// `mnem`, checked to be lower-case letters (and digits, where `digits`).
fn mnem(r: &Row, digits: bool) -> Result<String, String> {
    let mnem = get_str(r, "mnem")?.ok_or_else(|| format!("missing `mnem` in {r:?}"))?;
    if mnem.is_empty() || !mnem.bytes().all(|b| b.is_ascii_lowercase() || digits && b.is_ascii_digit()) {
        let and = if digits { " and digits" } else { "" };
        return Err(format!("mnemonic `{mnem}` must be lower-case letters{and}"));
    }
    Ok(mnem)
}

/// `ops` (none when missing), and each operand kind's `Shape` constructor by `shape`.
fn shapes(r: &Row, shape: fn(&str) -> Result<String, String>) -> Result<(String, Vec<String>), String> {
    let ops = get_str(r, "ops")?.unwrap_or_default();
    let shapes = ops.split(',').map(str::trim).filter(|k| !k.is_empty()).map(shape).collect::<Result<_, _>>()?;
    Ok((ops, shapes))
}

/// The decoder's index (PLAN §11, M4): per prefix page, the 256 opcodes, each 0 (no row), `row + 1`, or
/// `0x8000 | dup` (a Z80 duplicate). Folded fields are unfolded: every opcode a row covers points at it. Fails on
/// an opcode two rows claim.
struct Index {
    pages: Vec<[u16; 256]>,
}

impl Index {
    fn new(pages: usize) -> Index {
        Index { pages: vec![[0; 256]; pages] }
    }

    fn set(&mut self, page: usize, code: i64, slot: u16, what: &str) -> Result<(), String> {
        let at = &mut self.pages[page][code as usize];
        if *at != 0 {
            return Err(format!("decode index: {what} opcode {code:02X} claimed twice"));
        }
        *at = slot;
        Ok(())
    }

    fn emit(&self, s: &mut String) {
        s.push_str("/// The decode index: per prefix page, 0 (no row), row + 1, or 0x8000 | duplicate.\n");
        writeln!(s, "pub(crate) static DECODE: [[u16; 256]; {}] = [", self.pages.len()).unwrap();
        for page in &self.pages {
            s.push_str("    [");
            for (i, v) in page.iter().enumerate() {
                if i % 32 == 0 {
                    s.push_str("\n        ");
                }
                write!(s, "{v}, ").unwrap();
            }
            s.push_str("\n    ],\n");
        }
        s.push_str("];\n");
    }
}

fn sc61860(t: &Table) -> Result<String, String> {
    let mut s = String::from("// Generated by build.rs from tables/sc61860.toml. Do not edit.\n\n");
    s.push_str("pub(crate) static OPS: &[Op] = &[\n");
    let mut seen = [false; 256];
    let mut index = Index::new(1);
    for (i, r) in t.rows.iter().enumerate() {
        check_keys(r, &["code", "last", "mnem", "operand", "undoc", "alt"])?;
        let (code, last) = code_range(r)?;
        let need = |k: &str| get_str(r, k)?.ok_or_else(|| format!("`{k}` must be a string in {r:?}"));
        let mnem = mnem(r, false)?;
        let operand = match need("operand")?.as_str() {
            "none" => "None",
            "imm8" => "Imm8",
            "imm16" => "Imm16",
            "rel+" => "RelFwd",
            "rel-" => "RelBack",
            "lp" => "Lp",
            "cal" => "Cal",
            "ptc" => "Ptc",
            o => return Err(format!("unknown operand kind `{o}`")),
        };
        for c in code..=last {
            if std::mem::replace(&mut seen[c as usize], true) {
                return Err(format!("opcode {c:02X} listed twice"));
            }
            index.set(0, c, i as u16 + 1, "")?;
        }
        let (undoc, alt) = (get_bool(r, "undoc")?, get_bool(r, "alt")?);
        writeln!(
            s,
            "    Op {{ code: 0x{code:02X}, last: 0x{last:02X}, mnem: {mnem:?}, operand: Kind::{operand}, \
             undoc: {undoc}, alt: {alt} }},"
        )
        .unwrap();
    }
    s.push_str("];\n\n");
    let unknown = t.lists.get("unknown").ok_or("missing `unknown = [...]`")?;
    for &u in unknown {
        if !(0..=255).contains(&u) || std::mem::replace(&mut seen[u as usize], true) {
            return Err(format!("unknown opcode {u:02X} is out of range or also a row"));
        }
    }
    if let Some(c) = seen.iter().position(|b| !b) {
        return Err(format!("opcode {c:02X} is neither a row nor unknown"));
    }
    let list: Vec<String> = unknown.iter().map(|u| format!("0x{u:02X}")).collect();
    writeln!(s, "pub(crate) static UNKNOWN: &[u8] = &[{}];", list.join(", ")).unwrap();
    index.emit(&mut s);
    Ok(s)
}

/// Register and condition names of the LH5801, the operand words that are not symbols.
const LH5801_REGS: [&str; 15] = ["a", "xl", "xh", "yl", "yh", "ul", "uh", "vl", "vh", "x", "y", "u", "v", "s", "p"];

/// One operand kind of `tables/lh5801.toml` → its `Shape` constructor.
fn lh5801_shape(k: &str) -> Result<String, String> {
    let reg = |r: &str| LH5801_REGS.contains(&r) && r.len() == 1;
    Ok(match k {
        "imm8" => "Shape::Imm8".into(),
        "imm16" => "Shape::Imm16".into(),
        "(abs)" => "Shape::Abs".into(),
        "#(abs)" => "Shape::Me1Abs".into(),
        "rel" => "Shape::Rel".into(),
        "vec" => "Shape::Vec".into(),
        "vej" => "Shape::Vej".into(),
        r if LH5801_REGS.contains(&r) => format!("Shape::Reg({r:?})"),
        _ => match k.strip_prefix("#(").or(k.strip_prefix('(')).and_then(|r| r.strip_suffix(')')) {
            Some(r) if reg(r) && k.starts_with('#') => format!("Shape::Me1({r:?})"),
            Some(r) if reg(r) => format!("Shape::Mem({r:?})"),
            _ => return Err(format!("unknown operand kind `{k}`")),
        },
    })
}

fn lh5801(t: &Table) -> Result<String, String> {
    /// A row as generated: page FD, opcode, mnemonic, shape constructors, direction.
    struct Gen {
        fd: bool,
        code: i64,
        mnem: String,
        shapes: Vec<String>,
        dir: &'static str,
        undoc: bool,
    }
    let mut rows = Vec::new();
    let mut seen = [[false; 256]; 2];
    let mut index = Index::new(2);
    for r in &t.rows {
        check_keys(r, &["page", "code", "last", "mnem", "ops", "dir", "undoc"])?;
        let fd = match get_int(r, "page")? {
            Some(0) => false,
            Some(0xFD) => true,
            Some(_) => return Err(format!("page must be 0x00 or 0xFD in {r:?}")),
            None => return Err(format!("missing `page` in {r:?}")),
        };
        let (code, last) = code_range(r)?;
        // `vej`'s range holds its even opcodes only.
        for c in (code..=last).step_by(if last > code { 2 } else { 1 }) {
            if std::mem::replace(&mut seen[fd as usize][c as usize], true) {
                return Err(format!("opcode {}{c:02X} listed twice", if fd { "FD " } else { "" }));
            }
            index.set(fd as usize, c, rows.len() as u16 + 1, if fd { "FD" } else { "" })?;
        }
        let mnem = mnem(r, true)?;
        let (_, shapes) = shapes(r, lh5801_shape)?;
        let has_rel = shapes.iter().any(|k| k == "Shape::Rel");
        let dir = match (get_str(r, "dir")?.as_deref(), has_rel) {
            (None, false) => "Dir::None",
            (Some("fwd"), true) => "Dir::Fwd",
            (Some("back"), true) => "Dir::Back",
            _ => return Err(format!("`dir` must be \"fwd\" or \"back\" exactly when an operand is `rel`: {r:?}")),
        };
        if (last != code) != (shapes.len() == 1 && shapes[0] == "Shape::Vej") {
            return Err(format!("only `vej` covers a range of opcodes: {r:?}"));
        }
        let undoc = get_bool(r, "undoc")?;
        rows.push(Gen { fd, code, mnem, shapes, dir, undoc });
    }
    let mut s = String::from("// Generated by build.rs from tables/lh5801.toml. Do not edit.\n\n");
    s.push_str("pub(crate) static OPS: &[Op] = &[\n");
    for g in &rows {
        // A forward branch carries the opcode of its backward twin.
        let back = match g.dir {
            "Dir::Fwd" => {
                let b = rows
                    .iter()
                    .find(|b| b.dir == "Dir::Back" && b.mnem == g.mnem && b.shapes == g.shapes && b.fd == g.fd)
                    .ok_or_else(|| format!("forward branch `{}` has no backward row", g.mnem))?;
                format!("Some(0x{:02X})", b.code)
            }
            _ => "None".into(),
        };
        writeln!(
            s,
            "    Op {{ fd: {}, code: 0x{:02X}, mnem: {:?}, ops: &[{}], dir: {}, back: {back}, undoc: {} }},",
            g.fd,
            g.code,
            g.mnem,
            g.shapes.join(", "),
            g.dir,
            g.undoc
        )
        .unwrap();
    }
    s.push_str("];\n\n");
    writeln!(s, "pub(crate) const REGISTERS: [&str; {}] = {LH5801_REGS:?};", LH5801_REGS.len()).unwrap();
    index.emit(&mut s);
    Ok(s)
}

/// Register and condition names of the Z80, the operand words that are not symbols.
const Z80_REGS: [&str; 28] = [
    "a", "b", "c", "d", "e", "h", "l", "i", "r", "af", "af'", "bc", "de", "hl", "sp", "ix", "iy", "ixh", "ixl", "iyh",
    "iyl", "nz", "z", "nc", "po", "pe", "p", "m",
];

/// One operand kind of `tables/z80.toml` → its `Shape` constructor.
fn z80_shape(k: &str) -> Result<String, String> {
    Ok(match k {
        "n" => "Shape::Imm8".into(),
        "nn" => "Shape::Imm16".into(),
        "(n)" => "Shape::Port".into(),
        "(nn)" => "Shape::Abs".into(),
        "rel" => "Shape::Rel".into(),
        "bit" => "Shape::Bit".into(),
        "rst" => "Shape::Rst".into(),
        "im" => "Shape::Im".into(),
        "0" => "Shape::Zero".into(),
        "(ix+d)" | "(iy+d)" => format!("Shape::Idx({:?})", &k[1..3]),
        "(bc)" | "(de)" | "(hl)" | "(sp)" | "(ix)" | "(iy)" | "(c)" => format!("Shape::Mem({:?})", &k[1..k.len() - 1]),
        r if Z80_REGS.contains(&r) => format!("Shape::Reg({r:?})"),
        _ => return Err(format!("unknown operand kind `{k}`")),
    })
}

/// The opcodes a Z80 row covers: a folded bit number or `rst` target gives 8, `im` 3.
fn z80_codes(code: i64, shapes: &[String]) -> Vec<i64> {
    if shapes.iter().any(|s| s == "Shape::Bit" || s == "Shape::Rst") {
        (0..8).map(|k| code + 8 * k).collect()
    } else if shapes.iter().any(|s| s == "Shape::Im") {
        vec![0x46, 0x56, 0x5E]
    } else {
        vec![code]
    }
}

fn z80(t: &Table) -> Result<String, String> {
    const PREFIXES: [i64; 7] = [0, 0xCB, 0xDD, 0xED, 0xFD, 0xDDCB, 0xFDCB];
    let page = |p: i64| PREFIXES.iter().position(|&x| x == p).expect("a checked prefix");
    let mut index = Index::new(PREFIXES.len());
    let mut nrows = 0u16;
    let mut s = String::from("// Generated by build.rs from tables/z80.toml. Do not edit.\n\n");
    s.push_str("pub(crate) static OPS: &[Op] = &[\n");
    // Opcode (prefix, code) → whether the instruction has a displacement byte, for the duplicates.
    let mut seen = BTreeMap::new();
    let mut forms = std::collections::BTreeSet::new();
    let mut dups = Vec::new();
    for r in &t.rows {
        let prefix = get_int(r, "prefix")?.ok_or_else(|| format!("missing `prefix` in {r:?}"))?;
        if !PREFIXES.contains(&prefix) {
            return Err(format!("bad prefix in {r:?}"));
        }
        let (code, _) = code_range(r)?;
        if let Some(of) = get_int(r, "of")? {
            check_keys(r, &["prefix", "code", "of"])?;
            dups.push((prefix, code, of));
            continue;
        }
        check_keys(r, &["prefix", "code", "mnem", "ops", "undoc"])?;
        let mnem = mnem(r, false)?;
        let (ops, shapes) = shapes(r, z80_shape)?;
        if !forms.insert((mnem.clone(), shapes.clone())) {
            return Err(format!("`{mnem} {ops}` listed twice"));
        }
        if prefix > 0xFF && !shapes.iter().any(|k| k.starts_with("Shape::Idx")) {
            return Err(format!("a DD CB / FD CB row needs an (ix+d) / (iy+d) operand: {r:?}"));
        }
        nrows += 1;
        for c in z80_codes(code, &shapes) {
            if seen.insert((prefix, c), ()).is_some() {
                return Err(format!("opcode {prefix:X} {c:02X} listed twice"));
            }
            index.set(page(prefix), c, nrows, &format!("{prefix:X}"))?;
        }
        let undoc = get_bool(r, "undoc")?;
        writeln!(
            s,
            "    Op {{ prefix: 0x{prefix:X}, code: 0x{code:02X}, mnem: {mnem:?}, ops: &[{}], undoc: {undoc} }},",
            shapes.join(", ")
        )
        .unwrap();
    }
    s.push_str("];\n\n");
    // A duplicate's `of` is prefix and opcode in one number: the prefix is the number above the low byte.
    s.push_str("pub(crate) static DUPS: &[Dup] = &[\n");
    for (i, (prefix, code, of)) in dups.into_iter().enumerate() {
        let (of_prefix, of_code) = (of >> 8, of & 0xFF);
        if !seen.contains_key(&(of_prefix, of_code)) {
            return Err(format!("duplicate {prefix:X} {code:02X}: `of = 0x{of:X}` is no row's opcode"));
        }
        // The operand bytes must be laid out alike: a DD CB opcode stands only for a DD CB opcode, and so on.
        if (prefix > 0xFF) != (of_prefix > 0xFF) {
            return Err(format!("duplicate {prefix:X} {code:02X} and its `of = 0x{of:X}` differ in layout"));
        }
        if seen.insert((prefix, code), ()).is_some() {
            return Err(format!("opcode {prefix:X} {code:02X} listed twice"));
        }
        index.set(page(prefix), code, 0x8000 | i as u16, &format!("{prefix:X}"))?;
        writeln!(s, "    Dup {{ prefix: 0x{prefix:X}, code: 0x{code:02X}, of_prefix: 0x{of_prefix:X}, of_code: 0x{of_code:02X} }},")
            .unwrap();
    }
    s.push_str("];\n\n");
    writeln!(s, "pub(crate) const REGISTERS: [&str; {}] = {Z80_REGS:?};", Z80_REGS.len()).unwrap();
    index.emit(&mut s);
    Ok(s)
}

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let tables = Path::new(&manifest).join("../../tables");
    let out = std::env::var("OUT_DIR").unwrap();
    type Gen = fn(&Table) -> Result<String, String>;
    for (name, generate) in [("sc61860", sc61860 as Gen), ("lh5801", lh5801 as Gen), ("z80", z80 as Gen)] {
        let src = tables.join(format!("{name}.toml"));
        println!("cargo:rerun-if-changed={}", src.display());
        let code = read_table(&src).and_then(|t| generate(&t)).unwrap_or_else(|e| panic!("tables/{name}.toml: {e}"));
        std::fs::write(Path::new(&out).join(format!("{name}_table.rs")), code).unwrap();
    }
}
