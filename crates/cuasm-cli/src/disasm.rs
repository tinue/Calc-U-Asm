//! `cuasm disasm`: a binary image → cuasm source (or JSON), a linear sweep with the library's decoder.
//!
//! The text reassembles to the image's bytes: a `.cpu`/`.org` header, the names it uses as constants, labels on
//! their own lines, and one `insn ; AAAA  bytes` line per instruction (the trailing-comment form of the ROM
//! sources, which Calc-U's `RomSource.cpp` reads). `--data` ranges, and the end of a range that cuts an
//! instruction, are `.db` lines of at most 8 bytes, broken where a name starts.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::process::ExitCode;

use cuasm::cpu::Cpu;
use cuasm::disasm::{self, Flow, Insn, Need};

/// Bytes per `.db` line.
const DB_LINE: usize = 8;

struct Args {
    cpu: &'static dyn Cpu,
    input: String,
    org: u32,
    from: Option<u32>,
    to: Option<u32>,
    names: Vec<String>,
    data: Vec<(u32, u32)>,
    json: bool,
    at: Vec<u32>,
    output: Option<String>,
    /// The command line as the header repeats it (without `-o`).
    echo: Vec<String>,
}

/// An address on the command line: what `-D` takes (`0x4000`, `16384`, `0x4000 + 2`), 0..=0xFFFF.
fn address(flag: &str, text: &str) -> Result<u32, String> {
    let v = cuasm::parse_value(text.trim()).map_err(|e| format!("{flag} {text}: {e}"))?;
    u16::try_from(v).map(u32::from).map_err(|_| format!("{flag} {text}: not an address (0..0xFFFF)"))
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let (mut cpu, mut input, mut org, mut from, mut to) = (None, None, 0, None, None);
    let (mut names, mut data, mut json, mut at, mut output) = (Vec::new(), Vec::new(), false, Vec::new(), None);
    let mut echo = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let arg = argv[i].as_str();
        // `--flag value` or `--flag=value`
        let (flag, attached) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (arg, None),
        };
        let mut value = || -> Result<String, String> {
            if let Some(v) = attached.clone() {
                return Ok(v);
            }
            i += 1;
            argv.get(i).cloned().ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag {
            "--cpu" => {
                let c = value()?;
                cpu =
                    Some(cuasm::cpu::by_name(&c).ok_or_else(|| {
                        format!("disasm: unknown cpu `{c}`; known: {}", cuasm::cpu::KNOWN.join(", "))
                    })?);
                echo.extend(["--cpu".to_string(), c]);
            }
            "--org" | "--from" | "--to" => {
                let v = value()?;
                let a = address(flag, &v)?;
                match flag {
                    "--org" => org = a,
                    "--from" => from = Some(a),
                    _ => to = Some(a),
                }
                echo.extend([flag.to_string(), v]);
            }
            "--names" => {
                let v = value()?;
                names.push(v.clone());
                echo.extend(["--names".to_string(), v]);
            }
            "--data" => {
                let v = value()?;
                let (a, b) = v.split_once('-').ok_or_else(|| format!("--data {v}: write a range as A-B"))?;
                let (a, b) = (address("--data", a)?, address("--data", b)?);
                if a > b {
                    return Err(format!("--data {v}: the range ends before it starts"));
                }
                data.push((a, b));
                echo.extend(["--data".to_string(), v]);
            }
            "--at" => {
                let v = value()?;
                for a in v.split(',') {
                    at.push(address("--at", a)?);
                }
                echo.extend(["--at".to_string(), v]);
            }
            "--json" => {
                json = true;
                echo.push(flag.to_string());
            }
            "-o" => output = Some(value()?),
            _ if arg.starts_with('-') && arg.len() > 1 => return Err(format!("unknown option {arg}")),
            _ if input.is_some() => return Err("disasm: one image only".into()),
            _ => {
                input = Some(arg.to_string());
                echo.push(arg.to_string());
            }
        }
        i += 1;
    }
    let cpu = cpu.ok_or_else(|| format!("disasm: --cpu NAME is needed ({})", cuasm::cpu::KNOWN.join(", ")))?;
    if !at.is_empty() && !json {
        return Err("disasm: --at needs --json".into());
    }
    let input = input.ok_or("no image given")?;
    Ok(Args { cpu, input, org, from, to, names, data, json, at, output, echo })
}

// ---------------------------------------------------------------- names

/// What a `--names` file says a name is: a `.dbg.json` and a cuasm source tell labels from constants, a `.sym`
/// does not.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Label,
    Const,
    Unknown,
}

