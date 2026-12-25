//! `cuasm convert`: rewrites a source in another assembler's dialect into cuasm syntax.
//!
//! A converter covers the subset of its dialect that the corpora and user programs use, and refuses the rest
//! with a line and column, so nothing is converted by guess. Comments are kept verbatim, and so is the column of
//! each comment wherever the converted code still fits in front of it. One line in gives one line out, so line
//! numbers do not move.

use crate::{Diagnostic, Span};

mod sc61;
mod sdas;
mod tasm;
mod zasm;

/// The converted text and the remarks worth reading (nothing was refused).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub text: String,
    /// Remarks, at places in source 0 (the input).
    pub warnings: Vec<Diagnostic>,
}

/// The dialects `convert` knows, by `--from` name.
pub const DIALECTS: [&str; 4] = ["sc61", "sdas", "tasm", "zasm"];

/// The message for a name that is no dialect.
pub fn unknown(from: &str) -> String {
    format!("unknown dialect `{from}`; known: {}", DIALECTS.join(", "))
}

/// Converts `text` from the dialect `from`. On refusal, every refused line is reported, at its place in source 0
/// (the input); a refusal of the whole input has no place.
pub fn convert(from: &str, text: &str) -> Result<Conversion, Vec<Diagnostic>> {
    convert_with(from, text, &|_| None)
}

/// [`convert`], with a reader of the files the source includes (by the name the source gives): the tasm
/// converter reads the `#define`s in them (a file it cannot read is reported as a warning), the sdas and zasm
/// converters the names of their macros (a call of a zasm far-call macro becomes `farcall NAME`).
pub fn convert_with(
    from: &str,
    text: &str,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Conversion, Vec<Diagnostic>> {
    match from {
        "tasm" => tasm::convert(text, read),
        "sc61" => sc61::convert(text),
        "sdas" => sdas::convert(text, read),
        "zasm" => zasm::convert(text, read),
        _ => Err(vec![Diagnostic::error(None, unknown(from))]),
    }
}

pub(super) struct Line<'a> {
    pub no: u32,
    pub errors: &'a mut Vec<Diagnostic>,
    pub warnings: &'a mut Vec<Diagnostic>,
}

impl Line<'_> {
    pub fn span(no: u32, col: usize) -> Option<Span> {
        Some(Span::new(0, no, col as u32 + 1, 1))
    }
    pub fn at(&self, col: usize) -> Option<Span> {
        Line::span(self.no, col)
    }
    pub fn refuse(&mut self, col: usize, msg: impl Into<String>) {
        self.errors.push(Diagnostic::error(self.at(col), msg));
    }
    pub fn warn(&mut self, col: usize, msg: impl Into<String>) {
        self.warnings.push(Diagnostic::warning(self.at(col), msg));
    }
}

/// The end of every converter: the refusals, or the lines out with the remarks.
pub(super) fn finish(
    out: Vec<String>,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
) -> Result<Conversion, Vec<Diagnostic>> {
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut text = out.join("\n");
    text.push('\n');
    Ok(Conversion { text, warnings })
}

/// The byte offset of the comment's `;`, outside character literals and strings.
pub(super) fn comment_start(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (c, quote) {
            ('\'' | '"', None) => quote = Some(c),
            (_, Some(q)) if c == q => quote = None,
            (';', None) => return Some(i),
            _ => {}
        }
    }
    None
}

pub(super) fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

pub(super) fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `w` is a cuasm name: letters, digits and `_`, not starting with a digit.
pub(super) fn is_name(w: &str) -> bool {
    w.starts_with(is_ident_start) && w.chars().all(is_ident)
}

/// How deep the sdas and zasm converters follow includes when looking for macros.
pub(super) const MAX_DEPTH: usize = 8;

/// The macro a line `.macro NAME …` defines (sdas's form and cuasm's).
pub(super) fn dot_macro(line: &str) -> Option<&str> {
    let (word, rest) = line.trim().split_once([' ', '\t'])?;
    let name = rest.trim_start().split([' ', '\t', ',', ';']).next()?;
    (word.eq_ignore_ascii_case(".macro") && is_name(name)).then_some(name)
}

/// The end of the message for an unknown operation, when an included file could not be read.
pub(super) fn unread_hint(unread: &[String]) -> String {
    match unread.first() {
        Some(f) => format!(" (or a macro of {f}, which the converter could not read beside the source)"),
        None => String::new(),
    }
}

/// `b[s..e]` as a string.
pub(super) fn text(b: &[char], s: usize, e: usize) -> String {
    b[s..e].iter().collect()
}

/// The index of the first character at or after `i` (before `e`) that is not a space or a tab.
pub(super) fn skip_ws(b: &[char], mut i: usize, e: usize) -> usize {
    while i < e && matches!(b[i], ' ' | '\t') {
        i += 1;
    }
    i
}

/// cuasm's (C's) rank of a binary operator: higher binds tighter.
pub(super) fn c_rank(op: &str) -> u8 {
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

/// A byte as a cuasm character literal (escaped where cuasm has an escape), else in hex.
pub(super) fn char_lit(v: u32) -> String {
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

/// Bytes as one cuasm string, escaped where cuasm has an escape, else `\xHH`.
pub(super) fn string_lit(bytes: &[u32]) -> String {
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

/// `head ws op operands comment`, with the operands at their old column and the comment at its old column where
/// the text in front still fits.
pub(super) fn layout(head: &str, ws: &str, op: &str, ops: &str, ops_col: usize, b: &[char], comment: usize) -> String {
    let mut line = format!("{head}{ws}{op}");
    if !ops.is_empty() {
        let pad = ops_col.saturating_sub(line.chars().count()).max(1);
        line.push_str(&" ".repeat(pad));
        line.push_str(ops);
    }
    if comment < b.len() {
        let n = line.chars().count();
        let pad = comment.saturating_sub(n);
        let pad = if line.trim().is_empty() { pad } else { pad.max(1) };
        return format!("{line}{}{}", " ".repeat(pad), b[comment..].iter().collect::<String>());
    }
    line.trim_end().to_string()
}
