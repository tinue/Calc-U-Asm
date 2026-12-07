//! TASM 3.2 with its `-5801` table → cuasm (PLAN §8.2, decision 17).
//!
//! The subset converted is what Jeff Birt's CE-158 and PC-1500 sources use, read the way TASM reads them:
//!
//! - **Preprocessor.** `#INCLUDE file` becomes `.include "file"`. A `#DEFINE NAME` without a body is a flag: it
//!   becomes `NAME ?= 1`, and a flag the file tests (`#IFDEF`, `#IFNDEF`) but never defines becomes `NAME ?= 0`, at
//!   its commented-out `;#DEFINE NAME` if there is one, else above its first test; `#IFDEF X` / `#IFNDEF X` become
//!   `.if X` / `.if !X`, so `-D X=0` or `-D X=1` picks every variant. `#IF e`, `#ELSE`, `#ENDIF` become `.if e`,
//!   `.else`, `.endif`.
//! - **Defines with a body** (continued by `#DEFCONT`): one made of statements (`#define F(a) .BYTE a`,
//!   `#define G LDI A,1 \ STA (X)`) becomes `.macro F a` with one body line per statement and `.endm`, a call `F(x)`
//!   becomes `F x`; one made of an expression (`#define HB(n) (n >> 8)`) or of a single word (`#define EQU .EQU`)
//!   is replaced, as TASM does, by its text wherever it is used, so its text appears inlined. Defines are also read
//!   from the files the source includes, when the caller can read them. In a macro body, `#if C` … `#endif` that
//!   holds only `.ECHO` lines and `!…` (a deliberate error) becomes `.assert !(C), M`, M being the message argument.
//! - **Statements.** `a \ b \ c` (also a line ending in `\`) gives one statement per line, the label on the first;
//!   `$` is the address of each statement in TASM as in cuasm. A name in column 1 is a label (the colon is
//!   optional in TASM and added here). `.ORG` (with `.cpu lh5801` before the first one), `.BYTE`, `.WORD`, `.TEXT`
//!   (TASM's escapes), `.FILL n[,v]` (TASM fills with 0xFF), `EQU`/`.EQU`/`=` become cuasm's directives; `.END`
//!   ends the source (what follows becomes comments); `.MSFIRST` and `.LSFIRST` choose the byte order of `.WORD`
//!   (LH5801 words are big-endian, so a `.WORD` after `.LSFIRST`, TASM's default, becomes `.db lo(x), hi(x)`);
//!   `.CODE` is dropped; `.EXPORT` becomes a comment (cuasm writes no `.exp` file: the other bank's include of one
//!   is converted like any TASM file).
//! - **Instructions** are the lh5801 table's, written by TASM as Sharp writes them: `VEJ (C4)` becomes `vej 0xC4`;
//!   around a value that is not a memory operand of the instruction, parentheses only group (`SJP (X - 1)`,
//!   `VMJ ($54)`, `LDI S,(STACK + 4)`) and are dropped; TASM ignores the text after an operand and a space
//!   (`BZR L1 $CEC6`), which moves into the comment, with a warning.
//! - **Expressions.** `$hex`, `hexH`, `%bin`, `binB`, `@oct`, `octO`, decimal, `'c'`; `=` as a comparison is `==`.
//!   An unparenthesised chain whose operators C (and cuasm) would group otherwise than left to right
//!   (`a + b * c`) is refused: add the parentheses in the TASM source first.
//!
//! Everything else is refused with its place. One TASM line may give several cuasm lines, so line numbers move.

use std::collections::{HashMap, HashSet};

use super::{Conversion, Line};
use crate::Diagnostic;
use crate::cpu::lh5801::{OPS, REGISTERS, Shape};

/// A refusal: the column (0-based, in characters) and the message.
type Res<T> = Result<T, (usize, String)>;

/// How deep includes and define expansions go.
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// No body: a flag for `#IFDEF`.
    Flag,
    /// No parameters, one word: replaced by its text.
    Text,
    /// Parameters and an expression: replaced by its text.
    Expr,
    /// Statements: a cuasm macro.
    Stmt,
}

