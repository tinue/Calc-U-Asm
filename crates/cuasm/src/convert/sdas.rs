//! sdas (sdaslh5801) → cuasm.
//!
//! The subset converted is what the LH5801 corpus (the PC-1500, CE-150, CE-158 and PC-1600 LH5803 sources), the
//! SDK's templates and plain user programs use, read the way sdas (`asxxsrc`) reads it:
//!
//! - `.area NAME (ABS)` becomes `.cpu lh5801` (`lh5803` is the same CPU for cuasm); the same area again is dropped;
//!   a relocatable or a second area is refused. A file without `.area` is an include, whose program gives the CPU.
//! - `.org`, `.db`/`.byte`/`.fcb`, `.dw`/`.word`/`.fdb`, `.include` stay; `.ascii`/`.str`/`.fcc` (any delimiter,
//!   sdas's escapes), `.asciz`/`.strz` and `.ascis`/`.strs` become `.db`; `.ds`/`.blkb`/`.rmb`/`.rs` and `.blkw`
//!   become `.org $ + n` (sdas leaves a gap, cuasm's `.ds` would write); `. = e` becomes `.org e`.
//! - `NAME = e`, `==`, `=:`, `NAME .equ e`, `.equ NAME, e` (and `.gblequ`, `.lclequ`) become `NAME = e`.
//! - `.module`, `.title`, `.sbttl`, `.page`, `.list`, `.nlist`, `.globl`, `.local`, `.optsdcc` are dropped.
//! - `.if`, `.else`, `.endif`, `.ifdef`, `.ifndef` stay; `.ifeq e` … `.ifle e` become `.if (e) == 0` …
//! - `.macro N, a, ?b` becomes `.macro N a`, and `b` in the body the expansion's local `.b`; `.endm` stays.
//!   A call is kept, also of a macro that an included file defines (read through `convert_with`'s reader).
//! - In expressions: `.` becomes `$` (in a data list, `($+k)`: sdas's `.` moves on with every byte written),
//!   `<x` / `>x` become `lo(x)` / `hi(x)`, `n$` becomes `.Ln`, `0h`/`0o`/`0q`/`0d`/`$$`/`$%`/`$&`/`$#` numbers
//!   cuasm's, `'c` and `"ab` constants a character or a number. sdas ranks `^` above `&` (C the other way round),
//!   so the two unparenthesised together are refused.
//!
//! Everything else (`.rept`, `.irp`, `.mexit`, `.narg`, `.iif`, `.define`, `.incbin`, `.even`, `.radix`, …) is
//! refused with its place.

use std::collections::HashSet;

use super::{Conversion, Line, MAX_DEPTH, dot_macro, finish, is_ident, is_name, layout, unread_hint};
use crate::cpu::{Cpu, lh5801::LH5801};

/// A refusal: the column (0-based, in characters) and the message.
type Res<T> = Result<T, (usize, String)>;

fn is_sdas_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$')
}

/// sdas's `getmap`: one character of a string or character constant, with its escapes (`\b \f \n \r \t`, up to
/// three octal digits; a backslash before anything else is itself). `None` at the closing delimiter `d`.
fn getmap(b: &[char], i: &mut usize, d: Option<char>) -> Res<Option<u32>> {
    let Some(&c) = b.get(*i) else {
        return Err((*i, "the string or character constant is not closed".into()));
    };
    *i += 1;
    if Some(c) == d {
        return Ok(None);
    }
    if !c.is_ascii() {
        return Err((*i - 1, format!("`{c}` is not ASCII: sdas's bytes for it are not known")));
    }
    if c != '\\' {
        return Ok(Some(c as u32));
    }
    let v = match b.get(*i) {
        Some('b') => 8,
        Some('f') => 12,
        Some('n') => 10,
        Some('r') => 13,
        Some('t') => 9,
        Some('0'..='7') => {
            let mut v = 0;
            let mut n = 0;
            while n < 3 && matches!(b.get(*i), Some('0'..='7')) {
                v = (v << 3) + b[*i].to_digit(8).unwrap();
                *i += 1;
                n += 1;
            }
            return Ok(Some(v & 0xFF));
        }
        _ => return Ok(Some('\\' as u32)),
    };
    *i += 1;
    Ok(Some(v))
}

/// A byte as a cuasm character literal where it reads well, else in hex.
fn char_lit(v: u32) -> String {
    match char::from_u32(v) {
        Some(c @ ' '..='~') if c != '\'' && c != '\\' => format!("'{c}'"),
        _ => format!("0x{v:02X}"),
    }
}

/// Bytes as one cuasm string.
fn string_lit(bytes: &[u32]) -> String {
    let mut s = String::from("\"");
    for &v in bytes {
        match char::from_u32(v) {
            Some('"') => s.push_str("\\\""),
            Some('\\') => s.push_str("\\\\"),
            Some(c @ ' '..='~') => s.push(c),
            _ => s.push_str(&format!("\\x{v:02X}")),
        }
    }
    s.push('"');
    s
}

