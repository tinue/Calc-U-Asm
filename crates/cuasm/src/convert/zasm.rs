//! zasm 4 → cuasm.
//!
//! The subset converted is what the PC-1600 Z80 corpus (the ROM sources `tools/romdis/build.py` writes), the SDK's
//! PC-1600 templates and plain user programs use, read the way zasm (`Z80Assembler.cpp`) reads it:
//!
//! - **Lines.** A name in column 1 is a label (zasm's colon is optional, cuasm's is added); `::` is one colon.
//!   `NAME equ e`, `NAME defl e` and `NAME = e` become `NAME = e` (a `defl` name defined twice with two values is
//!   an error in cuasm). Statements joined by `\` give one line each, the label on the first, so line numbers move.
//! - **Directives.** `org` (also `.org`), `defb`/`db`/`.byte`/`defm`/`dm`/`.text`/`.ascii`, `defw`/`dw`/`.word`,
//!   `defs`/`ds`/`.block`, `.asciz` become `.org`, `.db`, `.dw`, `.ds`. The first `org` (or `#code`, or `#target`)
//!   brings `.cpu z80` with it when `#target` did not already give it: on the last empty line before it, so line
//!   numbers do not move, else (none, or an `.if` or a macro in between) on a line of its own. `end` ends the
//!   source (what follows becomes comments).
//! - **Fill.** zasm fills with 0xFF without `#target` and under `#target rom`, with 0x00 under `#target bin|ram`;
//!   cuasm's fill is 0xFF. So a `defs n` gets its fill byte written out where it is 0x00, and a later `org` (a gap)
//!   becomes `.ds A - $, F` where F is not 0xFF; `org A, F` always does.
//! - **`#` directives.** `#target bin|rom|ram` gives `.cpu z80`; `#code NAME, A` becomes `.org A`, and
//!   `#code NAME, A, S` becomes `.bank NAME, base=A, size=S` (with `fill=0x00` under bin/ram); a second `#code` is
//!   refused (cuasm writes each bank to its own file). `#include`, `#insert`, `#assert`, `#if`, `#elif`, `#else`,
//!   `#endif` and `#end` become `.include`, `.incbin`, `.assert`, `.if` … and the end; a `#code` in each branch
//!   of an `#if` is a first one. `#define NAME value` (zasm's `NAME:: equ value`) becomes `NAME ?= value`, which
//!   `-D` may set. A segment name may hold `.` (`#code M.BIN, A`) where only `.org` is written.
//! - **Data.** As zasm reads a `defb` item: a string of one character is a number (`'A'+1`), a longer one bytes,
//!   with zasm's `"AB"+0x80` on the last byte; a word `$hhhh` (more than two digits) or `hhhhH` (more than three
//!   characters) is a run of hex bytes (`defb 1234H` writes 12 34). zasm strings have no escapes.
//! - **Instructions** keep zasm's operands; zasm's other spellings become Zilog's: `sub a, x` (and `and`, `xor`,
//!   `or`, `cp`) → `sub x`, `ex hl, de` → `ex de, hl`, `rst 1` … `rst 7` → `rst 0x08` … `rst 0x38`.
//! - **Macros.** `NAME macro a, b` … `endm` becomes `.macro NAME a, b` … `.endm`, with `&a` (any tag character)
//!   `a` in the body; a call is kept, also of a macro that an included file defines (read through `convert_with`'s
//!   reader: zasm's form or cuasm's).
//! - **Far calls.** A far-call macro, as the zasm `PC1600*.inc` write a banked ROM routine (`NAME macro` /
//!   `rst 20H` / `defb bank` / `defw address` / `endm`), becomes the banked constant `NAME = address @ bank` (its
//!   body lines go), with the generic `.macro farcall` of cuasm's PC-1600 includes before the first,
//!   unless an include brings it. A statement that is only such a name, defined here or in an included file (read
//!   through `convert_with`'s reader: zasm's macro or the cuasm include's `NAME = A @ B`), becomes `farcall NAME`:
//!   the same bytes.
//! - **Expressions.** `NNNNH`, `0xNN`, `$NN`, `&NN`, `%101`, `101B`, `0b101`, `NNd`, `'c'`, `"c"`; `$` and `.` are
//!   the location; `<(x)` / `>(x)` and `lo(x)` / `hi(x)` become `lo(x)` / `hi(x)`; `and or xor shl shr eq ne lt le gt
//!   ge`, `=` and `<>` become C's operators. zasm ranks its operators otherwise than C (`&` above `+`, `<<` above
//!   `*`, `&&` with `||`), so an unparenthesised chain that the two would group differently is refused: add the
//!   parentheses in the zasm source first.
//!
//! Everything else (`#data`, `#local`, `#define` without a value or with arguments, `#charset`, `?:`, `min()`, `defined()`, `$$`, reusable labels
//! `1$`, names with `.` …) is refused with its place.

use std::collections::HashMap;

use super::{
    Conversion, Line, MAX_DEPTH, c_rank, char_lit, dot_macro, finish, is_ident, is_ident_start, is_name, layout,
    skip_ws, string_lit, text, unread_hint,
};
use crate::cpu::{Cpu, z80::Z80};

/// A refusal: the column (0-based, in characters) and the message.
type Res<T> = Result<T, (usize, String)>;

/// zasm's word characters (`nextWord`): a name or number may hold `.`.
fn is_word(c: char) -> bool {
    is_ident(c) || c == '.'
}

/// Whether the `'` at `i` is the prime of `af'`.
fn is_prime(b: &[char], i: usize) -> bool {
    i >= 2
        && b[i - 2].eq_ignore_ascii_case(&'a')
        && b[i - 1].eq_ignore_ascii_case(&'f')
        && (i == 2 || !is_word(b[i - 3]))
}

/// The end of the quoted word at `i` (`"…"` or `'…'`, zasm's `''` and `'''` included): the index after it.
fn quote_end(b: &[char], i: usize) -> usize {
    let q = b[i];
    if q == '\'' && b.get(i + 1) == Some(&'\'') {
        return if b.get(i + 2) == Some(&'\'') { i + 3 } else { i + 2 };
    }
    match b[i + 1..].iter().position(|&c| c == q) {
        Some(n) => i + n + 2,
        None => b.len(),
    }
}

/// The index of the comment's `;`, outside strings and character literals.
fn comment_at(b: &[char]) -> usize {
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            ';' => return i,
            '\'' if is_prime(b, i) => i += 1,
            '"' | '\'' => i = quote_end(b, i),
            _ => i += 1,
        }
    }
    b.len()
}