#[derive(Clone, Debug)]
struct Define {
    params: Option<Vec<String>>,
    /// The body, comments removed, `#DEFCONT` lines appended.
    body: String,
    kind: Kind,
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The index of the comment's `;`, outside strings and character literals (TASM's `\` escapes in strings).
fn comment_at(b: &[char]) -> usize {
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            ';' => return i,
            '"' => i = skip_string(b, i),
            '\'' => i = skip_char(b, i),
            _ => i += 1,
        }
    }
    b.len()
}

/// The index after the string that starts at `i`.
fn skip_string(b: &[char], mut i: usize) -> usize {
    i += 1;
    while i < b.len() {
        match b[i] {
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// The index after the character literal at `i` (`'c'`, `'\r'`); a lone `'` is skipped alone.
fn skip_char(b: &[char], i: usize) -> usize {
    match (b.get(i + 1), b.get(i + 2), b.get(i + 3)) {
        (Some('\\'), Some(_), Some('\'')) => i + 4,
        (Some(_), Some('\''), _) => i + 3,
        _ => i + 1,
    }
}

/// `[s, e)` split at the statement separator `\` outside strings; empty parts are dropped.
fn split_statements(b: &[char], s: usize, e: usize) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let (mut start, mut i) = (s, s);
    while i < e {
        match b[i] {
            '"' => i = skip_string(b, i).min(e),
            '\'' => i = skip_char(b, i).min(e),
            '\\' => {
                parts.push((start, i));
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    parts.push((start, e));
    parts.retain(|&(s, e)| b[s..e].iter().any(|c| !c.is_whitespace()));
    parts
}

/// `[s, e)` split at commas outside parentheses, strings and character literals.
fn split_commas(b: &[char], s: usize, e: usize) -> Vec<(usize, usize)> {
    let mut items = Vec::new();
    let (mut start, mut i, mut depth) = (s, s, 0i32);
    while i < e {
        match b[i] {
            '"' => {
                i = skip_string(b, i).min(e);
                continue;
            }
            '\'' => {
                i = skip_char(b, i).min(e);
                continue;
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                items.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    items.push((start, e));
    items
}

fn trim(b: &[char], mut s: usize, mut e: usize) -> (usize, usize) {
    while s < e && b[s].is_whitespace() {
        s += 1;
    }
    while e > s && b[e - 1].is_whitespace() {
        e -= 1;
    }
    (s, e)
}

fn text(b: &[char], s: usize, e: usize) -> String {
    b[s..e].iter().collect()
}

/// Whether `[s, e)` is one parenthesised group: `(` … the `)` that closes it.
fn one_group(b: &[char], s: usize, e: usize) -> bool {
    if e < s + 2 || b[s] != '(' || b[e - 1] != ')' {
        return false;
    }
    let mut depth = 0;
    let mut i = s;
    while i < e {
        match b[i] {
            '"' => {
                i = skip_string(b, i);
                continue;
            }
            '\'' => {
                i = skip_char(b, i);
                continue;
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i != e - 1 {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    depth == 0
}

/// Replaces whole names outside strings; `f` gives the replacement of a name, or `None` to keep it.
fn replace_names(s: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '"' || c == '\'' {
            let e = if c == '"' { skip_string(&b, i) } else { skip_char(&b, i) };
            out.extend(&b[i..e]);
            i = e;
        } else if is_ident_start(c) && (i == 0 || !(is_ident(b[i - 1]) || matches!(b[i - 1], '$' | '.'))) {
            let mut e = i;
            while e < b.len() && is_ident(b[e]) {
                e += 1;
            }
            let w = text(&b, i, e);
            out.push_str(&f(&w).unwrap_or(w));
            i = e;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// One TASM escape after `\` at `b[*i]`; `None` for one TASM does not know.
fn escape(b: &[char], i: &mut usize) -> Option<u32> {
    let c = *b.get(*i)?;
    *i += 1;
    Some(match c {
        'n' => 10,
        'r' => 13,
        't' => 9,
        'b' => 8,
        'f' => 12,
        '\\' | '"' | '\'' => c as u32,
        '0'..='7' => {
            let mut v = c.to_digit(8)?;
            let mut n = 1;
            while n < 3 && matches!(b.get(*i), Some('0'..='7')) {
                v = v * 8 + b[*i].to_digit(8)?;
                *i += 1;
                n += 1;
            }
            v & 0xFF
        }
        _ => return None,
    })
}

/// A TASM string at `b[s] == '"'`: its bytes and the index after it.
fn string_at(b: &[char], s: usize) -> Res<(Vec<u32>, usize)> {
    let mut i = s + 1;
    let mut bytes = Vec::new();
    loop {
        let Some(&c) = b.get(i) else {
            return Err((s, "the string is not closed".into()));
        };
        i += 1;
        match c {
            '"' => return Ok((bytes, i)),
            '\\' => match escape(b, &mut i) {
                Some(v) => bytes.push(v),
                None => return Err((i - 1, "TASM's escape here is not converted".into())),
            },
            c if c.is_ascii() => bytes.push(c as u32),
            c => return Err((i - 1, format!("`{c}` is not ASCII: TASM's byte for it is not known"))),
        }
    }
}

fn char_lit(v: u32) -> String {
    match v {
        0 => "'\\0'".into(),
        9 => "'\\t'".into(),
        10 => "'\\n'".into(),
        13 => "'\\r'".into(),
        39 => "'\\''".into(),
        92 => "'\\\\'".into(),
        0x20..=0x7E => format!("'{}'", char::from_u32(v).unwrap()),
        _ => format!("0x{v:02X}"),
    }
}

fn string_lit(bytes: &[u32]) -> String {
    let mut s = String::from("\"");
    for &v in bytes {
        match v {
            0 => s.push_str("\\0"),
            9 => s.push_str("\\t"),
            10 => s.push_str("\\n"),
            13 => s.push_str("\\r"),
            34 => s.push_str("\\\""),
            92 => s.push_str("\\\\"),
            0x20..=0x7E => s.push(char::from_u32(v).unwrap()),
            _ => s.push_str(&format!("\\x{v:02X}")),
        }
    }
    s.push('"');
    s
}

/// cuasm's (C's) rank of a binary operator: higher binds tighter.
fn rank(op: &str) -> u8 {
    match op {
        "*" | "/" | "%" => 10,
        "+" | "-" => 9,
        "<<" | ">>" => 8,
        "<" | "<=" | ">" | ">=" => 7,
        "==" | "!=" => 6,
        "&" => 5,
        "^" => 4,
        "|" => 3,
        "&&" => 2,
        _ => 1,
    }
}

/// The converter of one TASM expression, text in, text out, whitespace kept.
struct Ex<'a> {
    b: &'a [char],
    i: usize,
    /// The column of `b[0]` in the line, or `None` when `b` is expanded text (errors then point at `at0`).
    at: Option<usize>,
    at0: usize,
    out: String,
}

impl<'a> Ex<'a> {
    fn err<T>(&self, i: usize, msg: impl Into<String>) -> Res<T> {
        Err((self.at.map_or(self.at0, |a| a + i), msg.into()))
    }

    fn peek(&self) -> Option<char> {
        self.b.get(self.i).copied()
    }

    fn ws(&mut self) {
        while let Some(c) = self.peek().filter(|c| c.is_whitespace()) {
            self.out.push(c);
            self.i += 1;
        }
    }

    /// The whole slice as one expression; text that follows the expression after a space is returned apart (TASM
    /// ignores it).
    fn all(mut self) -> Res<(String, Option<String>)> {
        self.expr()?;
        let before = self.i;
        self.ws();
        if self.i < self.b.len() {
            if self.i == before {
                let c = self.b[self.i];
                return self.err(self.i, format!("`{c}` is not converted from TASM here"));
            }
            let rest = text(self.b, self.i, self.b.len());
            return Ok((self.out.trim().to_string(), Some(rest.trim().to_string())));
        }
        Ok((self.out.trim().to_string(), None))
    }

    fn binary_op(&self) -> Option<(&'static str, usize)> {
        let two = (self.peek(), self.b.get(self.i + 1).copied());
        Some(match two {
            (Some('<'), Some('<')) => ("<<", 2),
            (Some('>'), Some('>')) => (">>", 2),
            (Some('<'), Some('=')) => ("<=", 2),
            (Some('>'), Some('=')) => (">=", 2),
            (Some('='), Some('=')) => ("==", 2),
            (Some('!'), Some('=')) => ("!=", 2),
            (Some('&'), Some('&')) => ("&&", 2),
            (Some('|'), Some('|')) => ("||", 2),
            (Some('='), _) => ("==", 1),
            (Some('<'), _) => ("<", 1),
            (Some('>'), _) => (">", 1),
            (Some('+'), _) => ("+", 1),
            (Some('-'), _) => ("-", 1),
            (Some('*'), _) => ("*", 1),
            (Some('/'), _) => ("/", 1),
            (Some('%'), _) => ("%", 1),
            (Some('&'), _) => ("&", 1),
            (Some('|'), _) => ("|", 1),
            (Some('^'), _) => ("^", 1),
            _ => return None,
        })
    }

    fn expr(&mut self) -> Res<()> {
        let mut last: Option<&str> = None;
        self.term()?;
        loop {
            let (i0, n0) = (self.i, self.out.len());
            self.ws();
            let Some((op, len)) = self.binary_op() else {
                self.i = i0;
                self.out.truncate(n0);
                return Ok(());
            };
            if let Some(prev) = last
                && rank(op) > rank(prev)
            {
                return self.err(
                    self.i,
                    format!(
                        "TASM reads `a {prev} b {op} c` left to right, C and cuasm as `a {prev} (b {op} c)`: \
                         add parentheses in the TASM source first"
                    ),
                );
            }
            last = Some(op);
            self.out.push_str(op);
            self.i += len;
            self.term()?;
        }
    }

    fn term(&mut self) -> Res<()> {
        self.ws();
        let Some(c) = self.peek() else {
            return self.err(self.i, "an operand is missing");
        };
        let start = self.i;
        let next = self.b.get(self.i + 1).copied();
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
            }
            '-' | '+' | '~' | '!' => {
                self.out.push(c);
                self.i += 1;
                self.term()?;
            }
            '$' if next.is_some_and(|d| d.is_ascii_hexdigit()) => {
                self.i += 1;
                let s = self.i;
                while self.peek().is_some_and(|d| d.is_ascii_hexdigit()) {
                    self.i += 1;
                }
                self.out.push_str(&format!("0x{}", text(self.b, s, self.i)));
            }
            '$' if next.is_some_and(|d| is_ident_start(d) && !d.is_ascii_hexdigit()) => {
                // TASM reads `$NAME` as NAME (PC-1500 A03 listing, `BCR $TXFR_RSV_TXT_3`).
                self.i += 1;
                return self.term();
            }
            '$' | '*' => {
                self.out.push('$');
                self.i += 1;
            }
            '%' if matches!(next, Some('0' | '1')) => {
                self.i += 1;
                let s = self.i;
                while matches!(self.peek(), Some('0' | '1')) {
                    self.i += 1;
                }
                self.out.push_str(&format!("0b{}", text(self.b, s, self.i)));
            }
            '@' if next.is_some_and(|d| d.is_digit(8)) => {
                self.i += 1;
                let s = self.i;
                while self.peek().is_some_and(|d| d.is_digit(8)) {
                    self.i += 1;
                }
                let v = u64::from_str_radix(&text(self.b, s, self.i), 8).map_err(|_| (s, "too large".to_string()))?;
                self.out.push_str(&v.to_string());
            }
            '0'..='9' => {
                while self.peek().is_some_and(|d| d.is_ascii_alphanumeric()) {
                    self.i += 1;
                }
                let w = text(self.b, start, self.i);
                match number(&w) {
                    Some(v) => self.out.push_str(&v),
                    None => return self.err(start, format!("`{w}` is not a TASM number")),
                }
            }
            '\'' => {
                let mut i = self.i + 1;
                let v = match self.b.get(i) {
                    Some('\\') => {
                        i += 1;
                        escape(self.b, &mut i)
                    }
                    Some(&ch) if ch.is_ascii() && ch != '\'' => {
                        i += 1;
                        Some(ch as u32)
                    }
                    _ => None,
                };
                match (v, self.b.get(i)) {
                    (Some(v), Some('\'')) => {
                        self.out.push_str(&char_lit(v));
                        self.i = i + 1;
                    }
                    _ => return self.err(start, "this character constant is not converted"),
                }
            }
            c if is_ident_start(c) => {
                while self.peek().is_some_and(is_ident) {
                    self.i += 1;
                }
                let w = text(self.b, start, self.i);
                if self.peek() == Some('(') {
                    return self.err(start, format!("`{w}(…)` is not a define this converter knows"));
                }
                self.out.push_str(&w);
            }
            _ => return self.err(start, format!("`{c}` is not converted from TASM here")),
        }
        Ok(())
    }
}

/// A TASM number that starts with a digit, in cuasm's form.
fn number(w: &str) -> Option<String> {
    let last = w.chars().last()?.to_ascii_uppercase();
    if !w.chars().all(|c| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_hexdigit()) {
        // Hex digits without a suffix: TASM gave `0A` and `0C` their hex values (CE-158 binaries); where a suffix
        // reading differs (`0B`, `12D`), it is refused.
        return (!matches!(last, 'B' | 'D')).then(|| format!("0x{w}"));
    }
    let (body, radix) = match w.chars().last()?.to_ascii_uppercase() {
        'H' => (&w[..w.len() - 1], 16),
        'B' if w[..w.len() - 1].chars().all(|c| c == '0' || c == '1') => (&w[..w.len() - 1], 2),
        'O' | 'Q' => (&w[..w.len() - 1], 8),
        'D' => (&w[..w.len() - 1], 10),
        _ => (w, 10),
    };
    let v = u64::from_str_radix(body, radix).ok()?;
    Some(match radix {
        16 => format!("0x{body}"),
        2 => format!("0b{body}"),
        _ => v.to_string(),
    })
}

/// A byte value as TASM writes it, its low byte: `lo(…)` around an expression that can go below 0 (`-`, `~`).
/// Other values out of range stay errors in cuasm.
fn low_byte(v: String) -> String {
    let b: Vec<char> = v.chars().collect();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            '\'' => i = skip_char(&b, i),
            '-' | '~' => return format!("lo({v})"),
            _ => i += 1,
        }
    }
    v
}

/// One converted statement.
struct Stmt {
    /// A remark for the line.
    warning: Option<String>,
    label: Option<String>,
    /// The directive or mnemonic, or `NAME =` text for a constant; empty for a label alone.
    op: String,
    args: String,
    /// Text TASM ignores, kept as a comment.
    ignored: Option<String>,
}

impl Stmt {
    fn new(op: impl Into<String>, args: impl Into<String>) -> Stmt {
        Stmt { warning: None, label: None, op: op.into(), args: args.into(), ignored: None }
    }

    fn warned(mut self, w: String) -> Stmt {
        self.warning = Some(w);
        self
    }
}

#[derive(Default)]
struct State {
    defines: HashMap<String, Define>,
    /// Flags defined (in this file or its includes).
    flags: HashSet<String>,
    msfirst: bool,
    cpu: bool,
    /// The first `.ORG` was converted (to `.org`); the later ones become phases.
    org: bool,
    /// A `.phase` is open.
    phase: bool,
    /// Conditions open.
    depth: usize,
    /// Per open condition: whether a phase was open at its start, and at the end of its first branch.
    phases: Vec<(bool, Option<bool>)>,
    mnemonics: HashSet<&'static str>,
}

/// An operand of an instruction.
enum Opd {
    Reg(&'static str),
    Mem(&'static str),
    Me1(&'static str),
    /// `( … )` around a value, the inner bounds.
    Paren(usize, usize),
    /// `#( … )`, the inner bounds.
    Hash(usize, usize),
    Plain(usize, usize),
}

fn register(w: &str) -> Option<&'static str> {
    REGISTERS.iter().copied().find(|r| r.eq_ignore_ascii_case(w))
}

impl State {
    fn new() -> State {
        State { mnemonics: OPS.iter().map(|o| o.mnem).collect(), ..Default::default() }
    }

    fn is_mnemonic(&self, w: &str) -> bool {
        self.mnemonics.contains(w.to_ascii_lowercase().as_str())
    }

    /// Parses `#define …` (the text after the keyword, comments removed and `#DEFCONT`s appended).
    fn parse_define(&self, s: &str) -> Result<(String, Define), String> {
        let b: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < b.len() && b[i].is_whitespace() {
            i += 1;
        }
        let ns = i;
        while i < b.len() && is_ident(b[i]) {
            i += 1;
        }
        if i == ns || !is_ident_start(b[ns]) {
            return Err("`#DEFINE` needs a name".into());
        }
        let name = text(&b, ns, i);
        let mut params = None;
        if b.get(i) == Some(&'(') {
            let close = b[i..].iter().position(|&c| c == ')').ok_or("`)` is missing after the parameters")?;
            let list = text(&b, i + 1, i + close);
            let ps: Vec<String> = list.split(',').map(|p| p.trim().to_string()).collect();
            if ps.iter().any(|p| p.is_empty() || !p.chars().all(is_ident) || !p.starts_with(is_ident_start)) {
                return Err(format!("`{name}`'s parameters are not converted"));
            }
            params = Some(ps);
            i += close + 1;
        }
        let body = text(&b, i, b.len()).trim().to_string();
        let bb: Vec<char> = body.chars().collect();
        let first: String = bb.iter().take_while(|c| !c.is_whitespace() && **c != '\\').collect();
        let statements = split_statements(&bb, 0, bb.len()).len() > 1
            || body.starts_with('#')
            || self.is_mnemonic(&first)
            || (first.starts_with('.') && first.len() < body.len());
        let kind = if body.is_empty() {
            if params.is_some() {
                return Err(format!("`{name}` has parameters and no body"));
            }
            Kind::Flag
        } else if statements {
            Kind::Stmt
        } else if params.is_some() {
            Kind::Expr
        } else if !body.contains(char::is_whitespace) {
            Kind::Text
        } else {
            return Err(format!("`{name}`'s body is not converted: neither statements nor one word"));
        };
        Ok((name, Define { params, body, kind }))
    }

    fn add_define(&mut self, name: String, d: Define) {
        if d.kind == Kind::Flag {
            self.flags.insert(name.clone());
        }
        self.defines.insert(name, d);
    }

    /// Reads the defines, flags and byte order of an included file (and of what it includes).
    fn scan_include(&mut self, src: &str, read: &dyn Fn(&str) -> Option<String>, depth: usize) {
        let lines: Vec<&str> = src.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
        let mut k = 0;
        while k < lines.len() {
            let b: Vec<char> = lines[k].chars().collect();
            let code = text(&b, 0, comment_at(&b));
            let t = code.trim();
            let word = t.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
            k += 1;
            match word.as_str() {
                "#DEFINE" => {
                    let mut body = t[7..].to_string();
                    while k < lines.len() && defcont(lines[k]).is_some() {
                        body.push_str(&defcont(lines[k]).unwrap());
                        k += 1;
                    }
                    if let Ok((name, d)) = self.parse_define(&body) {
                        self.add_define(name, d);
                    }
                }
                "#INCLUDE" if depth < MAX_DEPTH => {
                    if let Some(f) = include_name(&t[8..])
                        && let Some(s) = read(&f)
                    {
                        self.scan_include(&s, read, depth + 1);
                    }
                }
                ".MSFIRST" => self.msfirst = true,
                ".LSFIRST" => self.msfirst = false,
                _ => {}
            }
        }
    }

    /// Replaces the text and expression defines in `s`, as TASM does, until none is left.
    fn expand(&self, s: &str) -> Result<String, String> {
        let mut cur = s.to_string();
        for _ in 0..MAX_DEPTH {
            let mut changed = false;
            let mut err = None;
            let b: Vec<char> = cur.chars().collect();
            let mut out = String::new();
            let mut i = 0;
            while i < b.len() {
                let c = b[i];
                if c == '"' || c == '\'' {
                    let e = if c == '"' { skip_string(&b, i) } else { skip_char(&b, i) };
                    out.extend(&b[i..e]);
                    i = e;
                    continue;
                }
                if !(is_ident_start(c) && (i == 0 || !(is_ident(b[i - 1]) || matches!(b[i - 1], '$' | '.')))) {
                    out.push(c);
                    i += 1;
                    continue;
                }
                let mut e = i;
                while e < b.len() && is_ident(b[e]) {
                    e += 1;
                }
                let w = text(&b, i, e);
                match self.defines.get(&w) {
                    Some(d) if d.kind == Kind::Text => {
                        out.push_str(&d.body);
                        changed = true;
                        i = e;
                    }
                    Some(d) if d.kind == Kind::Expr && b.get(e) == Some(&'(') => {
                        let params = d.params.as_ref().unwrap();
                        let Some(close) = matching(&b, e) else {
                            err = Some(format!("`{w}(` is not closed"));
                            break;
                        };
                        let args: Vec<String> = split_commas(&b, e + 1, close)
                            .iter()
                            .map(|&(s, e)| text(&b, s, e).trim().to_string())
                            .collect();
                        if args.len() != params.len() {
                            err = Some(format!("`{w}` takes {} arguments", params.len()));
                            break;
                        }
                        out.push_str(&substitute(&d.body, params, &args));
                        changed = true;
                        i = close + 1;
                    }
                    _ => {
                        out.push_str(&w);
                        i = e;
                    }
                }
            }
            if let Some(e) = err {
                return Err(e);
            }
            if !changed {
                return Ok(cur);
            }
            cur = out;
        }
        Err("the defines expand more than 32 levels deep".into())
    }

    /// One expression `[s, e)` of `b`; `at` is `b`'s column in the line, `None` when `b` is expanded text (errors
    /// then point at `at0`).
    fn expr(&self, b: &[char], s: usize, e: usize, at: Option<usize>, at0: usize) -> Res<(String, Option<String>)> {
        let (s, e) = trim(b, s, e);
        if s == e {
            return Err((at.map_or(at0, |a| a + s), "a value is missing".into()));
        }
        Ex { b: &b[s..e], i: 0, at: at.map(|a| a + s), at0, out: String::new() }.all()
    }

    /// One statement: `raw` is its text, `col` the column of `raw[0]` in the line, `label_ok` whether a name in
    /// column 1 is a label.
    fn statement(&mut self, raw: &[char], col: usize, label_ok: bool, ln: &mut Line) -> Res<Vec<Stmt>> {
        let (s0, e0) = trim(raw, 0, raw.len());
        // The label: a name in column 1 (with or without a colon), or any name with a colon.
        let mut label = None;
        let mut i = s0;
        let mut w = i;
        while w < e0 && is_ident(raw[w]) {
            w += 1;
        }
        let at_col1 = label_ok && s0 == 0 && col == 0;
        let word0 = text(raw, i, w);
        let is_call = self.defines.get(&word0).is_some_and(|d| d.kind == Kind::Stmt) && raw.get(w) != Some(&':');
        if at_col1 && w > i && w < e0 && !raw[w].is_whitespace() && !matches!(raw[w], ':' | '=' | '(') {
            // A TASM name with a character cuasm's names cannot hold (`BCMD_POKE#`).
            let mut k = w;
            while k < e0 && !raw[k].is_whitespace() && raw[k] != ':' {
                k += 1;
            }
            let name = text(raw, i, k);
            ln.warn(col, format!("`{name}` cannot be a cuasm name: the line becomes a comment"));
            return Ok(vec![Stmt::new(";", text(raw, s0, e0))]);
        }
        if w > i && is_ident_start(raw[i]) && !is_call && (raw.get(w) == Some(&':') || at_col1) {
            label = Some(text(raw, i, w));
            i = if raw.get(w) == Some(&':') { w + 1 } else { w };
        }
        let rest_text = text(raw, i, e0);
        let rest_trim = rest_text.trim_start();
        let rs = i + (rest_text.len() - rest_trim.len());
        if rest_trim.is_empty() {
            return Ok(vec![Stmt { warning: None, label, op: String::new(), args: String::new(), ignored: None }]);
        }
        // Constants: `NAME = e`, `NAME EQU e`, `NAME .EQU e` (after a text define such as `EQU` → `.EQU`).
        let expanded_op = self.expand(rest_trim).map_err(|m| (col + rs, m))?;
        let eb: Vec<char> = expanded_op.chars().collect();
        let mut ow = 0;
        while ow < eb.len() && (is_ident(eb[ow]) || (ow == 0 && eb[0] == '.')) {
            ow += 1;
        }
        let op_word = text(&eb, 0, ow);
        let upper = op_word.to_ascii_uppercase();
        let same = expanded_op == rest_trim;
        let at = |k: usize| if same { Some(col + rs + k) } else { None };
        let at0 = col + rs;
        let is_equ = (eb.first() == Some(&'=') && eb.get(1) != Some(&'=')) || upper == "EQU" || upper == ".EQU";
        if is_equ {
            let Some(name) = label else {
                return Err((at0, "a constant needs a name in column 1".into()));
            };
            let vs = if eb[0] == '=' { 1 } else { ow };
            if eb[vs..].iter().all(|c| c.is_whitespace()) {
                ln.warn(
                    col,
                    format!("`{name}` has no value (TASM's value for it is not known): the line becomes a comment"),
                );
                return Ok(vec![Stmt::new(";", text(raw, s0, e0))]);
            }
            let (v, ign) = self.expr(&eb, vs, eb.len(), at(0), at0)?;
            let mut st = Stmt::new(format!("{name} ="), v);
            st.ignored = ign;
            return Ok(vec![st]);
        }
        let mut out = self.op_statement(&eb, ow, &op_word, at, at0, ln)?;
        if let Some(l) = label {
            if out.is_empty() {
                out.push(Stmt::new("", ""));
            }
            if out[0].label.is_some() || out[0].op.ends_with('=') {
                out.insert(0, Stmt::new("", ""));
            }
            out[0].label = Some(l);
        }
        Ok(out)
    }

    /// A directive, instruction or macro call; `eb` its (expanded) text, `ow` the end of the first word.
    fn op_statement(
        &mut self,
        eb: &[char],
        ow: usize,
        op: &str,
        at: impl Fn(usize) -> Option<usize>,
        at0: usize,
        ln: &mut Line,
    ) -> Res<Vec<Stmt>> {
        let upper = op.to_ascii_uppercase();
        let lower = op.to_ascii_lowercase();
        let place = |k: usize| at(k).unwrap_or(at0);
        let args_s = ow;
        let args_e = eb.len();
        let one = |me: &Self| -> Res<(String, Option<String>)> { me.expr(eb, args_s, args_e, at(0), at0) };
        if op.is_empty() {
            return Err((at0, format!("`{}` is not converted from TASM", eb[0])));
        }
        let stmt = match upper.as_str() {
            ".ORG" => {
                // TASM's binary output holds the bytes in the order they are assembled: a `.ORG` only moves `$`.
                // So the first is the place, every later one a phase.
                let (v, ign) = one(self)?;
                let mut out = Vec::new();
                if !self.cpu {
                    self.cpu = true;
                    out.push(Stmt::new(".cpu", "lh5801"));
                }
                if !self.org {
                    if self.depth > 0 {
                        return Err((place(0), "the first `.ORG` inside a condition is not converted".into()));
                    }
                    self.org = true;
                    out.push(Stmt::new(".org", v));
                } else {
                    let mut target = v;
                    if self.phase {
                        if target.contains('$') {
                            // `$` is the run address here, and no longer after `.dephase`.
                            let name = format!("TASM_ORG_{}", ln.no);
                            out.push(Stmt::new(format!("{name} ="), target));
                            target = name;
                        }
                        out.push(Stmt::new(".dephase", ""));
                    }
                    out.push(Stmt::new(".phase", target));
                    self.phase = true;
                }
                if let Some(last) = out.last_mut() {
                    last.ignored = ign;
                }
                return Ok(out);
            }
            ".BYTE" | ".DB" | ".TEXT" | ".WORD" | ".DW" => {
                let word = matches!(upper.as_str(), ".WORD" | ".DW");
                let mut items = Vec::new();
                let mut ignored = None;
                for (s, e) in split_commas(eb, args_s, args_e) {
                    let (s, e) = trim(eb, s, e);
                    if s < e && eb[s] == '"' {
                        let (bytes, after) = string_at(eb, s).map_err(|(k, m)| (place(k), m))?;
                        if after != e {
                            return Err((place(after), "a string is a list item of its own".into()));
                        }
                        if word {
                            return Err((place(s), "a string in `.WORD` is not converted".into()));
                        }
                        items.push(string_lit(&bytes));
                    } else {
                        let (v, ign) = self.expr(eb, s, e, at(0), at0)?;
                        if ign.is_some() {
                            ignored = ign;
                        }
                        if word && !self.msfirst {
                            items.push(format!("lo({v}), hi({v})"));
                        } else if word {
                            items.push(v);
                        } else {
                            items.push(low_byte(v));
                        }
                    }
                }
                let op = if word && self.msfirst { ".dw" } else { ".db" };
                Stmt { warning: None, label: None, op: op.into(), args: items.join(", "), ignored }
            }
            ".FILL" => {
                let items = split_commas(eb, args_s, args_e);
                let (n, _) = self.expr(eb, items[0].0, items[0].1, at(0), at0)?;
                let fill = match items.get(1) {
                    Some(&(s, e)) => self.expr(eb, s, e, at(0), at0)?.0,
                    None => "0xFF".into(),
                };
                if items.len() > 2 {
                    return Err((place(items[2].0), "`.FILL` takes a count and a value".into()));
                }
                Stmt::new(".ds", format!("{n}, {fill}"))
            }
            ".END" => Stmt::new(".end", ""),
            ".MSFIRST" | ".LSFIRST" => {
                self.msfirst = upper == ".MSFIRST";
                Stmt::new(";", format!("{op} (LH5801 words are big-endian)"))
            }
            ".CODE" => Stmt::new(";", op),
            ".EXPORT" => {
                ln.warn(place(0), "`.EXPORT` becomes a comment: cuasm writes no `.exp` file");
                Stmt::new(";", text(eb, 0, eb.len()))
            }
            _ if upper.starts_with('.') => return Err((place(0), format!("TASM `{op}` is not converted"))),
            _ if self.is_mnemonic(op) => self.instruction(eb, args_s, args_e, &lower, &at, at0)?,
            "RET" | "CALL" | "ADD" => {
                let m = match upper.as_str() {
                    "RET" => "rtn",
                    "CALL" => "sjp",
                    _ => "adi",
                };
                let st = self.instruction(eb, args_s, args_e, m, &at, at0)?;
                if upper == "CALL" {
                    st.warned(
                        "`CALL` becomes `sjp`: no TASM binary at hand proves the byte (`RET` = `rtn` and \
                               `ADD` = `adi` are)"
                            .into(),
                    )
                } else {
                    st
                }
            }
            _ if self.defines.get(op).is_some_and(|d| d.kind == Kind::Stmt) => {
                return self.call(eb, args_s, args_e, op, &at, at0, ln);
            }
            _ => return Err((place(0), format!("`{op}` is not an lh5801 instruction or a define"))),
        };
        Ok(vec![stmt])
    }

    fn instruction(
        &self,
        eb: &[char],
        s: usize,
        e: usize,
        mnem: &str,
        at: &impl Fn(usize) -> Option<usize>,
        at0: usize,
    ) -> Res<Stmt> {
        let place = |k: usize| at(k).unwrap_or(at0);
        let items: Vec<(usize, usize)> =
            if eb[s..e].iter().all(|c| c.is_whitespace()) { Vec::new() } else { split_commas(eb, s, e) };
        if mnem == "vej" {
            let [(s, e)] = items[..] else {
                return Err((place(s), "`VEJ` takes one vector".into()));
            };
            let (s, e) = trim(eb, s, e);
            let inner = if one_group(eb, s, e) { text(eb, s + 1, e - 1) } else { String::new() };
            let inner = inner.trim();
            if inner.len() != 2 || !inner.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err((place(s), "`VEJ` is converted as TASM writes it: `VEJ (C4)`".into()));
            }
            let v = u8::from_str_radix(inner, 16).unwrap();
            if !(0xC0..=0xF6).contains(&v) || v % 2 == 1 {
                // TASM's table writes the vector as the opcode; the lh5801 table has no such row.
                return Ok(Stmt::new(".db", format!("0x{v:02X}")).warned(format!(
                    "`VEJ ({inner})` is not an lh5801 vector call (an even C0..F6): it becomes `.db 0x{v:02X}`, the byte TASM wrote"
                )));
            }
            return Ok(Stmt::new("vej", format!("0x{}", inner.to_ascii_uppercase())));
        }
        let mut opds = Vec::new();
        let mut leads = Vec::new();
        let mut ignored = None;
        for &(is, ie) in &items {
            let (ts, te) = trim(eb, is, ie);
            if ts == te {
                return Err((place(is), "an operand is missing".into()));
            }
            leads.push(text(eb, is, ts));
            // Text after the operand and a space: TASM ignores it.
            let mut te = te;
            if one_group(eb, ts, te) || eb[ts] == '#' {
                // a group ends at its `)`
            } else if let Some(k) = (ts..te).find(|&k| eb[k].is_whitespace()) {
                let tail = text(eb, k, te).trim().to_string();
                let looks_operand = tail.starts_with(|c: char| "+-*/%&|^<>=!".contains(c))
                    || text(eb, ts, k).ends_with(|c: char| "+-*/%&|^<>=!(".contains(c));
                if !looks_operand {
                    ignored = Some(tail);
                    te = k;
                }
            }
            let w = text(eb, ts, te);
            let o = if let Some(r) = register(&w) {
                Opd::Reg(r)
            } else if eb[ts] == '#' {
                let (hs, he) = trim(eb, ts + 1, te);
                if !one_group(eb, hs, he) {
                    return Err((place(ts), "`#` is converted only before `( … )` (ME1 memory)".into()));
                }
                match register(text(eb, hs + 1, he - 1).trim()) {
                    Some(r) => Opd::Me1(r),
                    None => Opd::Hash(hs + 1, he - 1),
                }
            } else if one_group(eb, ts, te) {
                match register(text(eb, ts + 1, te - 1).trim()) {
                    Some(r) => Opd::Mem(r),
                    None => Opd::Paren(ts + 1, te - 1),
                }
            } else {
                Opd::Plain(ts, te)
            };
            opds.push(o);
        }
        // TASM's table spellings that the lh5801 table writes otherwise.
        let mut mnem = mnem;
        if mnem == "eai" && opds.len() == 1 {
            opds.insert(0, Opd::Reg("a"));
            leads[0].clear();
            leads.insert(0, String::new());
        }
        if mnem == "and" && opds.len() == 2 {
            mnem = "ani";
        }
        let fits = |shape: Shape, o: &Opd| match (shape, o) {
            (Shape::Reg(r), Opd::Reg(x)) | (Shape::Mem(r), Opd::Mem(x)) | (Shape::Me1(r), Opd::Me1(x)) => r == *x,
            (Shape::Abs, Opd::Paren(..)) | (Shape::Me1Abs, Opd::Hash(..)) => true,
            (Shape::Imm8 | Shape::Imm16 | Shape::Rel | Shape::Vec, Opd::Plain(..) | Opd::Paren(..)) => true,
            _ => false,
        };
        // The row that fits, reading parentheses as memory where one does.
        let row = OPS
            .iter()
            .filter(|row| {
                row.mnem == mnem && row.ops.len() == opds.len() && row.ops.iter().zip(&opds).all(|(&sh, o)| fits(sh, o))
            })
            .max_by_key(|row| row.ops.iter().filter(|&&sh| sh == Shape::Abs).count());
        let Some(row) = row else {
            return Err((place(s), format!("no `{mnem}` of the lh5801 table takes these operands")));
        };
        let mut out = Vec::new();
        for (k, o) in opds.iter().enumerate() {
            let v = match *o {
                Opd::Reg(r) => r.to_string(),
                Opd::Mem(r) => format!("({r})"),
                Opd::Me1(r) => format!("#({r})"),
                Opd::Hash(a, b) => format!("#({})", self.expr(eb, a, b, at(0), at0)?.0),
                Opd::Paren(a, b) if row.ops[k] == Shape::Abs => format!("({})", self.expr(eb, a, b, at(0), at0)?.0),
                Opd::Paren(mut a, mut b) => {
                    // Parentheses that only group: drop them (cuasm would read memory).
                    loop {
                        let (ta, tb) = trim(eb, a, b);
                        if one_group(eb, ta, tb) {
                            (a, b) = (ta + 1, tb - 1);
                        } else {
                            break;
                        }
                    }
                    self.expr(eb, a, b, at(0), at0)?.0
                }
                Opd::Plain(a, b) => self.expr(eb, a, b, at(0), at0)?.0,
            };
            let v = if matches!(row.ops[k], Shape::Imm8 | Shape::Vec) { low_byte(v) } else { v };
            out.push(format!("{}{v}", if k == 0 { "" } else { leads[k].as_str() }));
        }
        let mut st = Stmt::new(mnem, out.join(","));
        st.ignored = ignored;
        Ok(st)
    }

    /// A call of a statement define: `F(a, b)`, `F a, b` or `F`.
    #[allow(clippy::too_many_arguments)]
    fn call(
        &mut self,
        eb: &[char],
        s: usize,
        e: usize,
        name: &str,
        at: &impl Fn(usize) -> Option<usize>,
        at0: usize,
        ln: &mut Line,
    ) -> Res<Vec<Stmt>> {
        let place = |k: usize| at(k).unwrap_or(at0);
        let d = self.defines[name].clone();
        let params = d.params.clone().unwrap_or_default();
        let (ts, te) = trim(eb, s, e);
        let (as_, ae) = if ts < te && eb[ts] == '(' {
            let close = matching(eb, ts).ok_or((place(ts), format!("`{name}(` is not closed")))?;
            if eb[close + 1..te].iter().any(|c| !c.is_whitespace()) {
                return Err((place(close + 1), format!("text after `{name}(…)` is not converted")));
            }
            (ts + 1, close)
        } else {
            (ts, te)
        };
        let args: Vec<(usize, usize)> = if as_ == ae {
            Vec::new()
        } else {
            split_commas(eb, as_, ae).into_iter().map(|(a, b)| trim(eb, a, b)).collect()
        };
        if args.len() != params.len() {
            return Err((place(ts), format!("`{name}` takes {} arguments", params.len())));
        }
        // TASM's own reading: the body with the arguments as text must convert (left-to-right checks included).
        let raw_args: Vec<String> = args.iter().map(|&(a, b)| text(eb, a, b)).collect();
        let composed = substitute(&d.body, &params, &raw_args);
        let mut errs = Vec::new();
        let mut warns = Vec::new();
        let mut probe = Line { no: ln.no, errors: &mut errs, warnings: &mut warns };
        let saved = (self.cpu, self.msfirst);
        if let Err((_, m)) = self.body(&composed, &[], &mut probe) {
            return Err((place(ts), format!("`{name}` with these arguments: {m}")));
        }
        (self.cpu, self.msfirst) = saved;
        let mut out = Vec::new();
        for &(a, b) in &args {
            if eb[a] == '"' {
                let (bytes, after) = string_at(eb, a).map_err(|(k, m)| (place(k), m))?;
                if after != b {
                    return Err((place(after), "a string argument stands alone".into()));
                }
                out.push(string_lit(&bytes));
            } else {
                out.push(self.expr(eb, a, b, at(0), at0)?.0);
            }
        }
        Ok(vec![Stmt::new(name, out.join(", "))])
    }

    /// A define's statements as cuasm lines (a macro body); `params` the macro's (renamed) parameters.
    fn body(&mut self, body: &str, params: &[String], ln: &mut Line) -> Res<Vec<String>> {
        let b: Vec<char> = body.chars().collect();
        let parts = split_statements(&b, 0, b.len());
        let mut lines = Vec::new();
        let mut k = 0;
        while k < parts.len() {
            let (s, e) = trim(&b, parts[k].0, parts[k].1);
            let t = text(&b, s, e);
            k += 1;
            if t.to_ascii_lowercase().starts_with("#if") && !t.to_ascii_lowercase().starts_with("#ifdef") {
                // `#if C` … `#endif` holding only messages: an assertion.
                let cond = t[3..].trim().to_string();
                let mut msg = None;
                let mut strings = String::new();
                loop {
                    let Some(&(ps, pe)) = parts.get(k) else {
                        return Err((0, "`#if` in a define without `#endif`".into()));
                    };
                    k += 1;
                    let p = text(&b, ps, pe).trim().to_string();
                    let pl = p.to_ascii_lowercase();
                    if pl.starts_with("#endif") {
                        break;
                    } else if p.starts_with('!') {
                    } else if pl.starts_with(".echo") {
                        let a = p[5..].trim();
                        if params.iter().any(|x| x == a) {
                            msg.get_or_insert_with(|| a.to_string());
                        } else if a.starts_with('"') {
                            let ab: Vec<char> = a.chars().collect();
                            if let Ok((bytes, _)) = string_at(&ab, 0) {
                                strings.extend(
                                    bytes.iter().filter_map(|&v| char::from_u32(v)).filter(|c| !c.is_control()),
                                );
                            }
                        }
                    } else {
                        return Err((0, format!("`{p}` inside a define's `#if` is not converted")));
                    }
                }
                let cb: Vec<char> = cond.chars().collect();
                let (c, _) = self.expr(&cb, 0, cb.len(), None, 0)?;
                let msg = msg.unwrap_or_else(|| string_lit(&strings.trim().bytes().map(u32::from).collect::<Vec<_>>()));
                lines.push(format!(
                    ".assert !{}, {msg}",
                    if one_group(&cb, 0, cb.len()) { c } else { format!("({c})") }
                ));
                continue;
            }
            if t.starts_with('#') {
                return Err((0, format!("`{t}` in a define is not converted")));
            }
            let sb: Vec<char> = t.chars().collect();
            for st in self.statement(&sb, 1, false, ln)? {
                lines.push(render(&st, ""));
            }
        }
        Ok(lines)
    }
}

/// The index of the `)` that closes the `(` at `open`.
fn matching(b: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            '"' => {
                i = skip_string(b, i);
                continue;
            }
            '\'' => {
                i = skip_char(b, i);
                continue;
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The body with every parameter replaced by its argument (TASM's plain text replacement).
fn substitute(body: &str, params: &[String], args: &[String]) -> String {
    replace_names(body, |w| params.iter().position(|p| p == w).map(|k| args[k].clone()))
}

/// The text after `#DEFCONT` on a continuation line, comment removed.
fn defcont(line: &str) -> Option<String> {
    let t = line.trim_start();
    if t.len() >= 8 && t[..8].eq_ignore_ascii_case("#DEFCONT") {
        let b: Vec<char> = t[8..].chars().collect();
        Some(text(&b, 0, comment_at(&b)).trim_end().to_string())
    } else {
        None
    }
}

/// The file of `#INCLUDE "f"` or `#INCLUDE f`.
fn include_name(s: &str) -> Option<String> {
    let t = s.trim();
    let f = if let Some(r) = t.strip_prefix('"') { &r[..r.find('"')?] } else { t.split_whitespace().next()? };
    (!f.is_empty()).then(|| f.to_string())
}

/// A statement as one cuasm line (without the comment), indented by `indent`.
fn render(st: &Stmt, indent: &str) -> String {
    let mut s = String::new();
    if let Some(l) = &st.label {
        s.push_str(l);
        s.push(':');
    }
    if st.op == ";" {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str("; ");
        s.push_str(&st.args);
        return s;
    }
    if !st.op.is_empty() {
        if st.op.ends_with('=') {
            s.push_str(&st.op);
            s.push(' ');
            s.push_str(&st.args);
            return s;
        }
        if st.label.is_some() {
            s.push(' ');
        } else {
            s.push_str(indent);
        }
        s.push_str(&st.op);
        if !st.args.is_empty() {
            s.push_str(&" ".repeat(8usize.saturating_sub(st.op.len()).max(1)));
            s.push_str(&st.args);
        }
    }
    s
}

/// The visible width of `s` (tabs to the next multiple of 4).
fn width(s: &str) -> usize {
    s.chars().fold(0, |w, c| if c == '\t' { (w / 4 + 1) * 4 } else { w + 1 })
}

/// `code` with the comment at its old column where it fits.
fn with_comment(code: &str, comment: Option<&str>, col: usize) -> String {
    let code = code.trim_end();
    match comment {
        None => code.to_string(),
        Some(c) if code.is_empty() => format!("{}{c}", " ".repeat(col)),
        Some(c) => {
            let w = width(code);
            format!("{code}{}{c}", " ".repeat(if w < col { col - w } else { 1 }))
        }
    }
}

/// `#IFDEF NAME` and the like: the keyword (upper case) and the rest, comment removed.
fn directive(code: &str) -> (String, String) {
    let t = code.trim();
    let n = t.find(char::is_whitespace).unwrap_or(t.len());
    (t[..n].to_ascii_uppercase(), t[n..].trim().to_string())
}

fn flag_name(s: &str) -> Option<String> {
    let w = s.split_whitespace().next()?;
    (w.starts_with(is_ident_start) && w.chars().all(is_ident)).then(|| w.to_string())
}

pub(super) fn convert(src: &str, read: &dyn Fn(&str) -> Option<String>) -> Result<Conversion, Vec<Diagnostic>> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let lines: Vec<&str> = src.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let mut st = State::new();

    // Before converting: the includes' defines, and the flags this file tests and defines.
    let mut tested: Vec<(String, usize)> = Vec::new();
    let mut commented: HashMap<String, usize> = HashMap::new();
    let mut defined_here: HashMap<String, usize> = HashMap::new();
    for (n, l) in lines.iter().enumerate() {
        let b: Vec<char> = l.chars().collect();
        let c = comment_at(&b);
        let (kw, rest) = directive(&text(&b, 0, c));
        match kw.as_str() {
            "#INCLUDE" => match include_name(&rest).and_then(|f| read(&f).map(|s| (f, s))) {
                Some((_, s)) => st.scan_include(&s, read, 1),
                None => warnings.push(Diagnostic::warning(
                    Line::span(n as u32 + 1, 0),
                    "this include was not read: the defines it holds are not known here",
                )),
            },
            "#IFDEF" | "#IFNDEF" => {
                if let Some(f) = flag_name(&rest)
                    && !tested.iter().any(|(t, _)| *t == f)
                {
                    tested.push((f, n));
                }
            }
            "#DEFINE" if rest.split_whitespace().count() == 1 && !rest.contains('(') => {
                defined_here.entry(rest.clone()).or_insert(n);
            }
            "" if c < b.len() => {
                let (kw2, rest2) = directive(&text(&b, c + 1, b.len()));
                if kw2 == "#DEFINE"
                    && let Some(f) = flag_name(&rest2)
                {
                    commented.entry(f).or_insert(n);
                }
            }
            _ => {}
        }
    }
    // Flags tested here and defined nowhere: `?= 0` at the commented-out define, else above the first test.
    let mut zero_at: HashMap<usize, String> = HashMap::new();
    let mut zero_above: HashMap<usize, Vec<String>> = HashMap::new();
    for (f, first) in &tested {
        if let Some(&d) = defined_here.get(f) {
            if d > *first {
                errors.push(Diagnostic::error(
                    Line::span(d as u32 + 1, 0),
                    format!("`{f}` is defined below its first test: move the `#DEFINE` up in the TASM source"),
                ));
            }
            continue;
        }
        if st.flags.contains(f) {
            continue;
        }
        match commented.get(f) {
            Some(&c) => {
                zero_at.insert(c, f.clone());
            }
            None => zero_above.entry(*first).or_default().push(f.clone()),
        }
    }

    let mut out: Vec<String> = Vec::new();
    let mut ended = false;
    let mut n = 0;
    while n < lines.len() {
        let raw = lines[n];
        let no = n as u32 + 1;
        n += 1;
        let mut ln = Line { no, errors: &mut errors, warnings: &mut warnings };
        if ended {
            out.push(if raw.trim().is_empty() { String::new() } else { format!("; {raw}") });
            continue;
        }
        let b: Vec<char> = raw.chars().collect();
        let c = comment_at(&b);
        let comment = (c < b.len()).then(|| text(&b, c, b.len()));
        let comment_col = width(&text(&b, 0, c));
        if let Some(f) = zero_above.get(&(n - 1)) {
            for f in f {
                out.push(format!("{f} ?= 0"));
            }
        }
        if let Some(f) = zero_at.get(&(n - 1)) {
            // `;#DEFINE F ; why` → `F ?= 0 ; why`
            let cb: Vec<char> = b[c + 1..].to_vec();
            let k = comment_at(&cb);
            let why = (k < cb.len()).then(|| text(&cb, k, cb.len()));
            out.push(with_comment(&format!("{f} ?= 0"), why.as_deref(), c + 1 + width(&text(&cb, 0, k))));
            continue;
        }
        if b[..c].iter().all(|c| c.is_whitespace()) {
            out.push(raw.to_string());
            continue;
        }
        let code = text(&b, 0, c);
        let indent: String = b.iter().take_while(|c| c.is_whitespace()).collect();
        let (kw, rest) = directive(&code);
        if kw.starts_with('#') {
            let mut line_out: Vec<String> = Vec::new();
            // The line that takes the comment: the last, but a macro's `.macro` line.
            let mut comment_on: Option<usize> = None;
            let r: Res<()> = (|| {
                match kw.as_str() {
                    "#INCLUDE" => {
                        let f = include_name(&rest).ok_or((0, "`#INCLUDE` needs a file name".to_string()))?;
                        ln.warn(0, format!("{f} is included: convert it as well"));
                        line_out.push(format!("{indent}.include \"{f}\""));
                    }
                    "#DEFINE" => {
                        let mut body = rest.clone();
                        let mut cont = Vec::new();
                        while n < lines.len()
                            && let Some(t) = defcont(lines[n])
                        {
                            body.push_str(&t);
                            cont.push(lines[n].to_string());
                            n += 1;
                        }
                        let (name, d) = st.parse_define(&body).map_err(|m| (0, m))?;
                        match d.kind {
                            Kind::Flag => {
                                if st.depth > 0 {
                                    return Err((0, format!("`{name}` is defined inside a condition: not converted")));
                                }
                                line_out.push(format!("{indent}{name} ?= 1"));
                            }
                            Kind::Text | Kind::Expr => {
                                line_out.push(format!("; {}", code.trim()));
                                for l in &cont {
                                    line_out.push(format!("; {}", l.trim()));
                                }
                            }
                            Kind::Stmt => {
                                let taken: HashSet<String> = st.mnemonics.iter().map(|m| m.to_string()).collect();
                                let params: Vec<String> = d
                                    .params
                                    .clone()
                                    .unwrap_or_default()
                                    .iter()
                                    .map(|p| {
                                        let l = p.to_ascii_lowercase();
                                        if taken.contains(&l) || register(p).is_some() {
                                            format!("{p}_")
                                        } else {
                                            p.clone()
                                        }
                                    })
                                    .collect();
                                let body = substitute(&d.body, d.params.as_deref().unwrap_or(&[]), &params);
                                let saved = (st.cpu, st.msfirst);
                                let lines_b = st.body(&body, &params, &mut ln).map_err(|(_, m)| (0, m))?;
                                (st.cpu, st.msfirst) = saved;
                                let head = if params.is_empty() {
                                    format!(".macro {name}")
                                } else {
                                    format!(".macro {name} {}", params.join(", "))
                                };
                                comment_on = Some(line_out.len());
                                line_out.push(head);
                                for l in lines_b {
                                    line_out.push(format!("        {l}"));
                                }
                                line_out.push(".endm".into());
                            }
                        }
                        st.add_define(name, d);
                    }
                    "#DEFCONT" => return Err((0, "`#DEFCONT` without `#DEFINE`".into())),
                    "#IFDEF" | "#IFNDEF" => {
                        let f = flag_name(&rest).ok_or((0, format!("`{kw}` needs a name")))?;
                        if st.defines.get(&f).is_some_and(|d| d.kind != Kind::Flag) {
                            return Err((0, format!("`{f}` is a define with a body: testing it is not converted")));
                        }
                        st.depth += 1;
                        st.phases.push((st.phase, None));
                        let not = if kw == "#IFNDEF" { "!" } else { "" };
                        line_out.push(format!("{indent}.if {not}{f}"));
                    }
                    "#IF" => {
                        let rb: Vec<char> = rest.chars().collect();
                        let (v, _) = st.expr(&rb, 0, rb.len(), None, 0)?;
                        st.depth += 1;
                        st.phases.push((st.phase, None));
                        line_out.push(format!("{indent}.if {v}"));
                    }
                    "#ELSE" => {
                        let f = st.phases.last_mut().ok_or((0, "`#ELSE` without `#IF`".to_string()))?;
                        f.1 = Some(st.phase);
                        st.phase = f.0;
                        line_out.push(format!("{indent}.else"));
                    }
                    "#ENDIF" => {
                        let (start, then_end) = st.phases.pop().ok_or((0, "`#ENDIF` without `#IF`".to_string()))?;
                        let (a, b) = match then_end {
                            Some(t) => (t, st.phase),
                            None => (st.phase, start),
                        };
                        if a != b {
                            return Err((
                                0,
                                "a `.ORG` in one branch of this condition only: the phase (cuasm's form of a later \
                                 `.ORG`) would be open in one branch and not in the other"
                                    .into(),
                            ));
                        }
                        st.phase = a;
                        st.depth = st.depth.saturating_sub(1);
                        line_out.push(format!("{indent}.endif"));
                    }
                    _ => return Err((0, format!("TASM `{kw}` is not converted"))),
                }
                Ok(())
            })();
            match r {
                Ok(()) => {
                    let last = comment_on.unwrap_or(line_out.len() - 1);
                    for (k, l) in line_out.into_iter().enumerate() {
                        let cm = if k == last { comment.as_deref() } else { None };
                        out.push(if l.starts_with("; ") { l } else { with_comment(&l, cm, comment_col) });
                    }
                }
                Err((col, m)) => {
                    ln.refuse(col, m);
                    out.push(raw.to_string());
                }
            }
            continue;
        }
        // Statements, split at `\`.
        let parts = split_statements(&b, 0, c);
        let mut stmts = Vec::new();
        let mut failed = false;
        for (k, &(s, e)) in parts.iter().enumerate() {
            let sb = &b[s..e];
            match st.statement(sb, s, k == 0, &mut ln) {
                Ok(v) => stmts.extend(v),
                Err((col, m)) => {
                    ln.refuse(col, m);
                    failed = true;
                }
            }
        }
        if failed {
            out.push(raw.to_string());
            continue;
        }
        let ind = if indent.is_empty() { "    ".to_string() } else { indent.clone() };
        let last = stmts.len().saturating_sub(1);
        for (k, s) in stmts.iter().enumerate() {
            if s.op == ".end" {
                ended = true;
                if st.phase {
                    st.phase = false;
                    out.push(format!("{ind}.dephase"));
                }
                out.push(with_comment("; .END", comment.as_deref(), comment_col));
                break;
            }
            let mut cm = if k == last { comment.clone() } else { None };
            if let Some(w) = &s.warning {
                ln.warn(0, w.clone());
            }
            if let Some(ig) = &s.ignored {
                ln.warn(0, format!("TASM ignores `{ig}` after the operand: it moves into the comment"));
                cm = Some(match cm {
                    Some(c) => format!("; {ig} {}", c.trim_start_matches(';').trim_start()),
                    None => format!("; {ig}"),
                });
            }
            out.push(with_comment(&render(s, &ind), cm.as_deref(), comment_col));
        }
    }
    if st.phase {
        out.push("    .dephase".into());
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut text = out.join("\n");
    text.push('\n');
    Ok(Conversion { text, warnings })
}

#[cfg(test)]
mod tests {
    use super::super::convert_with;

    const LIB: &str = "#define EQU .EQU\n.MSFIRST\n#define ABRF(n8) .BYTE n8 - $ - 1 ; fwd\n\
                       #define LB(n16) (n16 & $FF)\n#define BANK SPU \\ SPV\n\
                       #define ADDRCHK(add,location)  #if ($ > add)\n#DEFCONT  \\!over_run\n\
                       #DEFCONT  \\.ECHO location\n#DEFCONT  \\.ECHO \" over\\r\\n\"\n#DEFCONT  \\#endif\n";

    fn read(name: &str) -> Option<String> {
        (name == "m.lib").then(|| LIB.to_string())
    }

    fn conv(s: &str) -> String {
        convert_with("tasm", s, &read).unwrap_or_else(|e| panic!("{e:?}")).text
    }

    fn refused(s: &str) -> String {
        let e = &convert_with("tasm", s, &read).expect_err("should be refused")[0];
        let at = e.span.expect("a refused line");
        format!("{}:{}: {}", at.line, at.col, e.message)
    }

    #[test]
    fn statements() {
        let src = "#INCLUDE \"m.lib\"\nK1: EQU $10\nK2 = %101\nK3 .EQU 0FFH\n.ORG $8000\nSTART\n\
                   \x20   LDI  A,LB(START+1) ; c\n    SJP  (START - 1)\n    LDA  (K1 + 1)\n    ORI  (K1),(K2 | K3)\n\
                   \x20   VEJ  (C4) \\ ABRF(L2)\n    VMJ  ($54)\n    BZR  START $8000 ; why\n    ANI  #(K1),~$C0\n\
                   \x20   EAI  $FF\n    LDI  UL,0A\n    .WORD START\n    .TEXT \"AB\\r\"\nL2: .FILL 2\n";
        let want = ".include \"m.lib\"\nK1 = 0x10\nK2 = 0b101\nK3 = 0x0FF\n    .cpu    lh5801\n    .org    0x8000\n\
                    START:\n    ldi     a,START+1 & 0xFF ; c\n    sjp     START - 1\n    lda     (K1 + 1)\n\
                    \x20   ori     (K1),K2 | K3\n    vej     0xC4\n    ABRF    L2\n    vmj     0x54\n\
                    \x20   bzr     START    ; $8000 why\n    ani     #(K1),lo(~0xC0)\n    eai     a,0xFF\n\
                    \x20   ldi     ul,0x0A\n    .dw     START\n    .db     \"AB\\r\"\nL2: .ds     2, 0xFF\n";
        assert_eq!(conv(src), want);
    }

    #[test]
    fn defines() {
        assert_eq!(
            conv(LIB),
            "; #define EQU .EQU\n; .MSFIRST (LH5801 words are big-endian)\n.macro ABRF n8                    ; fwd\n\
             \x20       .db     lo(n8 - $ - 1)\n.endm\n; #define LB(n16) (n16 & $FF)\n.macro BANK\n        spu\n\
             \x20       spv\n.endm\n.macro ADDRCHK add, location\n        .assert !($ > add), location\n.endm\n"
        );
        // Without the include, its defines are not known.
        let e = convert_with("tasm", "#INCLUDE \"m.lib\"\n    LDI A,LB(1)\n", &|_| None).expect_err("refused");
        assert!(e[0].message.contains("`LB(…)` is not a define"), "{e:?}");
    }

    #[test]
    fn flags() {
        let src = "#DEFINE FIX ; on\n;#DEFINE OFF ; off\n#IFDEF FIX\n    NOP\n#ENDIF\n#IFNDEF OFF\n#IFDEF NEW\n\
                   \x20   RET\n#ELSE\n    NOP\n#ENDIF\n#ENDIF\n";
        let want = "FIX ?= 1    ; on\nOFF ?= 0     ; off\n.if FIX\n    nop\n.endif\n.if !OFF\nNEW ?= 0\n.if NEW\n\
                    \x20   rtn\n.else\n    nop\n.endif\n.endif\n";
        assert_eq!(conv(src), want);
    }

    #[test]
    fn later_orgs_are_phases() {
        let src =
            ".ORG $8000\n    NOP\nORIG EQU $\n.ORG $7A00\nR:  NOP\n.ORG (ORIG + ($ - R))\n    NOP\n.END\n    junk\n";
        let want = "    .cpu    lh5801\n    .org    0x8000\n    nop\nORIG = $\n    .phase  0x7A00\nR: nop\n\
                    TASM_ORG_6 = (ORIG + ($ - R))\n    .dephase\n    .phase  TASM_ORG_6\n    nop\n    .dephase\n\
                    ; .END\n;     junk\n";
        assert_eq!(conv(src), want);
        assert_eq!(
            refused(".ORG 0\n#IFDEF A\n.ORG 5\n#ENDIF\n"),
            "4:1: a `.ORG` in one branch of this condition only: the phase (cuasm's form of a later `.ORG`) \
             would be open in one branch and not in the other"
        );
    }

    #[test]
    fn refusals() {
        assert_eq!(
            refused("    .BYTE 1 + 2 * 3"),
            "1:17: TASM reads `a + b * c` left to right, C and cuasm as `a + (b * c)`: add parentheses in the TASM \
             source first"
        );
        assert_eq!(refused("    .BYTE 0B"), "1:11: `0B` is not a TASM number");
        assert_eq!(refused("    .BLOCK 2"), "1:5: TASM `.BLOCK` is not converted");
        assert_eq!(refused("    FOO 1"), "1:5: `FOO` is not an lh5801 instruction or a define");
        assert_eq!(refused("    LDI A,(X)"), "1:8: no `ldi` of the lh5801 table takes these operands");
        assert_eq!(refused("#IFDEF B\n#DEFINE A\n#ENDIF"), "2:1: `A` is defined inside a condition: not converted");
    }
}