/// The converter of one sdas expression, text in, text out, whitespace kept.
struct Ex<'a> {
    b: &'a [char],
    i: usize,
    /// The column of `b[0]`.
    at: usize,
    /// Bytes from the statement's start to this item: `.` is that far on.
    dot: u32,
    /// A macro body's `?x` names, which become `.x`.
    locals: &'a [String],
    out: String,
}

impl<'a> Ex<'a> {
    fn new(b: &'a [char], at: usize, dot: u32, locals: &'a [String]) -> Ex<'a> {
        Ex { b, i: 0, at, dot, locals, out: String::new() }
    }

    fn err<T>(&self, i: usize, msg: impl Into<String>) -> Res<T> {
        Err((self.at + i, msg.into()))
    }

    fn peek(&self) -> Option<char> {
        self.b.get(self.i).copied()
    }

    /// One character of a constant ([`getmap`]), the error placed in the line.
    fn char(&mut self) -> Res<u32> {
        let v = getmap(self.b, &mut self.i, None).map_err(|(i, m)| (self.at + i, m))?;
        Ok(v.expect("no delimiter, so a character"))
    }

    fn ws(&mut self) {
        while let Some(c @ (' ' | '\t')) = self.peek() {
            self.out.push(c);
            self.i += 1;
        }
    }

    /// The whole slice as one expression.
    fn all(mut self) -> Res<String> {
        self.expr()?;
        self.ws();
        if let Some(c) = self.peek() {
            return self.err(self.i, format!("`{c}` is not converted from sdas here"));
        }
        Ok(self.out.trim().to_string())
    }

    fn expr(&mut self) -> Res<()> {
        let (mut amp, mut caret) = (None, None);
        self.term()?;
        loop {
            self.ws();
            let at = self.i;
            let op = match (self.peek(), self.b.get(self.i + 1).copied()) {
                (Some('<'), Some('<')) => "<<",
                (Some('>'), Some('>')) => ">>",
                (Some('+'), _) => "+",
                (Some('-'), _) => "-",
                (Some('*'), _) => "*",
                (Some('/'), _) => "/",
                (Some('%'), _) => "%",
                (Some('|'), _) => "|",
                (Some('&'), _) => {
                    amp = Some(at);
                    "&"
                }
                (Some('^'), _) => {
                    caret = Some(at);
                    "^"
                }
                _ => break,
            };
            if let (Some(_), Some(c)) = (amp, caret) {
                return self.err(
                    c.max(amp.unwrap()),
                    "sdas ranks `^` above `&`, cuasm (as C) the other way: add parentheses in the sdas source first",
                );
            }
            self.out.push_str(op);
            self.i += op.len();
            self.term()?;
        }
        Ok(())
    }

    /// One term, unary operators included. Returns whether it was a parenthesised group.
    fn term(&mut self) -> Res<bool> {
        self.ws();
        let Some(c) = self.peek() else {
            return self.err(self.i, "an operand is missing");
        };
        let start = self.i;
        match c {
            '(' => {
                self.out.push('(');
                self.i += 1;
                self.expr()?;
                self.ws();
                if self.peek() != Some(')') {
                    return self.err(self.i, "`)` is missing");
                }
                self.out.push(')');
                self.i += 1;
                return Ok(true);
            }
            '-' | '~' | '+' => {
                self.out.push(c);
                self.i += 1;
                self.term()?;
            }
            '<' | '>' => {
                self.i += 1;
                let mut sub = Ex::new(self.b, self.at, self.dot, self.locals);
                sub.i = self.i;
                let paren = sub.term()?;
                self.i = sub.i;
                let t = sub.out.trim();
                let inner = if paren { &t[1..t.len() - 1] } else { t };
                self.out.push_str(&format!("{}({inner})", if c == '<' { "lo" } else { "hi" }));
            }
            '\'' => {
                self.i += 1;
                let v = self.char()?;
                if self.peek() == Some('\'') {
                    self.i += 1;
                }
                self.out.push_str(&char_lit(v));
            }
            '"' => {
                self.i += 1;
                let hi = self.char()?;
                let lo = self.char()?;
                if self.peek() == Some('"') {
                    self.i += 1;
                }
                // sdaslh5801 is big-endian: the first character is the high byte.
                self.out.push_str(&format!("0x{:04X}", hi << 8 | lo));
            }
            '0'..='9' => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.i += 1;
                }
                if self.peek() == Some('$') {
                    let n: u64 = self.b[start..self.i].iter().collect::<String>().parse().unwrap_or(u64::MAX);
                    self.i += 1;
                    self.out.push_str(&format!(".L{n}"));
                } else {
                    self.i = start;
                    let mut radix = 10;
                    if c == '0' {
                        radix = match self.b.get(start + 1) {
                            Some('b' | 'B') => 2,
                            Some('o' | 'O' | 'q' | 'Q') => 8,
                            Some('d' | 'D') => 10,
                            Some('h' | 'H' | 'x' | 'X') => 16,
                            _ => 0,
                        };
                        if radix == 0 {
                            radix = 10;
                        } else {
                            self.i += 2;
                        }
                    }
                    self.number(start, radix)?;
                }
            }
            '$' => {
                let radix = match self.b.get(self.i + 1) {
                    Some('%') => 2,
                    Some('&') => 8,
                    Some('#') => 10,
                    Some('$') => 16,
                    _ => return self.err(start, "a name with `$` is not converted (cuasm names hold no `$`)"),
                };
                self.i += 2;
                self.number(start, radix)?;
            }
            _ if c.is_ascii_alphabetic() || c == '_' || c == '.' => {
                while self.peek().is_some_and(is_sdas_ident) {
                    self.i += 1;
                }
                let name: String = self.b[start..self.i].iter().collect();
                if name == "." {
                    if self.dot == 0 {
                        self.out.push('$');
                    } else {
                        self.out.push_str(&format!("($+{})", self.dot));
                    }
                } else if name.contains(['.', '$']) {
                    return self.err(start, format!("`{name}` is not converted: cuasm names hold no `.` or `$`"));
                } else if self.locals.contains(&name) {
                    self.out.push('.');
                    self.out.push_str(&name);
                } else {
                    self.out.push_str(&name);
                }
            }
            _ => return self.err(start, format!("`{c}` is not converted from sdas")),
        }
        Ok(false)
    }

    /// The digits of a number in `radix` from `self.i` (its prefix, from `start`, already passed).
    fn number(&mut self, start: usize, radix: u32) -> Res<()> {
        let ds = self.i;
        while self.peek().is_some_and(|c| c.is_digit(radix)) {
            self.i += 1;
        }
        let digits: String = self.b[ds..self.i].iter().collect();
        if digits.is_empty() || self.peek().is_some_and(is_sdas_ident) {
            while self.peek().is_some_and(is_sdas_ident) {
                self.i += 1;
            }
            let text: String = self.b[start..self.i].iter().collect();
            return self.err(start, format!("`{text}` is not an sdas number"));
        }
        let text = match radix {
            16 => format!("0x{digits}"),
            2 => format!("0b{digits}"),
            8 => match u64::from_str_radix(&digits, 8) {
                Ok(v) => format!("0x{v:X}"),
                Err(_) => return self.err(start, "the number is too large"),
            },
            _ => {
                let t = digits.trim_start_matches('0');
                if t.is_empty() { "0".to_string() } else { t.to_string() }
            }
        };
        self.out.push_str(&text);
        Ok(())
    }
}