/// `[s, e)` split at `sep` outside strings (and, for `,`, outside parentheses).
fn split(b: &[char], s: usize, e: usize, sep: char) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut start, mut depth, mut i) = (s, 0i32, s);
    while i < e {
        match b[i] {
            '\'' if is_prime(b, i) => {}
            '"' | '\'' => {
                i = quote_end(b, i).min(e);
                continue;
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && (depth == 0 || sep != ',') => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push((start, e));
    out
}

fn word_end(b: &[char], mut i: usize, e: usize) -> usize {
    while i < e && is_word(b[i]) {
        i += 1;
    }
    i
}

/// Hex digits as cuasm writes them: `0x` and the digits, less a `0` that only made zasm read a number where whole
/// bytes remain (`0F8H` → `0xF8`, `0DH` → `0x0D`).
fn hex(d: &str) -> String {
    let d = match d.strip_prefix('0') {
        Some(r) if r.starts_with(|c: char| c.is_ascii_alphabetic()) && r.len() % 2 == 0 => r,
        _ => d,
    };
    format!("0x{d}")
}

/// A word starting with a digit, read as zasm reads a number.
fn number(w: &str) -> Option<String> {
    let all = |s: &str, f: fn(&char) -> bool| !s.is_empty() && s.chars().all(|c| f(&c));
    let lower = w.to_ascii_lowercase();
    if let Some(d) = lower.strip_prefix("0x") {
        return all(d, char::is_ascii_hexdigit).then(|| format!("0x{}", &w[2..]));
    }
    if let Some(d) = lower.strip_prefix("0b").filter(|d| d.ends_with(['0', '1'])) {
        return all(d, |c| matches!(c, '0' | '1')).then(|| format!("0b{}", &w[2..]));
    }
    let (body, last) = w.split_at(w.len() - 1);
    match last {
        "h" | "H" => all(body, char::is_ascii_hexdigit).then(|| hex(body)),
        "b" | "B" => all(body, |c| matches!(c, '0' | '1')).then(|| format!("0b{body}")),
        "d" | "D" => all(body, char::is_ascii_digit).then(|| body.to_string()),
        _ => all(w, char::is_ascii_digit).then(|| w.to_string()),
    }
}

/// The quoted text at `i` (closed, printable ASCII) as bytes, and the index after it.
fn quoted(b: &[char], i: usize, e: usize) -> Res<(Vec<u32>, usize)> {
    let q = quote_end(b, i);
    if q > e || q < i + 2 || b[q - 1] != b[i] {
        return Err((i, "the string or character is not closed".into()));
    }
    let cs: Vec<char> =
        if q == i + 3 && b[i + 1] == '\'' && b[i] == '\'' { vec!['\''] } else { b[i + 1..q - 1].to_vec() };
    if let Some(c) = cs.iter().find(|c| !c.is_ascii() || c.is_ascii_control()) {
        return Err((
            i,
            format!("`{}` in a string is not converted: zasm's byte for it depends on its charset", c.escape_default()),
        ));
    }
    Ok((cs.into_iter().map(u32::from).collect(), q))
}

/// zasm's rank of a binary operator (higher binds tighter), and C's (cuasm's).
fn ranks(op: &str) -> (u8, u8) {
    let zasm = match op {
        "||" | "&&" => 1,
        "==" | "!=" | "<" | "<=" | ">" | ">=" => 2,
        "+" | "-" => 3,
        "|" | "^" | "&" => 5,
        "<<" | ">>" => 6,
        _ => 4, // * / %
    };
    (zasm, c_rank(op))
}

/// The converter of one zasm expression in `b[i..e]`, whitespace kept.
struct Ex<'a> {
    b: &'a [char],
    i: usize,
    e: usize,
    out: String,
}

impl Ex<'_> {
    fn peek(&self) -> Option<char> {
        (self.i < self.e).then(|| self.b[self.i])
    }

    fn at(&self, k: usize) -> Option<char> {
        (self.i + k < self.e).then(|| self.b[self.i + k])
    }

    fn ws(&mut self) {
        while let Some(c @ (' ' | '\t')) = self.peek() {
            self.out.push(c);
            self.i += 1;
        }
    }

    fn expr(&mut self) -> Res<()> {
        let mut ops: Vec<(&'static str, usize)> = Vec::new();
        self.term()?;
        loop {
            self.ws();
            let Some((op, len)) = self.binary_op()? else { break };
            let at = self.i;
            for &(o, _) in &ops {
                let (za, ca) = ranks(o);
                let (zb, cb) = ranks(op);
                if za.cmp(&zb) != ca.cmp(&cb) {
                    return Err((
                        at,
                        format!(
                            "zasm and cuasm (as C) group `{o}` and `{op}` differently: add parentheses in the zasm source first"
                        ),
                    ));
                }
            }
            ops.push((op, at));
            self.out.push_str(op);
            self.i += len;
            self.term()?;
        }
        Ok(())
    }

    /// The binary operator here, as cuasm writes it, and its length in the source.
    fn binary_op(&self) -> Res<Option<(&'static str, usize)>> {
        let two: String = [self.at(0), self.at(1)].iter().flatten().collect();
        let op = match two.as_str() {
            "&&" => "&&",
            "||" => "||",
            "==" => "==",
            "!=" | "<>" => "!=",
            "<=" => "<=",
            ">=" => ">=",
            "<<" => "<<",
            ">>" => ">>",
            _ => "",
        };
        if !op.is_empty() {
            return Ok(Some((op, 2)));
        }
        let op = match self.peek() {
            Some('=') => "==",
            Some('<') => "<",
            Some('>') => ">",
            Some('+') => "+",
            Some('-') => "-",
            Some('*') => "*",
            Some('/') => "/",
            Some('%') => "%",
            Some('&') => "&",
            Some('|') => "|",
            Some('^') => "^",
            Some('?') => return Err((self.i, "zasm's `?:` is not converted".into())),
            Some(c) if is_ident_start(c) => {
                let e = word_end(self.b, self.i, self.e);
                let w = text(self.b, self.i, e).to_ascii_lowercase();
                let op = match w.as_str() {
                    "and" => "&",
                    "or" => "|",
                    "xor" => "^",
                    "shl" => "<<",
                    "shr" => ">>",
                    "eq" => "==",
                    "ne" => "!=",
                    "lt" => "<",
                    "le" => "<=",
                    "gt" => ">",
                    "ge" => ">=",
                    _ => return Ok(None),
                };
                return Ok(Some((op, e - self.i)));
            }
            _ => return Ok(None),
        };
        Ok(Some((op, 1)))
    }

    /// `(` expression `)`, the `(` here.
    fn group(&mut self) -> Res<()> {
        self.out.push('(');
        self.i += 1;
        self.expr()?;
        self.ws();
        if self.peek() != Some(')') {
            return Err((self.i, "`)` is missing".into()));
        }
        self.out.push(')');
        self.i += 1;
        Ok(())
    }

    fn digits(&mut self, f: fn(&char) -> bool) -> String {
        let s = self.i;
        while self.peek().as_ref().is_some_and(f) {
            self.i += 1;
        }
        text(self.b, s, self.i)
    }

    fn term(&mut self) -> Res<()> {
        self.ws();
        let Some(c) = self.peek() else {
            return Err((self.i, "an operand is missing".into()));
        };
        let start = self.i;
        match c {
            '+' | '-' | '~' | '!' => {
                self.out.push(c);
                self.i += 1;
                return self.term();
            }
            '#' => {
                // sdasz80's immediate mark, which zasm skips.
                self.i += 1;
                return self.term();
            }
            '(' => return self.group(),
            '"' | '\'' => {
                let (cs, q) = quoted(self.b, self.i, self.e)?;
                if cs.len() != 1 {
                    return Err((start, "a string in an expression is not converted: one character only".into()));
                }
                self.out.push_str(&char_lit(cs[0]));
                self.i = q;
            }
            '$' => {
                self.i += 1;
                if self.peek() == Some('$') {
                    return Err((start, "zasm's `$$` is not converted".into()));
                }
                let d = self.digits(char::is_ascii_hexdigit);
                self.out.push_str(&if d.is_empty() { "$".to_string() } else { format!("0x{d}") });
            }
            '&' | '%' => {
                self.i += 1;
                let (d, base) = if c == '&' {
                    (self.digits(char::is_ascii_hexdigit), "0x")
                } else {
                    (self.digits(|c| matches!(c, '0' | '1')), "0b")
                };
                if d.is_empty() {
                    return Err((start, format!("`{c}` is not converted here")));
                }
                self.out.push_str(&format!("{base}{d}"));
            }
            '<' | '>' => {
                self.i += 1;
                self.i = skip_ws(self.b, self.i, self.e);
                if self.peek() != Some('(') {
                    return Err((start, format!("`{c}` is converted only before `(` (zasm's lo/hi)")));
                }
                self.out.push_str(if c == '<' { "lo" } else { "hi" });
                return self.group();
            }
            c if c.is_ascii_digit() || c == '.' || is_ident_start(c) => {
                let e = word_end(self.b, self.i, self.e);
                let w = text(self.b, self.i, e);
                self.i = e;
                if w == "." {
                    self.out.push('$');
                } else if c.is_ascii_digit() {
                    if self.peek() == Some('$') {
                        return Err((start, format!("the reusable label `{w}$` is not converted")));
                    }
                    let Some(n) = number(&w) else {
                        return Err((start, format!("`{w}` is not a zasm number")));
                    };
                    self.out.push_str(&n);
                } else if w.contains('.') {
                    return Err((start, format!("`{w}` is not converted: cuasm names hold no `.`")));
                } else if self.peek() == Some('(') {
                    let f = w.to_ascii_lowercase();
                    if !matches!(f.as_str(), "lo" | "hi") {
                        return Err((start, format!("zasm's `{w}()` is not converted")));
                    }
                    self.out.push_str(&f);
                    return self.group();
                } else if w.starts_with("__") {
                    return Err((start, format!("zasm's `{w}` is not converted")));
                } else {
                    self.out.push_str(&w);
                    if w.eq_ignore_ascii_case("af") && self.peek() == Some('\'') {
                        self.out.push('\'');
                        self.i += 1;
                    }
                }
            }
            _ => return Err((start, format!("`{c}` is not converted from zasm"))),
        }
        Ok(())
    }
}

/// One expression in `b[s..e]`, trimmed.
fn expr(b: &[char], s: usize, e: usize) -> Res<String> {
    let mut x = Ex { b, i: s, e, out: String::new() };
    x.expr()?;
    x.ws();
    if let Some(c) = x.peek() {
        return Err((x.i, format!("`{c}` is not converted from zasm here")));
    }
    Ok(x.out.trim().to_string())
}

/// Each comma-separated item converted by `f`, its leading whitespace kept.
fn items(b: &[char], s: usize, e: usize, mut f: impl FnMut(usize, usize) -> Res<String>) -> Res<String> {
    if b[s..e].iter().all(|c| matches!(c, ' ' | '\t')) {
        return Ok(String::new());
    }
    let mut out = Vec::new();
    for (is, ie) in split(b, s, e, ',') {
        let lead = skip_ws(b, is, ie);
        if lead == ie {
            return Err((is, "an operand is missing".into()));
        }
        out.push(format!("{}{}", text(b, is, lead), f(lead, ie)?));
    }
    Ok(out.join(","))
}

/// Exactly one expression in `b[s..e]`.
fn one(b: &[char], s: usize, e: usize, what: &str) -> Res<String> {
    match split(b, s, e, ',')[..] {
        [(is, ie)] if skip_ws(b, is, ie) < ie => expr(b, is, ie),
        [(is, _), (cs, _), ..] if skip_ws(b, is, cs) < cs => Err((cs, format!("`{what}` takes one value"))),
        _ => Err((s, format!("`{what}` needs a value"))),
    }
}

/// `"…"` (or a bare file name) in `b[s..e]`: the name.
fn file_name(b: &[char], s: usize, e: usize, what: &str) -> Res<String> {
    let s = skip_ws(b, s, e);
    let t = text(b, s, e);
    let t = t.trim_end();
    let name = match t.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        Some(n) => n.to_string(),
        None if !t.is_empty() && !t.contains(char::is_whitespace) && !t.contains(['"', '\'']) => t.to_string(),
        None => return Err((s, format!("`{what}` needs one file name"))),
    };
    if name.is_empty() || name.contains('"') {
        return Err((s, format!("`{what}` needs one file name")));
    }
    Ok(name)
}