/// Names by address, from `--names` files in order; the first name of an address is the one operands use. A label
/// goes before the constants of its address, so `call nz, P_SERU` (a port number that happens to be a code
/// address) becomes `call nz, THE_LABEL`; otherwise the first name read wins.
#[derive(Default)]
struct NameTable {
    by_addr: BTreeMap<u16, Vec<String>>,
    kinds: BTreeMap<u16, Vec<Kind>>,
    seen: HashSet<String>,
}

impl NameTable {
    /// Keeps a name that the output can define: an identifier without a dot (no local), not a register of the
    /// CPU, a 16-bit value, and the first definition of the name.
    fn add(&mut self, cpu: &dyn Cpu, name: &str, value: i64, kind: Kind) {
        let ident = name.bytes().next().is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
        let Ok(addr) = u16::try_from(value) else { return };
        if !ident || cpu.is_register(name) || !self.seen.insert(name.to_string()) {
            return;
        }
        let (names, kinds) = (self.by_addr.entry(addr).or_default(), self.kinds.entry(addr).or_default());
        let at = match kind {
            Kind::Label => kinds.iter().position(|&k| k == Kind::Const).unwrap_or(kinds.len()),
            _ => kinds.len(),
        };
        names.insert(at, name.to_string());
        kinds.insert(at, kind);
    }

    /// The next named address after `addr`.
    fn after(&self, addr: u32) -> Option<&u16> {
        let next = u16::try_from(addr + 1).ok()?;
        self.by_addr.range(next..).next().map(|(a, _)| a)
    }

    fn first(&self, addr: u16) -> Option<&String> {
        self.by_addr.get(&addr).and_then(|v| v.first())
    }
}