/// The operand field from `from`: the items at the top-level commas, and where the comment starts (or the line's
/// end). Character constants and parentheses are skipped as sdas reads them.
fn scan(b: &[char], from: usize) -> Res<(Vec<(usize, usize)>, usize)> {
    let mut items = Vec::new();
    let mut start = from;
    let mut depth = 0i32;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            ';' if depth == 0 => break,
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                items.push((start, i));
                start = i + 1;
            }
            '\'' => {
                i += 1;
                getmap(b, &mut i, None)?;
                if b.get(i) == Some(&'\'') {
                    i += 1;
                }
                continue;
            }
            '"' => {
                i += 1;
                getmap(b, &mut i, None)?;
                getmap(b, &mut i, None)?;
                if b.get(i) == Some(&'"') {
                    i += 1;
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    let mut end = i;
    while end > start && matches!(b[end - 1], ' ' | '\t') {
        end -= 1;
    }
    if end > start || !items.is_empty() {
        items.push((start, end));
    }
    Ok((items, i))
}

/// A delimited `.ascii` string from `from`: its bytes, and where its line goes on.
fn ascii(b: &[char], from: usize) -> Res<(Vec<u32>, usize)> {
    let Some(&d) = b.get(from) else {
        return Err((from, "the string is missing".into()));
    };
    let mut i = from + 1;
    let mut bytes = Vec::new();
    while let Some(v) = getmap(b, &mut i, Some(d))? {
        bytes.push(v);
    }
    Ok((bytes, i))
}

/// What a statement becomes.
enum Out {
    /// `op operands` (operands may be empty).
    Stmt(String, String),
    /// Nothing; the label and comment stay.
    Drop,
}

struct State {
    /// The ABS area seen (it gave `.cpu`).
    area: Option<String>,
    /// Inside a `.macro`: its `?x` names.
    locals: Option<Vec<String>>,
    /// Macro names, here or in an include.
    macros: HashSet<String>,
    /// Included files the converter could not read (their macros are unknown).
    unread: Vec<String>,
}

const DROPPED: [&str; 9] = [".module", ".title", ".sbttl", ".page", ".list", ".nlist", ".globl", ".local", ".optsdcc"];
const DATA_BYTE: [&str; 3] = [".db", ".byte", ".fcb"];
const DATA_WORD: [&str; 3] = [".dw", ".word", ".fdb"];
const STRINGS: [&str; 7] = [".ascii", ".str", ".fcc", ".asciz", ".strz", ".ascis", ".strs"];
const EQU: [&str; 3] = [".equ", ".gblequ", ".lclequ"];
const IFS: [(&str, &str); 6] =
    [(".ifeq", "=="), (".ifne", "!="), (".ifgt", ">"), (".iflt", "<"), (".ifge", ">="), (".ifle", "<=")];

/// `e` in parentheses, unless it is one name or number.
fn grouped(e: String) -> String {
    if e.chars().all(|c| is_ident(c) || c == '.') { e } else { format!("({e})") }
}

/// A label's cuasm name.
fn label_name(name: &str, locals: &[String]) -> Option<String> {
    if let Some(n) = name.strip_suffix('$') {
        if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) {
            return Some(format!(".L{}", n.parse::<u64>().ok()?));
        }
        return None;
    }
    if !is_name(name) {
        return None;
    }
    Some(if locals.iter().any(|l| l == name) { format!(".{name}") } else { name.to_string() })
}