/// One `defb`/`defm` item in `b[s..e]` (`s` at its first character), as zasm reads it: cuasm items.
fn byte_item(b: &[char], s: usize, e: usize) -> Res<Vec<String>> {
    let c = b[s];
    if c == '"' || c == '\'' {
        let (cs, q) = quoted(b, s, e)?;
        if cs.is_empty() {
            return Err((s, "an empty string writes nothing in zasm (it is an error there)".into()));
        }
        if cs.len() == 1 {
            return Ok(vec![expr(b, s, e)?]);
        }
        let r = skip_ws(b, q, e);
        if r == e {
            return Ok(vec![string_lit(&cs)]);
        }
        // zasm's `"AB"+0x80`: the operator applies to the last byte, with the rest of the item as its operand.
        let op = b[r];
        if !matches!(op, '+' | '-' | '|' | '&' | '^') {
            return Err((r, format!("`{op}` after a string is not converted")));
        }
        let v = expr(b, r + 1, e)?;
        let v = if v.chars().all(is_word) { v } else { format!("({v})") };
        let (last, head) = cs.split_last().expect("two or more");
        return Ok(vec![string_lit(head), format!("{}{op}{v}", char_lit(*last))]);
    }
    let w_end = if c == '$' {
        s + 1 + b[s + 1..e].iter().take_while(|c| c.is_ascii_hexdigit()).count()
    } else {
        word_end(b, s, e)
    };
    let w = text(b, s, w_end);
    let n = w.chars().count();
    let digits = if c == '$' && n > 3 {
        Some(w[1..].to_string())
    } else if n > 4 && c.is_ascii_digit() && w.ends_with(['h', 'H']) {
        let d = &w[..n - 1];
        Some(if d.len() % 2 == 1 && d.starts_with('0') { d[1..].to_string() } else { d.to_string() })
    } else {
        None
    };
    let Some(d) = digits else {
        if w.starts_with("__") {
            return Err((s, format!("zasm's `{w}` is not converted")));
        }
        return Ok(vec![expr(b, s, e)?]);
    };
    // zasm's hex bytes: `defb $1234` or `defb 1234H` writes 12 34.
    if skip_ws(b, w_end, e) != e {
        return Err((w_end, format!("zasm reads `{w}` in `defb` as hex bytes, and nothing may follow them")));
    }
    if d.len() % 2 == 1 || !d.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err((s, format!("zasm reads `{w}` in `defb` as hex bytes: an even number of hex digits is needed")));
    }
    Ok((0..d.len()).step_by(2).map(|k| format!("0x{}", &d[k..k + 2])).collect())
}

/// What zasm's `#target` chose.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    Ff,
    Zero,
}

struct State {
    /// `.cpu z80` written.
    cpu: bool,
    /// The statement just converted placed code first: `.cpu z80` goes before it.
    cpu_due: bool,
    /// `#target` seen.
    target: bool,
    fill: Fill,
    /// The first `org` or `#code` seen: a later `org` leaves a gap.
    placed: bool,
    /// The open `if`s: `placed` at the `if`, and whether a branch so far placed code. Each branch starts from the
    /// first, so a `#code` in each of `#if` … `#else` is a first one.
    conds: Vec<(bool, bool)>,
    /// `end` seen: the rest is ignored.
    ended: bool,
    /// Inside a macro: its tag character and parameters.
    mac: Option<(char, Vec<String>)>,
    /// Macro names (here or in an include), lower case → as defined.
    macros: HashMap<String, String>,
    /// Far-call macro names (here or in an include), lower case → as defined: a call becomes `farcall NAME`.
    farcalls: HashMap<String, String>,
    /// Included files the converter could not read (their macros are unknown).
    unread: Vec<String>,
}

/// One statement's result: an operation with operands, and the column of the operands in the source.
struct Stmt {
    op: String,
    ops: String,
    col: usize,
}

impl Stmt {
    fn new(op: impl Into<String>, ops: impl Into<String>, col: usize) -> Stmt {
        Stmt { op: op.into(), ops: ops.into(), col }
    }
}

/// zasm accepts a directive with or without a leading `.`.
fn dot(w: &str) -> &str {
    w.strip_prefix('.').unwrap_or(w)
}

const BYTES: [&str; 8] = ["defb", "db", "byte", "defm", "dm", "text", "ascii", "asciz"];