/// Reads one `--names` file: a `.sym` (`.SYMBOLS:` then `HHHH name` lines), a `.dbg.json` (its `symbols`), or else
/// a cuasm source such as an `.inc`, which is assembled (under the image's CPU unless it says `.cpu`) for its
/// labels and constants.
fn read_names(path: &str, cpu: &'static dyn Cpu, table: &mut NameTable) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{path} is not UTF-8 text"))?;
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".sym") || text.trim_start().starts_with(".SYMBOLS:") {
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line == ".SYMBOLS:" {
                continue;
            }
            let bad = || format!("{path}:{}: not a `HHHH name` line", n + 1);
            let (v, name) = line.split_once(char::is_whitespace).ok_or_else(bad)?;
            let v = i64::from_str_radix(v, 16).map_err(|_| bad())?;
            table.add(cpu, name.trim(), v, Kind::Unknown);
        }
    } else if lower.ends_with(".json") || text.trim_start().starts_with('{') {
        let doc = json::parse(&text).map_err(|e| format!("{path}: {e}"))?;
        let syms = doc.get("symbols").and_then(json::Value::array).ok_or(format!("{path}: no `symbols` array"))?;
        for s in syms {
            let kind = match s.get("kind").and_then(json::Value::str) {
                Some("local") => continue,
                Some("label") => Kind::Label,
                Some("const") => Kind::Const,
                _ => Kind::Unknown,
            };
            if let (Some(name), Some(v)) = (s.get("name").and_then(json::Value::str), s.get("value")) {
                if let Some(v) = v.num() {
                    table.add(cpu, name, v, kind);
                }
            }
        }
    } else {
        let dir = Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let mut resolver = crate::FsResolver { include_dirs: vec![dir] };
        let opts = cuasm::Options { cpu: Some(cpu.name().to_string()), ..Default::default() };
        let a = cuasm::assemble(path, &mut resolver, &opts);
        if !a.ok() {
            eprint!("{}", a.render_diagnostics());
            return Err(format!("--names {path}: the source does not assemble"));
        }
        for s in &a.symbols {
            let kind = match s.kind {
                cuasm::SymbolKind::Local => continue,
                cuasm::SymbolKind::Label => Kind::Label,
                cuasm::SymbolKind::Const => Kind::Const,
            };
            table.add(cpu, &s.name, s.value, kind);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the sweep

/// One line of the output: an instruction, or bytes written as `.db` (a `--data` range, a cut instruction).
struct Item {
    insn: Insn,
    /// `.db` of a range: no instruction behind it.
    raw: bool,
}

fn raw(addr: u32, bytes: &[u8]) -> Item {
    let insn = Insn {
        addr: addr as u16,
        len: bytes.len(),
        bytes: bytes.to_vec(),
        mnem: "",
        ops: Vec::new(),
        flow: Flow::None,
        target: None,
        undoc: false,
        data: true,
    };
    Item { insn, raw: true }
}

/// `image[a..b]` (addresses) as `.db` lines of at most [`DB_LINE`] bytes, a new line where a name starts.
fn raw_lines(image: &[u8], org: u32, a: u32, b: u32, names: &NameTable, out: &mut Vec<Item>) {
    let mut start = a;
    while start < b {
        let mut end = (start + DB_LINE as u32).min(b);
        if let Some(&n) = names.after(start)
            && u32::from(n) < end
        {
            end = u32::from(n);
        }
        out.push(raw(start, &image[(start - org) as usize..(end - org) as usize]));
        start = end;
    }
}

/// The linear sweep over `from..=to`.
fn sweep(a: &Args, image: &[u8], from: u32, to: u32, names: &NameTable) -> Vec<Item> {
    let (org, stop) = (a.org, to + 1);
    let mut items = Vec::new();
    let mut addr = from;
    while addr < stop {
        if let Some(&(_, end)) = a.data.iter().find(|&&(s, e)| s <= addr && addr <= e) {
            let end = (end + 1).min(stop);
            raw_lines(image, org, addr, end, names, &mut items);
            addr = end;
            continue;
        }
        // An instruction ends before the next data range and the end of the range.
        let limit = a.data.iter().map(|&(s, _)| s).filter(|&s| s > addr).fold(stop, u32::min);
        match disasm::decode(a.cpu, addr as u16, &image[(addr - org) as usize..(limit - org) as usize]) {
            Ok(insn) => {
                addr += insn.len as u32;
                items.push(Item { insn, raw: false });
            }
            Err(Need(_)) => {
                raw_lines(image, org, addr, limit, names, &mut items);
                addr = limit;
            }
        }
    }
    items
}

// ---------------------------------------------------------------- output

fn hex_bytes(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn db(b: &[u8]) -> String {
    let items: Vec<String> = b.iter().map(|x| format!("0x{x:02X}")).collect();
    format!(".db {}", items.join(", "))
}

/// The text and comment of an item: an instruction as the library renders it, a range as `.db`.
fn text_of(cpu: &dyn Cpu, item: &Item, names: &dyn disasm::Names) -> (String, Option<String>) {
    if item.raw { (db(&item.insn.bytes), None) } else { disasm::render_parts(cpu, &item.insn, names) }
}

fn flow_name(f: Flow) -> &'static str {
    match f {
        Flow::None => "none",
        Flow::Jump => "jump",
        Flow::CondJump => "cond_jump",
        Flow::Call => "call",
        Flow::CondCall => "cond_call",
        Flow::Vector => "vector",
        Flow::Return => "return",
        Flow::CondReturn => "cond_return",
        Flow::Halt => "halt",
        Flow::Indirect => "indirect",
    }
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// One JSON object per item, one per line, in an array.
fn json_out(cpu: &dyn Cpu, items: &[Item], names: &dyn disasm::Names) -> String {
    let objs: Vec<String> = items
        .iter()
        .map(|it| {
            let i = &it.insn;
            let (text, comment) = text_of(cpu, it, names);
            let text = match comment {
                Some(c) => format!("{text} ; {c}"),
                None => text,
            };
            let bytes: Vec<String> = i.bytes.iter().map(u8::to_string).collect();
            let ops: Vec<String> = i.ops.iter().map(|o| json_str(&disasm::render_operand(*o, names))).collect();
            format!(
                "{{\"addr\": {}, \"len\": {}, \"bytes\": [{}], \"text\": {}, \"mnem\": {}, \"ops\": [{}], \"flow\": \"{}\", \"target\": {}, \"undoc\": {}, \"data\": {}}}",
                i.addr,
                i.len,
                bytes.join(", "),
                json_str(&text),
                json_str(i.mnem),
                ops.join(", "),
                flow_name(i.flow),
                i.target.map_or("null".to_string(), |t| t.to_string()),
                i.undoc,
                i.data
            )
        })
        .collect();
    if objs.is_empty() { "[]\n".to_string() } else { format!("[\n{}\n]\n", objs.join(",\n")) }
}

/// The source text: header, constants, `.org`, labels and instruction lines.
fn text_out(a: &Args, image: &[u8], from: u32, to: u32, items: &[Item], names: &NameTable) -> String {
    let used = RefCell::new(BTreeSet::new());
    let lookup = |addr: u16| {
        let n = names.first(addr)?;
        used.borrow_mut().insert(addr);
        Some(n.clone())
    };
    let mut body = String::new();
    // Names inside an instruction: constants, with the instruction they point into.
    let mut inside: BTreeMap<u16, u16> = BTreeMap::new();
    for it in items {
        let i = &it.insn;
        let start = u32::from(i.addr);
        for name in names.by_addr.get(&i.addr).into_iter().flatten() {
            body.push_str(&format!("{name}:\n"));
        }
        let end = start + i.len as u32;
        let mut n = start;
        while let Some(&next) = names.after(n)
            && u32::from(next) < end
        {
            inside.insert(next, i.addr);
            n = u32::from(next);
        }
        let (text, comment) = text_of(a.cpu, it, &lookup);
        // The comment column and the bytes' width as the ROM sources have them.
        let line =
            format!("\t{text:<31} ; {:04X}  {:<12} {}", i.addr, hex_bytes(&i.bytes), comment.unwrap_or_default());
        body.push_str(line.trim_end());
        body.push('\n');
    }
    let mut out = format!("; cuasm disasm {}\n", a.echo.join(" "));
    let file = Path::new(&a.input).file_name().map_or(a.input.clone(), |f| f.to_string_lossy().into_owned());
    out.push_str(&format!(
        "; Image: {file}  ({} bytes at {:04X}), MD5 {}\n",
        image.len(),
        a.org,
        cuasm::md5_hex(image)
    ));
    out.push_str(&format!("\t.cpu {}\n", a.cpu.name()));
    // Constants: the names the text uses outside the range, and every name inside an instruction.
    let mut consts: BTreeMap<u16, Option<u16>> = BTreeMap::new();
    for &addr in used.borrow().iter() {
        if u32::from(addr) < from || u32::from(addr) > to {
            consts.insert(addr, None);
        }
    }
    for (&n, &at) in &inside {
        consts.insert(n, Some(at));
    }
    for (addr, at) in consts {
        let all = &names.by_addr[&addr];
        // Outside the range only the name the text prints; inside an instruction all of them.
        let list = if at.is_some() { &all[..] } else { &all[..1] };
        for name in list {
            let mut line = format!("{name:<16} = 0x{addr:04X}");
            if let Some(at) = at {
                line = format!("{line:<28}; inside the instruction at {at:04X}");
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
    out.push_str(&format!("\t.org 0x{from:04X}\n"));
    out.push_str(&body);
    out
}

/// `cuasm disasm --cpu C IN.bin …`
pub fn run(argv: &[String]) -> Result<ExitCode, String> {
    let a = parse(argv)?;
    let image = std::fs::read(&a.input).map_err(|e| format!("cannot read {}: {e}", a.input))?;
    if image.is_empty() {
        return Err(format!("disasm: {} is empty", a.input));
    }
    let last = a.org + image.len() as u32 - 1;
    if last > 0xFFFF {
        return Err(format!("disasm: {} bytes at --org 0x{:04X} run past 0xFFFF", image.len(), a.org));
    }
    let inside = |flag: &str, v: u32| {
        if v < a.org || v > last {
            Err(format!("disasm: {flag} 0x{v:04X} is outside the image (0x{:04X}-0x{last:04X})", a.org))
        } else {
            Ok(v)
        }
    };
    let from = inside("--from", a.from.unwrap_or(a.org))?;
    let to = inside("--to", a.to.unwrap_or(last))?;
    if from > to {
        return Err("disasm: --to is before --from".into());
    }
    let mut names = NameTable::default();
    for f in &a.names {
        read_names(f, a.cpu, &mut names)?;
    }
    let lookup = |addr: u16| names.first(addr).cloned();
    let text = if !a.at.is_empty() {
        let mut items = Vec::new();
        for &at in &a.at {
            let at = inside("--at", at)?;
            let bytes = &image[(at - a.org) as usize..];
            items.push(match disasm::decode(a.cpu, at as u16, bytes) {
                Ok(insn) => Item { insn, raw: false },
                Err(Need(_)) => raw(at, bytes),
            });
        }
        json_out(a.cpu, &items, &lookup)
    } else {
        let items = sweep(&a, &image, from, to, &names);
        if a.json { json_out(a.cpu, &items, &lookup) } else { text_out(&a, &image, from, to, &items, &names) }
    };
    match &a.output {
        Some(o) => crate::write(Path::new(o), text.as_bytes())?,
        None => print!("{text}"),
    }
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------- a small JSON reader, for `.dbg.json`

mod json {
    pub enum Value {
        Null,
        Bool,
        Num(f64),
        Str(String),
        Arr(Vec<Value>),
        Obj(Vec<(String, Value)>),
    }

    impl Value {
        pub fn get(&self, key: &str) -> Option<&Value> {
            match self {
                Value::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }
        pub fn array(&self) -> Option<&[Value]> {
            match self {
                Value::Arr(a) => Some(a),
                _ => None,
            }
        }
        pub fn str(&self) -> Option<&str> {
            match self {
                Value::Str(s) => Some(s),
                _ => None,
            }
        }
        pub fn num(&self) -> Option<i64> {
            match self {
                Value::Num(n) if n.fract() == 0.0 => Some(*n as i64),
                _ => None,
            }
        }
    }

    pub fn parse(text: &str) -> Result<Value, String> {
        let mut p = Parser { s: text.as_bytes(), i: 0 };
        let v = p.value()?;
        p.ws();
        if p.i != p.s.len() {
            return Err(p.err("text after the JSON value"));
        }
        Ok(v)
    }

    struct Parser<'a> {
        s: &'a [u8],
        i: usize,
    }

    impl Parser<'_> {
        fn err(&self, what: &str) -> String {
            format!("invalid JSON at byte {}: {what}", self.i)
        }
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
        }
        fn eat(&mut self, c: u8) -> bool {
            self.ws();
            let ok = self.s.get(self.i) == Some(&c);
            if ok {
                self.i += 1;
            }
            ok
        }
        fn word(&mut self, w: &str, v: Value) -> Result<Value, String> {
            if self.s[self.i..].starts_with(w.as_bytes()) {
                self.i += w.len();
                Ok(v)
            } else {
                Err(self.err("unknown word"))
            }
        }
        fn value(&mut self) -> Result<Value, String> {
            self.ws();
            match self.s.get(self.i) {
                Some(b'{') => {
                    self.i += 1;
                    let mut m = Vec::new();
                    if self.eat(b'}') {
                        return Ok(Value::Obj(m));
                    }
                    loop {
                        self.ws();
                        let k = self.string()?;
                        if !self.eat(b':') {
                            return Err(self.err("`:` expected"));
                        }
                        m.push((k, self.value()?));
                        if self.eat(b'}') {
                            return Ok(Value::Obj(m));
                        }
                        if !self.eat(b',') {
                            return Err(self.err("`,` or `}` expected"));
                        }
                    }
                }
                Some(b'[') => {
                    self.i += 1;
                    let mut a = Vec::new();
                    if self.eat(b']') {
                        return Ok(Value::Arr(a));
                    }
                    loop {
                        a.push(self.value()?);
                        if self.eat(b']') {
                            return Ok(Value::Arr(a));
                        }
                        if !self.eat(b',') {
                            return Err(self.err("`,` or `]` expected"));
                        }
                    }
                }
                Some(b'"') => Ok(Value::Str(self.string()?)),
                Some(b't') => self.word("true", Value::Bool),
                Some(b'f') => self.word("false", Value::Bool),
                Some(b'n') => self.word("null", Value::Null),
                Some(c) if *c == b'-' || c.is_ascii_digit() => {
                    let start = self.i;
                    while self.i < self.s.len()
                        && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                    {
                        self.i += 1;
                    }
                    let t = std::str::from_utf8(&self.s[start..self.i]).unwrap_or_default();
                    t.parse().map(Value::Num).map_err(|_| self.err("bad number"))
                }
                _ => Err(self.err("a value expected")),
            }
        }
        fn string(&mut self) -> Result<String, String> {
            if self.s.get(self.i) != Some(&b'"') {
                return Err(self.err("a string expected"));
            }
            self.i += 1;
            let mut out = Vec::new();
            while let Some(&c) = self.s.get(self.i) {
                self.i += 1;
                match c {
                    b'"' => return String::from_utf8(out).map_err(|_| self.err("not UTF-8")),
                    b'\\' => {
                        let e = *self.s.get(self.i).ok_or_else(|| self.err("unfinished escape"))?;
                        self.i += 1;
                        match e {
                            b'n' => out.push(b'\n'),
                            b't' => out.push(b'\t'),
                            b'r' => out.push(b'\r'),
                            b'b' => out.push(8),
                            b'f' => out.push(12),
                            b'u' => {
                                let h = self.s.get(self.i..self.i + 4).ok_or_else(|| self.err("short \\u"))?;
                                let h = std::str::from_utf8(h).unwrap_or_default();
                                let c = u32::from_str_radix(h, 16).map_err(|_| self.err("bad \\u"))?;
                                self.i += 4;
                                let ch = char::from_u32(c).unwrap_or('\u{FFFD}');
                                out.extend_from_slice(ch.to_string().as_bytes());
                            }
                            other => out.push(other),
                        }
                    }
                    _ => out.push(c),
                }
            }
            Err(self.err("unfinished string"))
        }
    }
}