impl State {
    fn locals(&self) -> &[String] {
        self.locals.as_deref().unwrap_or(&[])
    }

    /// One expression in `b[s..e]`.
    fn expr(&self, b: &[char], (s, e): (usize, usize), dot: u32) -> Res<String> {
        Ex::new(&b[s..e], s, dot, self.locals()).all()
    }

    /// Exactly one expression in the operand field.
    fn one(&self, b: &[char], items: &[(usize, usize)], at: usize, what: &str) -> Res<String> {
        match items {
            [item] => self.expr(b, *item, 0),
            [] => Err((at, format!("`{what}` needs a value"))),
            [_, (s, _), ..] => Err((*s - 1, format!("`{what}` takes one value"))),
        }
    }

    /// An instruction's or a macro call's operands, each converted.
    fn operands(&self, b: &[char], items: &[(usize, usize)]) -> Res<String> {
        let mut out = Vec::new();
        for &(s, e) in items {
            let lead = b[s..e].iter().take_while(|c| matches!(c, ' ' | '\t')).count();
            let mut text: String = b[s..s + lead].iter().collect();
            let mut s2 = s + lead;
            // `#(…)`: the LH5801's ME1 operand.
            if b.get(s2) == Some(&'#') {
                if b[s2 + 1..e].iter().find(|c| !matches!(c, ' ' | '\t')) != Some(&'(') {
                    return Err((s2, "`#` is converted only before `(` (ME1 memory)".into()));
                }
                text.push('#');
                s2 += 1;
            }
            if s2 == e {
                return Err((s2, "an operand is missing".into()));
            }
            text.push_str(&self.expr(b, (s2, e), 0)?);
            out.push(text);
        }
        Ok(out.join(","))
    }