impl State {
    fn fill_byte(&self) -> &'static str {
        if self.fill == Fill::Zero { "0x00" } else { "0xFF" }
    }

    /// Keeps `placed` per branch of an `if` (`w` is `if`, `elif`, `else` or `endif`).
    fn branch(&mut self, w: &str) {
        match w {
            "if" => self.conds.push((self.placed, false)),
            "elif" | "else" => {
                if let Some((at_if, any)) = self.conds.last_mut() {
                    *any |= self.placed;
                    self.placed = *at_if;
                }
            }
            _ => {
                if let Some((_, any)) = self.conds.pop() {
                    self.placed |= any;
                }
            }
        }
    }

    /// `.cpu z80` before the statement that places code, when not yet written.
    fn cpu_line(&mut self) {
        if !self.cpu {
            self.cpu = true;
            self.cpu_due = true;
        }
    }

    /// A statement `op` with its operand field `b[s..e]` (`s` after the op word).
    fn statement(&mut self, b: &[char], op: &str, s: usize, e: usize) -> Res<Option<Stmt>> {
        let lower = op.to_ascii_lowercase();
        let col = skip_ws(b, s, e);
        let d = dot(&lower);
        let none = || -> Res<()> { if col < e { Err((col, format!("`{op}` takes no operand"))) } else { Ok(()) } };
        let stmt = match d {
            "org" => {
                let parts = split(b, s, e, ',');
                let a = one(b, parts[0].0, parts[0].1, op)?;
                if !self.placed {
                    if parts.len() > 1 {
                        return Err((parts[1].0 - 1, "a fill byte on the first `org` is not converted".into()));
                    }
                    self.placed = true;
                    self.cpu_line();
                    Stmt::new(".org", a, col)
                } else if parts.len() > 2 {
                    return Err((parts[2].0 - 1, "`org` takes an address and a fill byte".into()));
                } else if parts.len() == 2 || self.fill == Fill::Zero {
                    let f =
                        if parts.len() == 2 { one(b, parts[1].0, parts[1].1, op)? } else { self.fill_byte().into() };
                    let a = if a.chars().all(is_word) { a } else { format!("({a})") };
                    Stmt::new(".ds", format!("{a} - $, {f}"), col)
                } else {
                    Stmt::new(".org", a, col)
                }
            }
            "end" => {
                self.ended = true;
                return Ok(None);
            }
            _ if BYTES.contains(&d)
                && (lower.starts_with('.') || !matches!(d, "byte" | "text" | "ascii" | "asciz")) =>
            {
                if d == "asciz" {
                    let ops = items(b, col, e, |is, ie| {
                        if !matches!(b[is], '"' | '\'') {
                            return Err((is, "`.asciz` needs a string".into()));
                        }
                        Ok(byte_item(b, is, ie)?.join(", "))
                    })?;
                    Stmt::new(".db", format!("{ops}, 0"), col)
                } else {
                    let ops = items(b, col, e, |is, ie| Ok(byte_item(b, is, ie)?.join(", ")))?;
                    if ops.is_empty() {
                        return Err((s, format!("`{op}` needs a value")));
                    }
                    Stmt::new(".db", ops, col)
                }
            }
            "defw" | "dw" | "word" if d != "word" || lower.starts_with('.') => {
                let ops = items(b, col, e, |is, ie| expr(b, is, ie))?;
                if ops.is_empty() {
                    return Err((s, format!("`{op}` needs a value")));
                }
                Stmt::new(".dw", ops, col)
            }
            "defs" | "ds" | "block" if d != "block" || lower.starts_with('.') => {
                let parts = split(b, s, e, ',');
                let n = one(b, parts[0].0, parts[0].1, op)?;
                let f = match parts.len() {
                    1 => self.fill_byte().to_string(),
                    2 => one(b, parts[1].0, parts[1].1, op)?,
                    _ => return Err((parts[2].0 - 1, format!("`{op}` takes a count and a fill byte"))),
                };
                Stmt::new(".ds", if parts.len() == 1 && self.fill == Fill::Ff { n } else { format!("{n}, {f}") }, col)
            }
            "if" | "elif" => {
                let c = one(b, s, e, op)?;
                self.branch(d);
                Stmt::new(format!(".{d}"), c, col)
            }
            "else" | "endif" => {
                none()?;
                self.branch(d);
                Stmt::new(format!(".{d}"), "", col)
            }
            "endm" => {
                none()?;
                if self.mac.take().is_none() {
                    return Err((s.saturating_sub(op.len()), "`endm` without `macro`".into()));
                }
                Stmt::new(".endm", "", col)
            }
            _ if self.farcalls.contains_key(&lower) => {
                none()?;
                Stmt::new("farcall", self.farcalls[&lower].clone(), 0)
            }
            _ if self.macros.contains_key(&lower) => {
                let name = self.macros[&lower].clone();
                Stmt::new(name, items(b, col, e, |is, ie| expr(b, is, ie))?, col)
            }
            _ if Z80.is_mnemonic(&lower) => {
                let mut ops = Vec::new();
                if col < e {
                    for (is, ie) in split(b, col, e, ',') {
                        let lead = skip_ws(b, is, ie);
                        if lead == ie {
                            return Err((is, "an operand is missing".into()));
                        }
                        ops.push((text(b, is, lead), expr(b, lead, ie)?));
                    }
                }
                zilog(&lower, &mut ops);
                let ops: Vec<String> = ops.into_iter().map(|(w, o)| format!("{w}{o}")).collect();
                Stmt::new(op, ops.join(","), col)
            }
            _ => {
                let at = s.saturating_sub(op.chars().count());
                if lower.starts_with('.') || matches!(d, "defl" | "align" | "macro" | "set") {
                    return Err((at, format!("zasm's `{op}` is not converted here")));
                }
                let hint = unread_hint(&self.unread);
                return Err((at, format!("`{op}` is not a z80 instruction{hint}")));
            }
        };
        Ok(Some(stmt))
    }

    /// A `#` line, `b[i]` the `#`.
    fn directive(&mut self, b: &[char], i: usize, e: usize, ln: &mut Line) -> Res<Option<Stmt>> {
        let ws = skip_ws(b, i + 1, e);
        let we = word_end(b, ws, e);
        let w = text(b, ws, we).to_ascii_lowercase();
        let col = skip_ws(b, we, e);
        let stmt = match w.as_str() {
            "target" => {
                if self.target {
                    return Err((i, "a second `#target`".into()));
                }
                let t = text(b, col, e).trim().to_ascii_lowercase();
                self.fill = match t.as_str() {
                    "rom" => Fill::Ff,
                    "bin" | "ram" => Fill::Zero,
                    _ => return Err((col, format!("`#target {t}` is not converted: only bin, rom and ram"))),
                };
                self.target = true;
                if self.cpu {
                    return Ok(None);
                }
                self.cpu = true;
                Stmt::new(".cpu", "z80", 0)
            }
            "code" => {
                if self.placed {
                    return Err((
                        i,
                        "a second code segment is not converted (cuasm writes each `.bank` to a file of its own)"
                            .into(),
                    ));
                }
                let parts = split(b, col, e, ',');
                let name = text(b, parts[0].0, parts[0].1).trim().to_string();
                if name.is_empty() || !name.chars().all(is_word) {
                    return Err((col, "`#code` needs a segment name".into()));
                }
                let mut args = Vec::new();
                for &(ps, pe) in &parts[1..] {
                    if text(b, ps, pe).trim() == "*" {
                        return Err((ps, "`*` in `#code` is not converted".into()));
                    }
                    args.push(expr(b, ps, pe)?);
                }
                self.placed = true;
                self.cpu_line();
                match &args[..] {
                    [a] => Stmt::new(".org", a.clone(), 0),
                    [_, _] if !is_name(&name) => {
                        return Err((
                            col,
                            format!(
                                "`{name}` is not converted as a bank name: cuasm names hold letters, digits and `_`"
                            ),
                        ));
                    }
                    [a, size] => {
                        let fill = if self.fill == Fill::Zero { ", fill=0x00" } else { "" };
                        Stmt::new(".bank", format!("{name}, base={a}, size={size}{fill}"), 0)
                    }
                    [] => return Err((col, "`#code` without an address is not converted".into())),
                    _ => return Err((parts[3].0 - 1, "`#code` flags are not converted".into())),
                }
            }
            "include" | "insert" => {
                let f = file_name(b, col, e, &format!("#{w}"))?;
                if w == "include" {
                    ln.warn(col, format!("{f} is included: convert it as well"));
                }
                Stmt::new(if w == "include" { ".include" } else { ".incbin" }, format!("\"{f}\""), col)
            }
            "assert" => Stmt::new(".assert", one(b, col, e, "#assert")?, col),
            "if" | "elif" => {
                let c = one(b, col, e, &format!("#{w}"))?;
                self.branch(&w);
                Stmt::new(format!(".{w}"), c, col)
            }
            "else" | "endif" => {
                if col < e {
                    return Err((col, format!("`#{w}` takes no operand")));
                }
                self.branch(&w);
                Stmt::new(format!(".{w}"), "", col)
            }
            "end" => {
                self.ended = true;
                return Ok(None);
            }
            _ => return Err((i, format!("zasm's `#{w}` is not converted"))),
        };
        Ok(Some(stmt))
    }
}

