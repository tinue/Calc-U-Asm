//! `cuasm convert`: rewrites a source in an old assembler's dialect into cuasm syntax (PLAN §8.2).
//!
//! A converter covers the subset of its dialect that the corpora and user programs use, and refuses the rest
//! with a line and column, so nothing is converted by guess. Comments are kept verbatim, and so is the column of
//! each comment wherever the converted code still fits in front of it. One line in gives one line out, so line
//! numbers do not move.

use crate::{Diagnostic, Span};

mod sc61;
mod sdas;

/// The converted text and the remarks worth reading (nothing was refused).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub text: String,
    /// Remarks, at places in source 0 (the input).
    pub warnings: Vec<Diagnostic>,
}

/// The dialects `convert` knows, by `--from` name.
pub const DIALECTS: [&str; 2] = ["sc61", "sdas"];

/// Converts `text` from the dialect `from`. On refusal, every refused line is reported, at its place in source 0
/// (the input); a refusal of the whole input has no place.
pub fn convert(from: &str, text: &str) -> Result<Conversion, Vec<Diagnostic>> {
    match from {
        "sc61" => sc61::convert(text),
        "sdas" => sdas::convert(text),
        "zasm" => Err(vec![Diagnostic::error(None, "converting from zasm arrives with milestone M3")]),
        _ => Err(vec![Diagnostic::error(None, format!("unknown dialect `{from}`; known: {}", DIALECTS.join(", ")))]),
    }
}

pub(super) struct Line<'a> {
    pub no: u32,
    pub errors: &'a mut Vec<Diagnostic>,
    pub warnings: &'a mut Vec<Diagnostic>,
}

impl Line<'_> {
    pub fn at(&self, col: usize) -> Option<Span> {
        Some(Span::new(0, self.no, col as u32 + 1, 1))
    }
    pub fn refuse(&mut self, col: usize, msg: impl Into<String>) {
        self.errors.push(Diagnostic::error(self.at(col), msg));
    }
    pub fn warn(&mut self, col: usize, msg: impl Into<String>) {
        self.warnings.push(Diagnostic::warning(self.at(col), msg));
    }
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