    /// The statement `op` with operands from `ops`, `label` is whether a label stands before it.
    fn statement(&mut self, b: &[char], op: &str, ops: usize, label: bool, ln: &mut Line) -> Res<(Out, usize)> {
        let lower = op.to_ascii_lowercase();
        let l = lower.as_str();
        let no_label = |what: &str| -> Res<()> {
            if label {
                Err((0, format!("a label on `{what}` is not converted: put it on a line of its own")))
            } else {
                Ok(())
            }
        };
        if STRINGS.contains(&l) {
            let (mut bytes, after) = ascii(b, ops)?;
            let (rest, comment) = scan(b, after)?;
            if let Some(&(s, _)) = rest.first() {
                return Err((s, "only one string is converted".into()));
            }
            let zero = matches!(l, ".asciz" | ".strz");
            let last = if matches!(l, ".ascis" | ".strs") { bytes.pop().map(|v| v | 0x80) } else { None };
            let mut items = Vec::new();
            if !bytes.is_empty() {
                items.push(string_lit(&bytes));
            }
            if let Some(v) = last {
                items.push(format!("0x{v:02X}"));
            }
            if zero {
                items.push("0".into());
            }
            if items.is_empty() {
                return Err((ops, "an empty string writes nothing: drop the line".into()));
            }
            return Ok((Out::Stmt(".db".into(), items.join(", ")), comment));
        }
        if l == ".include" {
            no_label(op)?;
            let close = b.get(ops).filter(|&&c| c == '"').and_then(|_| b[ops + 1..].iter().position(|&c| c == '"'));
            let Some(len) = close.filter(|&n| n > 0) else {
                return Err((ops, "`.include` needs a file name in quotes".into()));
            };
            let f: String = b[ops + 1..ops + 1 + len].iter().collect();
            let (rest, comment) = scan(b, ops + len + 2)?;
            if let Some(&(s, _)) = rest.first() {
                return Err((s, "`.include` takes one file name".into()));
            }
            let text = format!("\"{f}\"");
            ln.warn(ops, format!("{f} is included: convert it as well"));
            return Ok((Out::Stmt(".include".into(), text), comment));
        }
        let (items, comment) = scan(b, ops)?;
        let out = if DATA_BYTE.contains(&l) || DATA_WORD.contains(&l) {
            let word = DATA_WORD.contains(&l);
            if items.is_empty() {
                return Err((ops, format!("`{op}` needs a value")));
            }
            let mut out = Vec::new();
            for (k, &item) in items.iter().enumerate() {
                let dot = if word { 2 * k } else { k } as u32;
                let lead: String = b[item.0..item.1].iter().take_while(|c| matches!(c, ' ' | '\t')).collect();
                out.push(format!("{lead}{}", self.expr(b, item, dot)?));
            }
            Out::Stmt(if word { ".dw" } else { ".db" }.into(), out.join(","))
        } else if matches!(l, ".ds" | ".blkb" | ".rmb" | ".rs" | ".blkw") {
            let n = self.one(b, &items, ops, op)?;
            let n = grouped(n);
            Out::Stmt(".org".into(), if l == ".blkw" { format!("$ + 2 * {n}") } else { format!("$ + {n}") })
        } else if l == ".org" {
            no_label(op)?;
            Out::Stmt(".org".into(), self.one(b, &items, ops, op)?)
        } else if l == ".area" {
            no_label(op)?;
            let text: String = b[ops..comment].iter().collect();
            let name: String = text.trim().chars().take_while(|c| is_sdas_ident(*c)).collect();
            let opts = text.trim()[name.len()..].trim();
            let abs = opts.starts_with('(')
                && opts.ends_with(')')
                && opts[1..opts.len() - 1].split(',').any(|o| o.trim().eq_ignore_ascii_case("abs"));
            if name.is_empty() {
                return Err((ops, "`.area` needs a name".into()));
            }
            match &self.area {
                _ if !abs => {
                    return Err((ops, "a relocatable `.area` is not converted: only `.area NAME (ABS)`".into()));
                }
                None => {
                    self.area = Some(name);
                    Out::Stmt(".cpu".into(), "lh5801".into())
                }
                Some(a) if *a == name => Out::Drop,
                Some(a) => return Err((ops, format!("a second area is not converted (the first is `{a}`)"))),
            }
        } else if DROPPED.contains(&l) {
            no_label(op)?;
            Out::Drop
        } else if l == ".if" {
            no_label(op)?;
            Out::Stmt(".if".into(), self.one(b, &items, ops, op)?)
        } else if let Some((_, rel)) = IFS.iter().find(|(d, _)| *d == l) {
            no_label(op)?;
            let e = self.one(b, &items, ops, op)?;
            Out::Stmt(".if".into(), format!("{} {rel} 0", grouped(e)))
        } else if matches!(l, ".ifdef" | ".ifndef") {
            no_label(op)?;
            let name = self.one(b, &items, ops, op)?;
            if label_name(&name, &[]).is_none() {
                return Err((ops, format!("`{op}` needs a name")));
            }
            Out::Stmt(l.into(), name)
        } else if matches!(l, ".else" | ".endif") {
            no_label(op)?;
            if let Some(&(s, _)) = items.first() {
                return Err((s, format!("`{op}` takes no operand")));
            }
            Out::Stmt(l.into(), String::new())
        } else if l == ".macro" {
            no_label(op)?;
            if self.locals.is_some() {
                return Err((0, "a `.macro` inside a `.macro` is not converted".into()));
            }
            // `.macro NAME, a, b` or `.macro NAME a, b`.
            let text: String = b[ops..comment].iter().collect();
            let name: String = text.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if name.is_empty() {
                return Err((ops, "`.macro` needs a name".into()));
            }
            let rest = text[name.len()..].trim_start();
            let rest = rest.strip_prefix(',').unwrap_or(rest);
            let (mut params, mut locals) = (Vec::new(), Vec::new());
            for p in rest.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                let (local, p) = match p.strip_prefix('?') {
                    Some(p) => (true, p),
                    None => (false, p),
                };
                if label_name(p, &[]).is_none_or(|n| n != p) {
                    return Err((ops, format!("`{p}` is not converted as a macro parameter")));
                }
                if local { &mut locals } else { &mut params }.push(p.to_string());
            }
            self.locals = Some(locals);
            self.macros.insert(name.clone());
            let head = if params.is_empty() { name } else { format!("{name} {}", params.join(", ")) };
            Out::Stmt(".macro".into(), head)
        } else if l == ".endm" {
            no_label(op)?;
            if self.locals.take().is_none() {
                return Err((0, "`.endm` without `.macro`".into()));
            }
            Out::Stmt(".endm".into(), String::new())
        } else if l.starts_with('.') {
            return Err((ops.saturating_sub(op.len() + 1), format!("sdas `{op}` is not converted")));
        } else if LH5801.is_mnemonic(l) {
            Out::Stmt(lower.clone(), self.operands(b, &items)?)
        } else if self.macros.contains(op) {
            Out::Stmt(op.into(), self.operands(b, &items)?)
        } else {
            let hint = unread_hint(&self.unread);
            return Err((ops.saturating_sub(op.len() + 1), format!("`{op}` is not an lh5801 instruction{hint}")));
        };
        Ok((out, comment))
    }
}