/// A converted number (`0x…` or decimal).
fn value(n: &str) -> Option<u32> {
    match n.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => n.parse().ok(),
    }
}

/// zasm's other spellings, in Zilog's.
fn zilog(mnem: &str, ops: &mut Vec<(String, String)>) {
    let is = |o: &(String, String), r: &str| o.1.eq_ignore_ascii_case(r);
    match (mnem, &ops[..]) {
        ("sub" | "and" | "xor" | "or" | "cp", [a, _]) if is(a, "a") => {
            ops.remove(0);
            ops[0].0 = String::new();
        }
        ("ex", [a, d]) if is(a, "hl") && is(d, "de") => {
            let (wa, wd) = (ops[0].0.clone(), ops[1].0.clone());
            *ops = vec![(wa, "de".into()), (wd, "hl".into())];
        }
        ("rst", [(w, n)]) => {
            if let Some(v @ 1..=7) = value(n) {
                *ops = vec![(w.clone(), format!("0x{:02X}", v * 8))];
            }
        }
        _ => {}
    }
}

/// The generic far call of cuasm's PC-1600 includes, written once into a file whose own far-call macros become
/// banked constants.
const FARCALL: [&str; 7] = [
    "\t.macro  farcall target",
    "\t.assert hasbank(target), \"farcall needs a constant with a bank: use call\"",
    "\trst     0x20",
    "\t.db     hasbank(target) ? bank(target) : 0      ; one error, not two",
    "\t.dw     target",
    "\t.endm",
    "",
];

/// A far-call macro, as the zasm `PC1600*.inc` write a banked ROM routine:
/// `NAME macro` / `rst 20H` / `defb bank` / `defw address` / `endm` (blank and comment lines between).
struct FarMacro {
    name: String,
    /// The line (0-based) of the `endm`.
    end: usize,
    /// The bank's and the address's operand: line (0-based), start and end column.
    bank: (usize, usize, usize),
    addr: (usize, usize, usize),
}

/// The code of a line (before its comment), as characters.
fn code_of(line: &str) -> Vec<char> {
    let mut b: Vec<char> = line.strip_suffix('\r').unwrap_or(line).chars().collect();
    b.truncate(comment_at(&b));
    b
}

/// The far-call macro that starts at line `k`, if one does.
fn far_macro(lines: &[&str], k: usize) -> Option<FarMacro> {
    let b = code_of(lines[k]);
    let we = word_end(&b, 0, b.len());
    if we == 0 || !b[0].is_ascii_alphabetic() && b[0] != '_' {
        return None;
    }
    let colons = b[we..].iter().take_while(|&&c| c == ':').count().min(2);
    let ms = skip_ws(&b, we + colons, b.len());
    let me = word_end(&b, ms, b.len());
    if !dot(&text(&b, ms, me).to_ascii_lowercase()).eq("macro") || skip_ws(&b, me, b.len()) != b.len() {
        return None;
    }
    let (mut bank, mut addr) = (None, None);
    let mut want = ["rst", "defb", "defw", "endm"].into_iter();
    let mut next = want.next();
    for (j, line) in lines.iter().enumerate().skip(k + 1) {
        let b = code_of(line);
        let os = skip_ws(&b, 0, b.len());
        if os == b.len() {
            continue;
        }
        let oe = word_end(&b, os, b.len());
        if os == 0 || oe == os {
            return None;
        }
        let op = dot(&text(&b, os, oe).to_ascii_lowercase()).to_string();
        let op = match op.as_str() {
            "db" => "defb".to_string(),
            "dw" => "defw".to_string(),
            _ => op,
        };
        if Some(op.as_str()) != next {
            return None;
        }
        let vs = skip_ws(&b, oe, b.len());
        let ve = b.len() - b[vs..].iter().rev().take_while(|c| matches!(c, ' ' | '\t')).count();
        let single = vs < ve && split(&b, vs, ve, ',').len() == 1 && !matches!(b[vs], '"' | '\'');
        match op.as_str() {
            "rst" => {
                if value(&expr(&b, vs, ve).ok()?) != Some(0x20) {
                    return None;
                }
            }
            "defb" if single => bank = Some((j, vs, ve)),
            "defw" if single => addr = Some((j, vs, ve)),
            "endm" if vs == b.len() => {
                let head = code_of(lines[k]);
                return Some(FarMacro { name: text(&head, 0, we), end: j, bank: bank?, addr: addr? });
            }
            _ => return None,
        }
        next = want.next();
    }
    None
}

/// The far-call macros of a file, by the line (0-based) each starts at, in order.
fn far_macros(lines: &[&str]) -> Vec<(usize, FarMacro)> {
    let mut found = Vec::new();
    let mut k = 0;
    while k < lines.len() {
        match far_macro(lines, k) {
            Some(m) => {
                let next = m.end + 1;
                found.push((k, m));
                k = next;
            }
            None => k += 1,
        }
    }
    found
}

/// The macro name of a line `NAME macro …`.
fn macro_name(b: &[char]) -> Option<String> {
    let we = word_end(b, 0, b.len());
    let ms = skip_ws(b, we + b[we..].iter().take_while(|&&c| c == ':').count().min(2), b.len());
    let name = text(b, 0, we);
    let word = text(b, ms, word_end(b, ms, b.len())).to_ascii_lowercase();
    (dot(&word) == "macro" && is_name(&name)).then_some(name)
}

/// The macros an included file (and what it includes) defines, in zasm's form or cuasm's, and its far-call names:
/// zasm's far-call macros, or cuasm's banked constants (`NAME = A @ B`, the cuasm `PC1600*.inc`). True when it defines the generic `farcall` or a
/// far-call macro (which becomes `farcall` when that file is converted).
fn scan_include(src: &str, read: &dyn Fn(&str) -> Option<String>, depth: usize, st: &mut State) -> bool {
    let lines: Vec<&str> = src.lines().collect();
    let fars = far_macros(&lines);
    let mut farcall = !fars.is_empty();
    for (_, m) in fars {
        st.farcalls.insert(m.name.to_ascii_lowercase(), m.name);
    }
    // (A far-call macro is registered below as a macro too: `farcalls` goes first.)
    for line in &lines {
        let b = code_of(line);
        let s = skip_ws(&b, 0, b.len());
        let t = text(&b, s, b.len());
        let lower = t.to_ascii_lowercase();
        if let Some(name) = macro_name(&b).or_else(|| dot_macro(&t).map(str::to_string)) {
            farcall |= name.eq_ignore_ascii_case("farcall");
            st.macros.insert(name.to_ascii_lowercase(), name);
        } else if let Some(rest) = lower.strip_prefix("#include").or_else(|| lower.strip_prefix(".include")) {
            let rest = &t[t.len() - rest.len()..];
            let name = rest.trim().trim_matches('"');
            if depth < MAX_DEPTH {
                match read(name) {
                    Some(inc) => farcall |= scan_include(&inc, read, depth + 1, st),
                    None => st.unread.push(name.to_string()),
                }
            }
        } else if s == 0
            && let Some((name, value)) = t.split_once('=')
        {
            let name = name.trim();
            if !value.starts_with('=') && value.contains('@') && is_name(name) {
                st.farcalls.insert(name.to_ascii_lowercase(), name.to_string());
            }
        }
    }
    farcall
}

