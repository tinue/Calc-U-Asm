//! `cuasm convert`: rewrites a source in an old assembler's dialect into cuasm syntax (PLAN §8.2).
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

/// Converts `text` from the dialect `from`. On refusal, every refused line is reported, at its place in source 0
/// (the input); a refusal of the whole input has no place.
pub fn convert(from: &str, text: &str) -> Result<Conversion, Vec<Diagnostic>> {
    convert_with(from, text, &|_| None)
}

/// [`convert`], with a reader of the files the source includes (by the name the source gives): the tasm
/// converter reads the `#define`s in them (a file it cannot read is reported as a warning), the zasm converter
/// their far-call macros (a call becomes `farcall NAME`).
pub fn convert_with(
    from: &str,
    text: &str,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Conversion, Vec<Diagnostic>> {
    match from {
        "tasm" => tasm::convert(text, read),
        "sc61" => sc61::convert(text),
        "sdas" => sdas::convert(text),
        "zasm" => zasm::convert(text, read),
        _ => Err(vec![Diagnostic::error(None, format!("unknown dialect `{from}`; known: {}", DIALECTS.join(", ")))]),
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