/// The macros that the files `src` includes (and what they include) define, in sdas's form or cuasm's.
fn scan_includes(src: &str, read: &dyn Fn(&str) -> Option<String>, depth: usize, st: &mut State) {
    for line in src.lines() {
        let Some((word, rest)) = line.trim().split_once([' ', '\t']) else { continue };
        if !word.eq_ignore_ascii_case(".include") {
            continue;
        }
        let Some((f, _)) = rest.trim_start().strip_prefix('"').and_then(|r| r.split_once('"')) else { continue };
        match read(f) {
            Some(inc) => {
                st.macros.extend(inc.lines().filter_map(dot_macro).map(str::to_string));
                if depth < MAX_DEPTH {
                    scan_includes(&inc, read, depth + 1, st);
                }
            }
            None => st.unread.push(f.to_string()),
        }
    }
}

pub(super) fn convert(text: &str, read: &dyn Fn(&str) -> Option<String>) -> Result<Conversion, Vec<crate::Diagnostic>> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let mut st = State { area: None, locals: None, macros: HashSet::new(), unread: Vec::new() };
    scan_includes(text, read, 1, &mut st);

    for (n, raw) in text.lines().enumerate() {
        let mut ln = Line { no: n as u32 + 1, errors: &mut errors, warnings: &mut warnings };
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let b: Vec<char> = raw.chars().collect();
        match line(&mut st, &b, &mut ln) {
            Ok(s) => out.push(s),
            Err((col, msg)) => {
                ln.refuse(col, msg);
                out.push(raw.to_string());
            }
        }
    }
    if st.locals.is_some() {
        errors.push(crate::Diagnostic::error(None, "a `.macro` has no `.endm`"));
    }
    finish(out, errors, warnings)
}