pub(super) fn convert(src: &str, read: &dyn Fn(&str) -> Option<String>) -> Result<Conversion, Vec<crate::Diagnostic>> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let mut st = State {
        cpu: false,
        cpu_due: false,
        target: false,
        fill: Fill::Ff,
        placed: false,
        conds: Vec::new(),
        ended: false,
        mac: None,
        macros: HashMap::new(),
        farcalls: HashMap::new(),
        unread: Vec::new(),
    };
    let lines: Vec<&str> = src.lines().collect();
    // This file's far-call macros, and the macros and far-call names of what it includes.
    let mut fars = HashMap::new();
    for (k, m) in far_macros(&lines) {
        st.farcalls.insert(m.name.to_ascii_lowercase(), m.name.clone());
        fars.insert(k, m);
    }
    let mut include_farcall = false;
    for line in &lines {
        let b = code_of(line);
        let s = skip_ws(&b, 0, b.len());
        if b.get(s) == Some(&'#') {
            let ws = skip_ws(&b, s + 1, b.len());
            let we = word_end(&b, ws, b.len());
            if text(&b, ws, we).eq_ignore_ascii_case("include")
                && let Ok(f) = file_name(&b, we, b.len(), "#include")
            {
                match read(&f) {
                    Some(inc) => include_farcall |= scan_include(&inc, read, 1, &mut st),
                    None => st.unread.push(f),
                }
            }
        }
    }
    let mut n = 0;
    while n < lines.len() {
        let raw = lines[n].strip_suffix('\r').unwrap_or(lines[n]);
        if st.ended {
            let t = raw.trim_start();
            out.push(if t.is_empty() || t.starts_with(';') { raw.to_string() } else { format!(";{raw}") });
            n += 1;
            continue;
        }
        let mut ln = Line { no: n as u32 + 1, errors: &mut errors, warnings: &mut warnings };
        if st.mac.is_none()
            && let Some(m) = fars.get(&n)
        {
            // A far-call macro → a banked constant; the generic `farcall` before the first, unless an include
            // brings it.
            if !include_farcall {
                include_farcall = true;
                out.extend(FARCALL.iter().map(|l| l.to_string()));
            }
            let operand = |(l, s, e): (usize, usize, usize)| {
                let b: Vec<char> = lines[l].chars().collect();
                one(&b, s, e, if l == m.bank.0 { "defb" } else { "defw" }).map_err(|(c, msg)| (l, c, msg))
            };
            match (operand(m.addr), operand(m.bank)) {
                (Ok(a), Ok(bank)) => {
                    let b: Vec<char> = raw.chars().collect();
                    let c = comment_at(&b);
                    // As `NAME equ A` converts: `=` where `macro` was, the value 4 columns after it.
                    let we = word_end(&b, 0, c);
                    let ms = skip_ws(&b, we, c);
                    let ws = if ms > we { text(&b, we, ms) } else { " ".to_string() };
                    out.push(layout(&m.name, &ws, "=", &format!("{a} @ {bank}"), ms + 4, &b, c));
                }
                (Err((l, c, msg)), _) | (_, Err((l, c, msg))) => {
                    errors.push(crate::Diagnostic::error(Line::span(l as u32 + 1, c), msg));
                    out.push(raw.to_string());
                }
            }
            n = m.end + 1;
            continue;
        }
        let b: Vec<char> = raw.chars().collect();
        let mut conv = Vec::new();
        match line(&mut st, &b, &mut conv, &mut ln) {
            Ok(cpu_first) => {
                // `.cpu z80` before the first `org` takes the last empty line before it, so that line numbers do
                // not move; only an `.if` or a macro in between, or no empty line, makes it a line of its own.
                if cpu_first {
                    for j in (0..out.len()).rev() {
                        let t = out[j].trim();
                        if t.is_empty() {
                            out[j] = conv.remove(0);
                            break;
                        }
                        if [".if", ".elif", ".else", ".endif", ".macro", ".endm"]
                            .iter()
                            .any(|d| t.split_whitespace().next() == Some(d))
                        {
                            break;
                        }
                    }
                }
                out.extend(conv)
            }
            Err((col, msg)) => {
                ln.refuse(col, msg);
                out.push(raw.to_string());
            }
        }
        n += 1;
    }
    if st.mac.is_some() {
        errors.push(crate::Diagnostic::error(None, "a `macro` has no `endm`"));
    }
    finish(out, errors, warnings)
}

