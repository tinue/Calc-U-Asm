//! Source positions and diagnostics.

use std::collections::HashSet;
use std::fmt::Write as _;

/// Index of a source file in [`crate::Assembly::sources`].
pub type SourceId = u32;

/// A place in a source: 1-based line and column (in bytes), and a length for the caret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub source: SourceId,
    pub line: u32,
    pub col: u32,
    pub len: u32,
}

impl Span {
    pub fn new(source: SourceId, line: u32, col: u32, len: u32) -> Span {
        Span { source, line, col, len }
    }

    /// The span from the start of `self` to the end of `other` (same line).
    pub fn to(self, other: Span) -> Span {
        if other.source != self.source || other.line != self.line {
            return self;
        }
        let end = (other.col + other.len).max(self.col + self.len);
        Span { len: end - self.col, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Note,
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Note => "note",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub span: Option<Span>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    /// None for diagnostics about the whole run (a `-D` nobody used, no output).
    pub span: Option<Span>,
    pub message: String,
    pub notes: Vec<Note>,
}

impl Diagnostic {
    pub fn error(span: Option<Span>, message: impl Into<String>) -> Diagnostic {
        Diagnostic { severity: Severity::Error, span, message: message.into(), notes: Vec::new() }
    }

    pub fn warning(span: Option<Span>, message: impl Into<String>) -> Diagnostic {
        Diagnostic { severity: Severity::Warning, span, message: message.into(), notes: Vec::new() }
    }

    pub fn with_note(mut self, span: Option<Span>, message: impl Into<String>) -> Diagnostic {
        self.notes.push(Note { span, message: message.into() });
        self
    }

    /// GCC style: `file:line:col: error: message`, the source line and a caret, then the notes the same way.
    pub fn render(&self, sources: &[crate::SourceFile]) -> String {
        let mut out = String::new();
        render_one(&mut out, sources, self.span, self.severity.as_str(), &self.message);
        for n in &self.notes {
            render_one(&mut out, sources, n.span, "note", &n.message);
        }
        out
    }
}

fn render_one(out: &mut String, sources: &[crate::SourceFile], span: Option<Span>, kind: &str, message: &str) {
    let Some(span) = span else {
        let _ = writeln!(out, "cuasm: {kind}: {message}");
        return;
    };
    let file = sources.get(span.source as usize);
    let path = file.map(|f| f.path.as_str()).unwrap_or("?");
    let _ = writeln!(out, "{path}:{}:{}: {kind}: {message}", span.line, span.col);
    let Some(text) = file.and_then(|f| f.text.lines().nth(span.line as usize - 1)) else {
        return;
    };
    let text = text.trim_end_matches('\r');
    let _ = writeln!(out, "{:>5} | {text}", span.line);
    // The caret keeps the tabs of the line before it, so it lines up in any tab width.
    let mut pad = String::new();
    for (i, c) in text.char_indices() {
        if i + 1 >= span.col as usize {
            break;
        }
        pad.push(if c == '\t' { '\t' } else { ' ' });
    }
    let width = span.len.max(1) as usize;
    let _ = writeln!(out, "      | {pad}^{}", "~".repeat(width - 1));
}

/// Collects diagnostics: drops exact repeats and stops recording errors after `max_errors`.
pub(crate) struct Diags {
    pub list: Vec<Diagnostic>,
    seen: HashSet<(Option<Span>, String)>,
    errors: usize,
    max_errors: usize,
    truncated: bool,
}

impl Diags {
    pub fn new(max_errors: usize) -> Diags {
        Diags { list: Vec::new(), seen: HashSet::new(), errors: 0, max_errors: max_errors.max(1), truncated: false }
    }

    pub fn push(&mut self, d: Diagnostic) {
        if !self.seen.insert((d.span, d.message.clone())) {
            return;
        }
        if d.severity == Severity::Error {
            if self.errors >= self.max_errors {
                if !self.truncated {
                    self.truncated = true;
                    // A note: the summary's count is the errors shown.
                    self.list.push(Diagnostic {
                        severity: Severity::Note,
                        span: None,
                        message: format!("too many errors; stopped reporting after {}", self.max_errors),
                        notes: Vec::new(),
                    });
                }
                return;
            }
            self.errors += 1;
        }
        self.list.push(d);
    }

    pub fn has_errors(&self) -> bool {
        self.errors > 0
    }

    /// The value, or None with the error recorded.
    pub fn take<T, E: Into<Diagnostic>>(&mut self, r: Result<T, E>) -> Option<T> {
        r.map_err(|e| self.push(e.into())).ok()
    }

    pub fn error(&mut self, span: Span, message: impl Into<String>) {
        self.push(Diagnostic::error(Some(span), message));
    }

    pub fn warning(&mut self, span: Span, message: impl Into<String>) {
        self.push(Diagnostic::warning(Some(span), message));
    }
}