/// One line.
fn line(st: &mut State, b: &[char], ln: &mut Line) -> Res<String> {
    let skip_ws = |mut i: usize| {
        while i < b.len() && matches!(b[i], ' ' | '\t') {
            i += 1;
        }
        i
    };
    let word = |i: usize| {
        let mut e = i;
        while e < b.len() && is_sdas_ident(b[e]) {
            e += 1;
        }
        e
    };
    let text = |s: usize, e: usize| b[s..e].iter().collect::<String>();
    let i0 = skip_ws(0);
    if i0 == b.len() || b[i0] == ';' {
        return Ok(text(0, b.len()));
    }
    let w0e = word(i0);
    if w0e == i0 {
        return Err((i0, format!("`{}` is not converted from sdas", b[i0])));
    }
    let w0 = text(i0, w0e);

    // A constant: `NAME = e` (`==`, `=:`), `NAME .equ e`; `. = e` moves the location.
    let after = skip_ws(w0e);
    let equ_word = text(after, word(after)).to_ascii_lowercase();
    if b.get(after) == Some(&'=') || EQU.contains(&equ_word.as_str()) {
        let ops = if b.get(after) == Some(&'=') {
            after + if matches!(b.get(after + 1), Some('=' | ':')) { 2 } else { 1 }
        } else {
            word(after)
        };
        let (items, comment) = scan(b, ops)?;
        let value = st.one(b, &items, ops, "=")?;
        let ops_col = items.first().map_or(ops, |i| skip_ws(i.0));
        if w0 == "." {
            return Ok(layout(&text(0, i0), "", ".org", &value, ops_col, b, comment));
        }
        let name = label_name(&w0, st.locals()).filter(|n| !n.starts_with(".L"));
        let Some(name) = name else {
            return Err((i0, format!("`{w0}` is not converted as a constant name")));
        };
        return Ok(layout(&format!("{}{name}", text(0, i0)), &text(w0e, after), "=", &value, ops_col, b, comment));
    }
    // `.equ NAME, e`.
    if EQU.contains(&w0.to_ascii_lowercase().as_str()) {
        let (items, comment) = scan(b, after)?;
        let [(ns, ne), v] = items[..] else {
            return Err((after, format!("`{w0} NAME, value` is converted")));
        };
        let nm = text(ns, ne).trim().to_string();
        let Some(name) = label_name(&nm, st.locals()).filter(|n| !n.starts_with(".L")) else {
            return Err((ns, format!("`{nm}` is not converted as a constant name")));
        };
        let value = st.expr(b, v, 0)?;
        return Ok(layout(&format!("{}{name}", text(0, i0)), " ", "=", &value, skip_ws(v.0), b, comment));
    }

    // A label, then the statement.
    let (head, op_s) = if b.get(w0e) == Some(&':') {
        let end = if b.get(w0e + 1) == Some(&':') { w0e + 2 } else { w0e + 1 };
        let Some(name) = label_name(&w0, st.locals()) else {
            return Err((i0, format!("`{w0}` is not converted as a label")));
        };
        (format!("{}{name}:", text(0, i0)), end)
    } else {
        (text(0, i0), i0)
    };
    let has_label = op_s != i0;
    let op_start = skip_ws(op_s);
    if op_start == b.len() || b[op_start] == ';' {
        let comment = if op_start < b.len() { op_start } else { b.len() };
        return Ok(layout(&head, "", "", "", 0, b, comment));
    }
    let op_end = word(op_start);
    if op_end == op_start {
        return Err((op_start, format!("`{}` is not converted from sdas", b[op_start])));
    }
    let op = text(op_start, op_end);
    if b.get(op_end) == Some(&':') {
        return Err((op_start, "one label per line is converted".into()));
    }
    let after_op = skip_ws(op_end);
    if has_label
        && (b.get(after_op) == Some(&'=') || EQU.contains(&text(after_op, word(after_op)).to_lowercase().as_str()))
    {
        return Err((op_start, "a constant cannot share its line with a label in cuasm".into()));
    }
    let (out, comment) = st.statement(b, &op, after_op, has_label, ln)?;
    Ok(match out {
        Out::Stmt(new_op, ops) => layout(&head, &text(op_s, op_start), &new_op, &ops, after_op, b, comment),
        Out::Drop => layout(&head, "", "", "", 0, b, comment),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{convert, convert_with};

    fn conv(s: &str) -> String {
        convert("sdas", s).unwrap_or_else(|e| panic!("{e:?}")).text
    }

    fn refused(s: &str) -> String {
        let e = &convert("sdas", s).expect_err("should be refused")[0];
        let at = e.span.expect("a refused line");
        format!("{}:{}: {}", at.line, at.col, e.message)
    }

    #[test]
    fn corpus_lines() {
        let src = [
            "; header",
            "KATAFLAGS           = 0x785D  ; Katakana displayed flags",
            "\t.area CODE (ABS)",
            "\t.org 0xC000",
            "ST_MAIN_ROM:",
            "\tldi uh,0x78                     ; C000",
            "\tani #(0xF00B),0xFD              ; x",
            "\tlda (0x7A07)",
            "\tbch .+5",
            "\tlop ul,ST_MAIN_ROM",
            "\t.db <TRACE_ON                   ; y",
            "\t.db >TRACE_ON+1",
            "\t.db ST_MAIN_ROM-.-1             ; z",
            "BCMD_CHR_3_1 = . - 1",
            "\t.ascii \"AREAD\"",
            "\t.dw 0x1234, ST_MAIN_ROM",
            "\tvej 0xC0",
        ];
        let want = [
            "; header",
            "KATAFLAGS           = 0x785D  ; Katakana displayed flags",
            "\t.cpu  lh5801",
            "\t.org 0xC000",
            "ST_MAIN_ROM:",
            "\tldi uh,0x78                     ; C000",
            "\tani #(0xF00B),0xFD              ; x",
            "\tlda (0x7A07)",
            "\tbch $+5",
            "\tlop ul,ST_MAIN_ROM",
            "\t.db lo(TRACE_ON)                ; y",
            "\t.db hi(TRACE_ON)+1",
            "\t.db ST_MAIN_ROM-$-1             ; z",
            "BCMD_CHR_3_1 = $ - 1",
            "\t.db    \"AREAD\"",
            "\t.dw 0x1234, ST_MAIN_ROM",
            "\tvej 0xC0",
        ];
        assert_eq!(conv(&src.join("\n")), want.join("\n") + "\n");
    }

    #[test]
    fn template_lines() {
        assert_eq!(
            conv(
                "            .include \"PC1500.inc\"\nTOK_GOTO    .equ    0x92        ; GOTO\nR_NEW       .equ    W+0\n"
            ),
            "            .include \"PC1500.inc\"\nTOK_GOTO    =       0x92        ; GOTO\nR_NEW       =       W+0\n"
        );
        assert_eq!(conv("RENUM_MODES: .db    0x60        ; m\n"), "RENUM_MODES: .db    0x60        ; m\n");
        assert_eq!(conv("\t.equ X, 3 ; c\n"), "\tX =     3 ; c\n");
    }

    #[test]
    fn expressions() {
        assert_eq!(
            conv("\t.db 0h1F, 0o17, 0d09, 0b101, $$FF, $%11, $&7, $#12, 'A, 'B', '\\n, \"AB\n"),
            "\t.db 0x1F, 0xF, 9, 0b101, 0xFF, 0b11, 0x7, 12, 'A', 'B', 0x0A, 0x4142\n"
        );
        assert_eq!(conv("\t.db <(X+1), >-X, X-.-1, Y-.\n"), "\t.db lo(X+1), hi(-X), X-($+2)-1, Y-($+3)\n");
        assert_eq!(conv("\t.dw ., .\n"), "\t.dw $, ($+2)\n");
        assert_eq!(conv("A:\tbch 1$\n1$:\tnop\n"), "A:\tbch .L1\n.L1:\tnop\n");
        assert_eq!(conv("\t.db ';, 0 ; c\n"), "\t.db ';', 0 ; c\n");
        assert_eq!(conv("\t.db (X&1)^2\n"), "\t.db (X&1)^2\n");
    }

    #[test]
    fn strings() {
        assert_eq!(conv("\t.ascii /a;\"b\\\\/ ; c\n"), "\t.db    \"a;\\\"b\\\\\\\\\" ; c\n");
        assert_eq!(conv("\t.asciz \"AB\"\n"), "\t.db    \"AB\", 0\n");
        assert_eq!(conv("\t.ascis \"AB\"\n"), "\t.db    \"A\", 0xC2\n");
        assert_eq!(conv("\t.ascii \"\\101\\tx\"\n"), "\t.db    \"A\\x09x\"\n");
    }

    #[test]
    fn space_and_location() {
        assert_eq!(conv("\t.ds 4\n\t.blkw N+1\n. = . + 2\n"), "\t.org $ + 4\n\t.org  $ + 2 * (N+1)\n.org $ + 2\n");
    }

    #[test]
    fn conditions_and_macros() {
        let src = "\t.ifeq X & 1\n\t.ifdef Y\n\t.else\n\t.endif\n\t.ifgt N\n\t.endif\n\t.endif\n\
                   \t.macro TWICE, r, ?l\nl:\tinc r\n\tbch l\n\t.endm\n\tTWICE a\n";
        let want = "\t.if   (X & 1) == 0\n\t.ifdef Y\n\t.else\n\t.endif\n\t.if   N > 0\n\t.endif\n\t.endif\n\
                    \t.macro TWICE r\n.l:\tinc r\n\tbch .l\n\t.endm\n\tTWICE a\n";
        assert_eq!(conv(src), want);
    }

    #[test]
    fn macros_of_an_include() {
        // sdas's form or cuasm's (the include already converted), also in an include of the include.
        let src = "\t.include \"mac.inc\"\n\tTWICE a\nx:\tNONE ; c\n";
        for inc in
            ["\t.macro TWICE, r, ?l\n\tinc r\n\t.endm\n.macro NONE ; c\n\t.endm\n", ".macro TWICE r\n\t.macro  NONE\n"]
        {
            let read = |f: &str| (f == "mac.inc").then(|| inc.to_string());
            assert_eq!(convert_with("sdas", src, &read).unwrap().text, src);
            let nested = |f: &str| match f {
                "mac.inc" => Some("\t.include \"deep.inc\" ; c\n".to_string()),
                "deep.inc" => Some(inc.to_string()),
                _ => None,
            };
            assert_eq!(convert_with("sdas", src, &nested).unwrap().text, src);
        }
        assert_eq!(
            refused(src),
            "2:2: `TWICE` is not an lh5801 instruction (or a macro of mac.inc, which the converter could not read \
             beside the source)"
        );
        let e = convert_with("sdas", src, &|_| Some("X = 1\n".into())).unwrap_err();
        assert_eq!(e[0].message, "`TWICE` is not an lh5801 instruction");
    }

    #[test]
    fn dropped() {
        assert_eq!(conv("\t.module X ; m\n\t.globl Y\n"), "\t          ; m\n\n");
        assert_eq!(conv("\t.area CODE (ABS)\n\t.area CODE (ABS)\n"), "\t.cpu  lh5801\n\n");
    }

    #[test]
    fn refusals() {
        assert_eq!(refused("\t.area CODE"), "1:8: a relocatable `.area` is not converted: only `.area NAME (ABS)`");
        assert_eq!(refused("\t.rept 3"), "1:2: sdas `.rept` is not converted");
        assert_eq!(refused("\tfoo 1"), "1:2: `foo` is not an lh5801 instruction");
        assert_eq!(
            refused("\t.db X&1^2"),
            "1:9: sdas ranks `^` above `&`, cuasm (as C) the other way: add parentheses in the sdas source first"
        );
        assert_eq!(refused("\t.db a.b"), "1:6: `a.b` is not converted: cuasm names hold no `.` or `$`");
        assert_eq!(refused("\t.db 0x1G"), "1:6: `0x1G` is not an sdas number");
        assert_eq!(refused("\tldi a,#5"), "1:8: `#` is converted only before `(` (ME1 memory)");
        assert_eq!(refused("L: .org 0"), "1:1: a label on `.org` is not converted: put it on a line of its own");
        assert_eq!(refused("L: X = 1"), "1:4: a constant cannot share its line with a label in cuasm");
        assert_eq!(refused("\t.db (1"), "1:8: `)` is missing");
    }
}