/// In a macro body: `&a` (the macro's tag and a parameter) → `a`.
fn untag(b: &[char], tag: char, params: &[String]) -> Vec<char> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == tag {
            let e = word_end(b, i + 1, b.len());
            if e > i + 1 && params.iter().any(|p| *p == text(b, i + 1, e)) {
                i += 1;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The `.cpu z80` that placing code brings, when the statement just converted is due one: whether it is.
fn cpu_due(st: &mut State, out: &mut Vec<String>) -> bool {
    let due = std::mem::take(&mut st.cpu_due);
    if due {
        out.push("\t.cpu z80".into());
    }
    due
}

/// One line; the cuasm lines go to `out`. True when the first of them is the `.cpu z80` that placing code brings.
fn line(st: &mut State, raw: &[char], out: &mut Vec<String>, ln: &mut Line) -> Res<bool> {
    st.cpu_due = false;
    let body;
    let b = match &st.mac {
        Some((tag, params)) => {
            body = untag(raw, *tag, params);
            &body[..]
        }
        None => raw,
    };
    let c = comment_at(b);
    let i0 = skip_ws(b, 0, c);
    if i0 == c {
        out.push(text(b, 0, b.len()));
        return Ok(false);
    }
    if b[i0] == '#' {
        if let Some(line) = define(b, i0, c)? {
            out.push(line);
            return Ok(false);
        }
        let r = st.directive(b, i0, c, ln)?;
        let cpu_first = cpu_due(st, out);
        out.push(match r {
            Some(s) => layout(&text(b, 0, i0), "", &s.op, &s.ops, s.col, b, c),
            None => layout(&text(b, 0, i0), "", "", "", 0, b, c),
        });
        return Ok(cpu_first);
    }

    // A label (or a constant, or a macro) in column 1.
    let mut head = String::new();
    let mut op_s = 0;
    if i0 == 0 && b[0] != '.' {
        let we = word_end(b, 0, c);
        if we == 0 {
            return Err((0, format!("`{}` in column 1 is not converted from zasm", b[0])));
        }
        let name = text(b, 0, we);
        let colons = b[we..c].iter().take_while(|&&ch| ch == ':').count().min(2);
        let after = skip_ws(b, we + colons, c);
        let ae = word_end(b, after, c);
        let next = text(b, after, ae).to_ascii_lowercase();
        let ok_name = is_name(&name);
        let check_name = |what: &str| -> Res<()> {
            if !ok_name {
                return Err((
                    0,
                    format!("`{name}` is not converted as a {what}: cuasm names hold letters, digits and `_`"),
                ));
            }
            if Z80.is_register(&name) {
                return Err((0, format!("`{name}` is a register or condition name in cuasm: rename the {what}")));
            }
            Ok(())
        };
        // `NAME equ e`, `NAME defl e`, `NAME = e`; `NAME set e` (not the instruction `set b, r`).
        let is_set = dot(&next) == "set" && split(b, ae, c, ',').len() == 1;
        let assign = if dot(&next) == "equ" || next == "defl" || is_set {
            Some(ae)
        } else if b.get(after) == Some(&'=') && b.get(after + 1) != Some(&'=') {
            Some(after + 1)
        } else {
            None
        };
        if let Some(vs) = assign {
            check_name("constant")?;
            let value = one(b, vs, c, &next)?;
            let ws = format!("{}{}", " ".repeat(colons), text(b, we + colons, after));
            let ws = if ws.is_empty() { " ".to_string() } else { ws };
            out.push(layout(&name, &ws, "=", &value, skip_ws(b, vs, c), b, c));
            return Ok(false);
        }
        if dot(&next) == "macro" {
            check_name("macro")?;
            if st.mac.is_some() {
                return Err((0, "a macro inside a macro is not converted".into()));
            }
            let mut tag = None;
            let mut params = Vec::new();
            let ps = skip_ws(b, ae, c);
            if ps < c {
                if !b[ps].is_ascii_alphabetic() {
                    tag = Some(b[ps]);
                }
                for (s, e) in split(b, ps, c, ',') {
                    let t = text(b, s, e);
                    let t = t.trim();
                    let p = match tag {
                        Some(tc) => t.strip_prefix(tc).unwrap_or(t),
                        None => t,
                    };
                    if !is_name(p) {
                        return Err((s, format!("`{t}` is not converted as a macro parameter")));
                    }
                    params.push(p.to_string());
                }
            }
            let head = if params.is_empty() { name.clone() } else { format!("{name} {}", params.join(", ")) };
            st.macros.insert(name.to_ascii_lowercase(), name.clone());
            st.mac = Some((tag.unwrap_or('&'), params));
            out.push(layout("", "", ".macro", &head, 1, b, c).trim_start().to_string());
            return Ok(false);
        }
        if colons == 0 && (Z80.is_mnemonic(&name) || is_directive(&name)) {
            return Err((0, format!("`{name}` in column 1 is a label for zasm: indent it, or add a colon")));
        }
        check_name("label")?;
        head = format!("{name}:");
        op_s = we + colons;
    }

    // Statements, split at `\`.
    let parts = split(b, op_s, c, '\\');
    let mut first = true;
    let mut cpu_first = false;
    let lead = text(b, op_s, skip_ws(b, op_s, c));
    let indent = if head.is_empty() && !lead.is_empty() { lead } else { "\t".to_string() };
    for (ps, pe) in parts {
        let s0 = skip_ws(b, ps, pe);
        if s0 == pe {
            continue;
        }
        let oe = word_end(b, s0, pe);
        if oe == s0 {
            return Err((s0, format!("`{}` is not converted from zasm", b[s0])));
        }
        let op = text(b, s0, oe);
        let r = st.statement(b, &op, oe, pe)?;
        if !first && st.cpu_due {
            return Err((s0, "this statement is converted only at the start of a line".into()));
        }
        cpu_first |= cpu_due(st, out);
        let (h, ws) = if first { (head.clone(), text(b, op_s, s0)) } else { (String::new(), indent.clone()) };
        let comment = if first { c } else { b.len() };
        let line = match r {
            Some(s) => {
                let col = if first { s.col } else { 0 };
                layout(&h, &ws, &s.op, &s.ops, col, b, comment)
            }
            None => layout(&h, "", "", "", 0, b, comment),
        };
        out.push(line);
        first = false;
    }
    if first {
        out.push(layout(&head, "", "", "", 0, b, c));
    }
    Ok(cpu_first)
}

/// `#define NAME value` (zasm's `NAME:: equ value`) as `NAME ?= value`, which `-D` may set, `b[i]` the `#`; `None` for another `#` line.
fn define(b: &[char], i: usize, c: usize) -> Res<Option<String>> {
    let ws = skip_ws(b, i + 1, c);
    let we = word_end(b, ws, c);
    if !text(b, ws, we).eq_ignore_ascii_case("define") {
        return Ok(None);
    }
    let ns = skip_ws(b, we, c);
    let ne = word_end(b, ns, c);
    let name = text(b, ns, ne);
    if !is_name(&name) {
        return Err((ns, "`#define` needs a name: cuasm names hold letters, digits and `_`".into()));
    }
    if Z80.is_register(&name) {
        return Err((ns, format!("`{name}` is a register or condition name in cuasm: rename the constant")));
    }
    if b.get(ne) == Some(&'(') {
        return Err((ne, "a `#define` with arguments is not converted".into()));
    }
    let vs = skip_ws(b, ne, c);
    if vs == c {
        return Err((ne, "a `#define` without a value is not converted".into()));
    }
    let value = one(b, vs, c, "#define")?;
    Ok(Some(layout(&format!("{}{name}", text(b, 0, i)), " ", "?=", &value, 0, b, c)))
}

/// zasm's pseudo-instruction names (without the `.`), which zasm takes as a label in column 1.
fn is_directive(w: &str) -> bool {
    let w = w.to_ascii_lowercase();
    matches!(
        dot(&w),
        "org"
            | "end"
            | "equ"
            | "defb"
            | "db"
            | "defm"
            | "dm"
            | "defw"
            | "dw"
            | "defs"
            | "ds"
            | "if"
            | "elif"
            | "else"
            | "endif"
            | "macro"
            | "endm"
    )
}

#[cfg(test)]
mod tests {
    use super::super::{convert, convert_with};

    fn conv(s: &str) -> String {
        convert("zasm", s).unwrap_or_else(|e| panic!("{e:?}")).text
    }

    fn refused(s: &str) -> String {
        let e = &convert("zasm", s).expect_err("should be refused")[0];
        let at = e.span.expect("a refused line");
        format!("{}:{}: {}", at.line, at.col, e.message)
    }

    #[test]
    fn corpus_lines() {
        let src = [
            "; header",
            "P_LH10:     equ 10H     ; LH-5811 base",
            "KEYSTATREAD:equ 0181H   ; read key status",
            "\torg 0000H",
            "L0000:",
            "\tld a,66H                        ; 400E  3e66         module +0EH",
            "\tcall 0F18AH                     ; 509F  cd8af1",
            "\tld l,(iy+00H)                   ; 410E  fd6e00",
            "\tex af,af'                       ; 629D  08           ';'",
            "\tcp 3BH                          ; 75FB  fe3b         ';'?",
            "\tjr z,$+84                       ; 3FDC  2852",
            "\tdefb \"`@#$%^&()-_{}'?*\"         ; 7A09",
            "\tdefb \"Set source disk\",0DH      ; 5C7C",
            "\tdefw EDRESET_I+8000H",
            "\tld hl,PWR10W-4",
            "\tend",
        ];
        let want = [
            "; header",
            "P_LH10      =   0x10    ; LH-5811 base",
            "KEYSTATREAD =   0x0181  ; read key status",
            "\t.cpu z80",
            "\t.org 0x0000",
            "L0000:",
            "\tld a,0x66                       ; 400E  3e66         module +0EH",
            "\tcall 0xF18A                     ; 509F  cd8af1",
            "\tld l,(iy+0x00)                  ; 410E  fd6e00",
            "\tex af,af'                       ; 629D  08           ';'",
            "\tcp 0x3B                         ; 75FB  fe3b         ';'?",
            "\tjr z,$+84                       ; 3FDC  2852",
            "\t.db  \"`@#$%^&()-_{}'?*\"         ; 7A09",
            "\t.db  \"Set source disk\",0x0D     ; 5C7C",
            "\t.dw  EDRESET_I+0x8000",
            "\tld hl,PWR10W-4",
            "",
        ];
        assert_eq!(conv(&src.join("\n")), want.join("\n") + "\n");
    }

    #[test]
    fn templates() {
        let src = "#target bin\n#include \"PC1600.inc\"\n#code CODE, 0C0C5H\nstart:\n        call CLS ; c\n\
                   hello:  defm \"Hello\"\n        defb 0\n";
        let want = ".cpu z80\n.include \"PC1600.inc\"\n.org 0xC0C5\nstart:\n        call CLS ; c\n\
                    hello:  .db  \"Hello\"\n        .db  0\n";
        assert_eq!(conv(src), want);
        let src = "#target rom\n#code ROM, 4000H, 4000H\nMODID:  defb 43H,16H\nTOKTAB: defs 39H,00H\n\tdefs 3\n";
        let want = ".cpu z80\n.bank ROM, base=0x4000, size=0x4000\nMODID:  .db  0x43,0x16\nTOKTAB: .ds  0x39, 0x00\n\t.ds  3\n";
        assert_eq!(conv(src), want);
        assert_eq!(
            conv("#target bin\n#code C, 0, 100H\n\tdefs 3\n\torg 10H\n"),
            ".cpu z80\n.bank C, base=0, size=0x100, fill=0x00\n\t.ds  3, 0x00\n\t.ds 0x10 - $, 0x00\n"
        );
    }

    #[test]
    fn statements_and_labels() {
        assert_eq!(
            conv("\torg 0\nstart ld (hl),'E' \\ inc hl ; c\n"),
            "\t.cpu z80\n\t.org 0\nstart: ld (hl),'E'         ; c\n\tinc hl\n"
        );
        assert_eq!(conv("\torg 0\nX:: nop\n"), "\t.cpu z80\n\t.org 0\nX: nop\n");
        assert_eq!(conv("N defl 3\nK = N*2\n"), "N =    3\nK = N*2\n");
    }

    #[test]
    fn data() {
        assert_eq!(conv("\tdb 1234H, $ABCD, 0FFH, $12\n"), "\t.db 0x12, 0x34, 0xAB, 0xCD, 0xFF, 0x12\n");
        assert_eq!(conv("\tdb \"AB\"+80H, 'C'+1, \"'\", '''\n"), "\t.db \"A\", 'B'+0x80, 'C'+1, '\\'', '\\''\n");
        assert_eq!(conv("\tdefm 'say \"hi\"\\'\n"), "\t.db  \"say \\\"hi\\\"\\\\\"\n");
        assert_eq!(conv("\t.asciz \"OK\"\n"), "\t.db    \"OK\", 0\n");
    }

    #[test]
    fn expressions() {
        assert_eq!(
            conv("\tdw &1F, %101, 101B, 0b11, 12d, 0x1f, <(X), >(X), lo(X), .\n"),
            "\t.dw 0x1F, 0b101, 0b101, 0b11, 12, 0x1f, lo(X), hi(X), lo(X), $\n"
        );
        assert_eq!(conv("\tif (X and 1) = 0 && Y <> 2\n\tendif\n"), "\t.if (X & 1) == 0 && Y != 2\n\t.endif\n");
        assert_eq!(conv("\tdw a+b*c, (a+b)&c, a<<(2+1), a-b-c\n"), "\t.dw a+b*c, (a+b)&c, a<<(2+1), a-b-c\n");
    }

    #[test]
    fn zilog_spellings() {
        assert_eq!(
            conv("\tsub a,b\n\tcp a\n\tex hl,de\n\trst 1\n\trst 18H\n\tadd a,b\n"),
            "\tsub b\n\tcp a\n\tex de,hl\n\trst 0x08\n\trst 0x18\n\tadd a,b\n"
        );
    }

    #[test]
    fn macros_and_end() {
        let src = "PUT macro &r, v\n\tld &r,v\n\tendm\n\tPUT a, 1\n\tend\nnot assembled\n; c\n";
        let want = ".macro PUT r, v\n\tld r,v\n\t.endm\n\tPUT a, 1\n\n;not assembled\n; c\n";
        assert_eq!(conv(src), want);
    }

    #[test]
    fn macros_of_an_include() {
        // zasm's form or cuasm's (the include already converted), also in an include of the include.
        let zasm_inc = "BEEP MACRO\n\tld a,1\n\tENDM\nSHOW: macro &T ; c\n\tld de,&T\n\tendm\n";
        let cuasm_inc = ".macro BEEP\n\tld a,1\n\t.endm\n\t.macro  SHOW T\n\tld de,T\n\t.endm\n";
        let src = "#include \"mac.asm\"\n\torg 0\n\tBEEP\nx:\tshow 0C000H ; c\n";
        let want = ".include \"mac.asm\"\n\t.cpu z80\n\t.org 0\n\tBEEP\nx:\tSHOW 0xC000 ; c\n";
        for inc in [zasm_inc, cuasm_inc] {
            let read = |f: &str| (f == "mac.asm").then(|| inc.to_string());
            assert_eq!(convert_with("zasm", src, &read).unwrap().text, want);
            let nested = |f: &str| match f {
                "mac.asm" => Some("#include \"deep.asm\"\n".to_string()),
                "deep.asm" => Some(inc.to_string()),
                _ => None,
            };
            assert_eq!(convert_with("zasm", src, &nested).unwrap().text, want);
        }
        // A readable include without the macro: a plain refusal.
        let e = convert_with("zasm", src, &|_| Some("X equ 1\n".into())).unwrap_err();
        assert_eq!(e[0].message, "`BEEP` is not a z80 instruction");
    }

    #[test]
    fn far_calls() {
        // A far-call macro of an include (zasm's PC1600.inc, or cuasm's banked constant): its call → `farcall`.
        let zasm_inc = "B3RDSK  macro   ; [B3] RAM disk\n\trst 20H\n\tdefb 03H\n\tdefw 4008H\n\tendm\n";
        let cuasm_inc = "B3RDSK = 0x4008 @ 3\n";
        let src = "#include \"PC1600.inc\"\n\torg 0\n\tB3RDSK ; c\nx:\tb3rdsk\n";
        let want = ".include \"PC1600.inc\"\n\t.cpu z80\n\t.org 0\n\tfarcall B3RDSK ; c\nx:\tfarcall B3RDSK\n";
        for inc in [zasm_inc, cuasm_inc] {
            let read = |f: &str| (f == "PC1600.inc").then(|| inc.to_string());
            assert_eq!(convert_with("zasm", src, &read).unwrap().text, want);
        }
        // Without the include, the name is unknown.
        assert!(
            refused(src).ends_with("(or a macro of PC1600.inc, which the converter could not read beside the source)")
        );
        // The include itself: each far-call macro becomes a banked constant, the generic `farcall` before the first.
        let got = conv(&format!("; head\n{zasm_inc}X       equ 1\n"));
        assert!(got.starts_with("; head\n\t.macro  farcall target\n"), "{got}");
        assert!(got.ends_with(".endm\n\nB3RDSK  =   0x4008 @ 0x03 ; [B3] RAM disk\nX       =   1\n"), "{got}");
        // A macro of another shape stays a macro.
        assert!(conv("MM macro\n\trst 20H\n\tdefb 3, 4\n\tendm\n").starts_with(".macro MM\n"));
    }

    #[test]
    fn cpu_takes_an_empty_line() {
        assert_eq!(conv("; c\n\nX equ 1\n\torg 0\n\tnop\n"), "; c\n\t.cpu z80\nX =   1\n\t.org 0\n\tnop\n");
        assert_eq!(conv("\n\tif X\n\torg 0\n\tendif\n"), "\n\t.if X\n\t.cpu z80\n\t.org 0\n\t.endif\n");
    }

    #[test]
    fn refusals() {
        assert_eq!(
            refused("\tdw a+b&c"),
            "1:8: zasm and cuasm (as C) group `+` and `&` differently: add parentheses in the zasm source first"
        );
        assert_eq!(
            refused("\tdw a<<b*c").split(':').nth(2).unwrap().trim(),
            "zasm and cuasm (as C) group `<<` and `*` differently"
        );
        assert_eq!(refused("\tld a,min(1,2)"), "1:7: zasm's `min()` is not converted");
        assert_eq!(refused("#data D, 0"), "1:1: zasm's `#data` is not converted");
        assert_eq!(refused("\tfoo 1"), "1:2: `foo` is not a z80 instruction");
        assert_eq!(refused("ret\n"), "1:1: `ret` in column 1 is a label for zasm: indent it, or add a colon");
        assert_eq!(refused("p: nop"), "1:1: `p` is a register or condition name in cuasm: rename the label");
        assert_eq!(
            refused("\tdb 1234H+1"),
            "1:10: zasm reads `1234H` in `defb` as hex bytes, and nothing may follow them"
        );
        assert_eq!(refused("\tld a,x?1:2"), "1:8: zasm's `?:` is not converted");
        assert_eq!(
            refused("#code A, 0\n#code B, 0"),
            "2:1: a second code segment is not converted (cuasm writes each `.bank` to a file of its own)"
        );
        assert_eq!(
            refused(
                "#if 1
#code A, 0
#endif
#code B, 0"
            ),
            "4:1: a second code segment is not converted (cuasm writes each `.bank` to a file of its own)"
        );
        assert_eq!(refused("#define X"), "1:10: a `#define` without a value is not converted");
        assert_eq!(refused("#define F(a) a"), "1:10: a `#define` with arguments is not converted");
        assert_eq!(
            refused("#code M.BIN, 0, 100H"),
            "1:7: `M.BIN` is not converted as a bank name: cuasm names hold letters, digits and `_`"
        );
    }

    /// As the Zasm online assembler's PC-1600 programs write a header that a switch takes away.
    #[test]
    fn define_and_code_per_branch() {
        let src = concat!(
            "#target bin\n#define START $80C5 ; s\n#define HEADER 1\n#if HEADER = 1\n#code M.BIN,START-16\n",
            "\tdefb $FF\n#else\n#code M.BIN,START\n#endif\n\tret\n\torg START+10H\n",
        );
        assert_eq!(
            conv(src),
            concat!(
                ".cpu z80\nSTART ?= 0x80C5     ; s\nHEADER ?= 1\n.if HEADER == 1\n.org START-16\n\t.db  0xFF\n",
                ".else\n.org START\n.endif\n\tret\n\t.ds (START+0x10) - $, 0x00\n",
            )
        );
    }
}
