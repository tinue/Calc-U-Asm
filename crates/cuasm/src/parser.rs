//! One source line into a [`Line`]: an optional label and one statement (syntax §2.1).

use crate::diag::{Diagnostic, SourceId, Span};
use crate::expr::{BinOp, Expr, ExprKind, Func, Operand, UnOp};
use crate::lexer::{LexError, P, Tok, Token, lex_line, lex_line_ext};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataItem {
    Expr(Expr),
    Str(Vec<u8>, Span),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankOpt {
    pub key: String,
    pub key_span: Span,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dir {
    Cpu(String, Span),
    /// `.machine NAME, …`: each name (lower case) and where it stands.
    Machine(Vec<(String, Span)>),
    /// `.mem`, `.mem1`, `.mem2` `MODULE, …`: the slot, each module (lower case) and where it stands.
    Mem(crate::machine::Slot, Vec<(String, Span)>),
    Case(Expr, Expr),
    Org(Expr),
    Bank {
        name: String,
        name_span: Span,
        opts: Vec<BankOpt>,
    },
    Phase(Expr),
    Dephase,
    Include(String, Span),
    Incbin {
        path: String,
        path_span: Span,
        offset: Option<Expr>,
        len: Option<Expr>,
    },
    Db(Vec<DataItem>),
    Dw(Vec<Expr>),
    Ds(Expr, Option<Expr>),
    Assert(Expr, Option<String>),
    /// `.entry EXPR`: the run address of the loadable file.
    Entry(Expr),
    /// `.usage "TEXT"`: one line of how to start the program, its `{…}` values evaluated in pass 2.
    Usage(Vec<UsagePart>),
    /// `.breakpoint EXPR, …`: addresses where a debugger stops once, metadata only.
    Breakpoint(Vec<Expr>),
}

/// A piece of a `.usage` text: literal text, or a `{expr}` (hex) or `{expr:d}` (decimal) value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsagePart {
    Text(String),
    Value { expr: Expr, decimal: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Empty,
    /// `NAME = expr [@ bank]` or `NAME ?= expr`.
    Const {
        name: String,
        name_span: Span,
        expr: Expr,
        bank: Option<Expr>,
        default: bool,
    },
    /// A mnemonic (lower case) and its operands.
    Insn {
        mnem: String,
        span: Span,
        ops: Vec<Operand>,
    },
    /// A directive; `span` is the directive word.
    Dir {
        dir: Dir,
        span: Span,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub labels: Vec<Label>,
    pub body: Body,
}

impl Line {
    /// A line with nothing to assemble (a condition, a macro definition's line).
    pub fn empty() -> Line {
        Line { labels: Vec::new(), body: Body::Empty }
    }

    /// Calls `f` on every expression of the statement.
    pub fn for_each_expr(&self, f: &mut dyn FnMut(&Expr)) {
        match &self.body {
            Body::Empty => {}
            Body::Const { expr, bank, .. } => std::iter::once(expr).chain(bank).for_each(f),
            Body::Insn { ops, .. } => ops.iter().for_each(|o| o.for_each_expr(f)),
            Body::Dir { dir, .. } => match dir {
                Dir::Case(a, b) => [a, b].into_iter().for_each(f),
                Dir::Org(e) | Dir::Phase(e) | Dir::Assert(e, _) | Dir::Entry(e) => f(e),
                Dir::Bank { opts, .. } => opts.iter().for_each(|o| f(&o.value)),
                Dir::Incbin { offset, len, .. } => offset.iter().chain(len).for_each(f),
                Dir::Db(items) => items.iter().for_each(|i| {
                    if let DataItem::Expr(e) = i {
                        f(e)
                    }
                }),
                Dir::Dw(es) | Dir::Breakpoint(es) => es.iter().for_each(f),
                Dir::Ds(n, fill) => std::iter::once(n).chain(fill).for_each(f),
                Dir::Usage(parts) => parts.iter().for_each(|p| {
                    if let UsagePart::Value { expr, .. } = p {
                        f(expr)
                    }
                }),
                Dir::Cpu(..) | Dir::Machine(..) | Dir::Mem(..) | Dir::Dephase | Dir::Include(..) => {}
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub span: Span,
    pub msg: String,
}

impl From<ParseError> for Diagnostic {
    fn from(e: ParseError) -> Diagnostic {
        Diagnostic::error(Some(e.span), e.msg)
    }
}

#[rustfmt::skip] // one item per line otherwise: `".breakpoint"` is past the short-item width
pub const DIRECTIVES: &[&str] = &[
    ".cpu", ".machine", ".mem", ".mem1", ".mem2", ".case", ".org", ".bank", ".phase", ".dephase", ".include", ".incbin",
    ".db", ".byte", ".dw", ".word", ".ds", ".assert", ".entry", ".usage", ".breakpoint", ".if", ".elif", ".else",
    ".endif", ".ifdef", ".ifndef", ".macro", ".endm",
];

/// Whether `name` (any case) is one of [`DIRECTIVES`].
pub fn is_directive(name: &str) -> bool {
    DIRECTIVES.iter().any(|d| d.eq_ignore_ascii_case(name))
}

/// Directives whose names ROM sources already use as local labels (`.mem:`, `jrzp .mem` in the PC-1401's): only a
/// statement's first word is the directive, so as a label or a value they stay names.
const ALSO_LOCAL_NAMES: &[&str] = &[".mem", ".mem1", ".mem2"];

/// Whether `name` (any case) is a directive that cannot be a label or a value.
pub fn is_reserved_directive(name: &str) -> bool {
    is_directive(name) && !ALSO_LOCAL_NAMES.iter().any(|d| d.eq_ignore_ascii_case(name))
}

/// The condition directives (syntax §10), which the loader handles.
pub const COND_DIRECTIVES: &[&str] = &[".if", ".elif", ".else", ".endif", ".ifdef", ".ifndef"];

/// Old directives, mapped to the hint the error gives.
fn old_directive(word: &str) -> Option<&'static str> {
    Some(match word {
        "org" => "`.org`",
        "equ" | ".equ" => "`NAME = value`",
        "db" | "defb" | "defm" | ".ascii" | ".asciz" | ".fcb" => "`.db`",
        "dw" | "defw" | ".fdb" => "`.dw`",
        "ds" | "defs" | ".blkb" | ".rmb" => "`.ds`",
        "dl" => "`.case`",
        "include" | "#include" => "`.include \"file\"`",
        ".area" | ".globl" | ".module" | "end" | ".end" | "#target" | "#code" => return None,
        _ => return None,
    })
}

struct Cursor<'a> {
    toks: &'a [Token],
    pos: usize,
    source: SourceId,
    line: u32,
    line_len: u32,
}

type PResult<T> = Result<T, ParseError>;

impl<'a> Cursor<'a> {
    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos).map(|t| &t.tok)
    }

    fn peek_at(&self, n: usize) -> Option<&'a Tok> {
        self.toks.get(self.pos + n).map(|t| &t.tok)
    }

    fn span_of(&self, t: &Token) -> Span {
        Span::new(self.source, self.line, t.col, t.len)
    }

    /// Span of the current token, or of the end of the line.
    fn here(&self) -> Span {
        match self.toks.get(self.pos) {
            Some(t) => self.span_of(t),
            None => Span::new(self.source, self.line, self.line_len + 1, 1),
        }
    }

    fn prev_span(&self) -> Span {
        self.span_of(&self.toks[self.pos - 1])
    }

    fn next(&mut self) -> Option<&'a Token> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn at_end(&self) -> bool {
        self.pos >= self.toks.len()
    }

    fn is(&self, p: P) -> bool {
        self.peek() == Some(&Tok::Punct(p))
    }

    fn eat(&mut self, p: P) -> bool {
        if self.is(p) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn error<T>(&self, span: Span, msg: impl Into<String>) -> PResult<T> {
        Err(ParseError { span, msg: msg.into() })
    }

    fn expect(&mut self, p: P, what: &str) -> PResult<()> {
        if self.eat(p) { Ok(()) } else { self.error(self.here(), format!("expected `{}` {what}", p.text())) }
    }

    fn expect_end(&self) -> PResult<()> {
        if self.at_end() {
            Ok(())
        } else {
            self.error(
                self.here(),
                format!("unexpected {} at the end of the statement", describe(self.peek().unwrap())),
            )
        }
    }

    // ---- expressions: precedence climbing, C levels (syntax §2.4) ----

    pub fn expr(&mut self) -> PResult<Expr> {
        let cond = self.binary(0)?;
        if self.eat(P::Question) {
            let a = self.expr()?;
            self.expect(P::Colon, "in `c ? a : b`")?;
            let b = self.expr()?;
            let span = cond.span.to(b.span);
            return Ok(Expr { kind: ExprKind::Cond(Box::new(cond), Box::new(a), Box::new(b)), span });
        }
        Ok(cond)
    }

    fn binop(&self) -> Option<(BinOp, u8)> {
        let Some(Tok::Punct(p)) = self.peek() else { return None };
        Some(match p {
            P::OrOr => (BinOp::LogOr, 1),
            P::AndAnd => (BinOp::LogAnd, 2),
            P::Pipe => (BinOp::Or, 3),
            P::Caret => (BinOp::Xor, 4),
            P::Amp => (BinOp::And, 5),
            P::EqEq => (BinOp::Eq, 6),
            P::Ne => (BinOp::Ne, 6),
            P::Lt => (BinOp::Lt, 7),
            P::Le => (BinOp::Le, 7),
            P::Gt => (BinOp::Gt, 7),
            P::Ge => (BinOp::Ge, 7),
            P::Shl => (BinOp::Shl, 8),
            P::Shr => (BinOp::Shr, 8),
            P::Plus => (BinOp::Add, 9),
            P::Minus => (BinOp::Sub, 9),
            P::Star => (BinOp::Mul, 10),
            P::Slash => (BinOp::Div, 10),
            P::Percent => (BinOp::Rem, 10),
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8) -> PResult<Expr> {
        let mut lhs = self.unary()?;
        while let Some((op, prec)) = self.binop() {
            if prec <= min {
                break;
            }
            self.pos += 1;
            let rhs = self.binary(prec)?;
            let span = lhs.span.to(rhs.span);
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), span };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PResult<Expr> {
        let here = self.here();
        let op = match self.peek() {
            Some(Tok::Punct(P::Minus)) => Some(UnOp::Neg),
            Some(Tok::Punct(P::Plus)) => Some(UnOp::Plus),
            Some(Tok::Punct(P::Tilde)) => Some(UnOp::Not),
            Some(Tok::Punct(P::Bang)) => Some(UnOp::LogNot),
            _ => None,
        };
        if let Some(op) = op {
            self.pos += 1;
            let e = self.unary()?;
            let span = here.to(e.span);
            return Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), span });
        }
        self.primary()
    }

    fn primary(&mut self) -> PResult<Expr> {
        let here = self.here();
        let Some(t) = self.next() else {
            return self.error(here, "expected a value");
        };
        let kind = match &t.tok {
            Tok::Num(v) => ExprKind::Num(*v),
            Tok::Char(v) => ExprKind::Char(*v),
            Tok::Dollar => ExprKind::Dollar,
            Tok::Ident(name) => {
                if let Some(f) = Func::from_name(&name.to_ascii_lowercase())
                    && self.is(P::LParen)
                {
                    self.pos += 1;
                    let arg = self.expr()?;
                    self.expect(P::RParen, &format!("after the argument of `{}`", f.name()))?;
                    let span = here.to(self.prev_span());
                    return Ok(Expr { kind: ExprKind::Call(f, Box::new(arg)), span });
                }
                if name.starts_with('.') && is_reserved_directive(name) {
                    return self.error(here, format!("`{name}` is a directive, not a value"));
                }
                ExprKind::Sym(name.clone())
            }
            Tok::Punct(P::LParen) => {
                let inner = self.expr()?;
                self.expect(P::RParen, "to close `(`")?;
                let span = here.to(self.prev_span());
                return Ok(Expr { kind: ExprKind::Paren(Box::new(inner)), span });
            }
            Tok::Punct(P::Lt) => return self.error(here, "sdas `<x` is `lo(x)` here"),
            Tok::Punct(P::Gt) => return self.error(here, "sdas `>x` is `hi(x)` here"),
            Tok::Punct(P::Percent) => return self.error(here, "binary is written 0b1010 here (not `%1010`)"),
            Tok::Punct(P::Amp) => return self.error(here, "hex is written 0x7C here (not `&7C`)"),
            Tok::Str(_) => return self.error(here, "a string is not a value; it can only be a whole `.db` item"),
            other => return self.error(here, format!("expected a value, found {}", describe(other))),
        };
        Ok(Expr { kind, span: here })
    }

    // ---- operands ----

    fn operand(&mut self) -> PResult<Operand> {
        let here = self.here();
        if self.eat(P::Hash) {
            let inner = self.operand()?;
            let span = here.to(inner.span());
            return Ok(Operand::Hash(Box::new(inner), span));
        }
        let e = self.expr()?;
        Ok(match e.kind {
            ExprKind::Paren(inner) => Operand::Indirect(*inner, e.span),
            kind => Operand::Expr(Expr { kind, span: e.span }),
        })
    }

    /// Splits a `.usage` text into its parts: `{{` and `}}` are braces, `{expr}` a hex value, `{expr:d}` a decimal
    /// one. `span` is the string's; a value's expression gets its place inside it (exact unless an escape comes
    /// before it).
    fn usage_parts(&self, text: &str, span: Span) -> PResult<Vec<UsagePart>> {
        let err = |msg: String| ParseError { span, msg };
        let mut parts = Vec::new();
        let mut lit = String::new();
        let mut rest = text;
        let mut at = 0; // byte offset of `rest` in `text`
        while let Some(i) = rest.find(['{', '}']) {
            lit.push_str(&rest[..i]);
            let (c, after) = (&rest[i..i + 1], &rest[i + 1..]);
            if after.starts_with(c) {
                lit.push_str(c);
                at += i + 2;
                rest = &after[1..];
                continue;
            }
            if c == "}" {
                return Err(err("`}` without `{` in the `.usage` text (write `}}` for a brace)".into()));
            }
            let Some(end) = after.find('}') else {
                return Err(err("unclosed `{` in the `.usage` text (write `{{` for a brace)".into()));
            };
            let inner = &after[..end];
            let (expr_text, format) = split_format(inner);
            let decimal = match format.map(str::trim) {
                None | Some("x") => false,
                Some("d") => true,
                Some(f) => {
                    return Err(err(format!("unknown format `:{f}` in `{{{inner}}}`: `:d` (decimal) or none (hex)")));
                }
            };
            if expr_text.trim().is_empty() {
                return Err(err(format!("`{{{inner}}}` has no value in the `.usage` text")));
            }
            if !lit.is_empty() {
                parts.push(UsagePart::Text(std::mem::take(&mut lit)));
            }
            let internal = self.source >= crate::asm::VIRTUAL;
            let shift = span.col + 1 + (at + i + 1) as u32; // the quote, then the text up to and with `{`
            let mut toks = lex_line_ext(expr_text, internal).map_err(|LexError { col, len, msg }| ParseError {
                span: Span::new(self.source, self.line, col - 1 + shift, len),
                msg,
            })?;
            for t in &mut toks {
                t.col += shift - 1;
            }
            let end_col = shift + expr_text.trim_end().len() as u32;
            let mut c = Cursor { toks: &toks, pos: 0, source: self.source, line: self.line, line_len: end_col - 1 };
            let expr = c.expr()?;
            c.expect_end()?;
            parts.push(UsagePart::Value { expr, decimal });
            at += i + 1 + end + 1;
            rest = &after[end + 1..];
        }
        lit.push_str(rest);
        if !lit.is_empty() {
            parts.push(UsagePart::Text(lit));
        }
        Ok(parts)
    }

    fn string(&mut self, what: &str) -> PResult<(String, Span)> {
        let here = self.here();
        match self.next().map(|t| &t.tok) {
            Some(Tok::Str(bytes)) => Ok((String::from_utf8_lossy(bytes).into_owned(), here)),
            _ => self.error(here, format!("expected {what} in quotes")),
        }
    }

    fn name(&mut self, what: &str) -> PResult<(String, Span)> {
        let here = self.here();
        match self.next().map(|t| &t.tok) {
            Some(Tok::Ident(n)) => Ok((n.clone(), here)),
            _ => self.error(here, format!("expected {what}")),
        }
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        let mut v = vec![item(self)?];
        while self.eat(P::Comma) {
            v.push(item(self)?);
        }
        Ok(v)
    }

    fn directive(&mut self, word: &str, span: Span) -> PResult<Dir> {
        let dir = match word {
            ".cpu" => {
                let (n, s) = self.name("a CPU name")?;
                Dir::Cpu(n.to_ascii_lowercase(), s)
            }
            ".machine" => Dir::Machine(self.list(|c| {
                let (n, s) = c.name("a machine name")?;
                Ok((n.to_ascii_lowercase(), s))
            })?),
            ".mem" | ".mem1" | ".mem2" => {
                let slot = crate::machine::Slot::ALL.into_iter().find(|s| word[1..] == *s.name()).expect("matched");
                Dir::Mem(
                    slot,
                    self.list(|c| {
                        let (n, s) = c.name("a module name, e.g. ce161")?;
                        Ok((n.to_ascii_lowercase(), s))
                    })?,
                )
            }
            ".case" => {
                let k = self.expr()?;
                self.expect(P::Comma, "between the key and the address")?;
                Dir::Case(k, self.expr()?)
            }
            ".org" => Dir::Org(self.expr()?),
            ".bank" => {
                let (name, name_span) = self.name("a bank name")?;
                let mut opts = Vec::new();
                while self.eat(P::Comma) {
                    let (key, key_span) = self.name("an option: size=, fill=, base= or number=")?;
                    self.expect(P::Assign, "after the option name")?;
                    opts.push(BankOpt { key: key.to_ascii_lowercase(), key_span, value: self.expr()? });
                }
                Dir::Bank { name, name_span, opts }
            }
            ".phase" => Dir::Phase(self.expr()?),
            ".dephase" => Dir::Dephase,
            ".include" => {
                let (p, s) = self.string("a file name")?;
                Dir::Include(p, s)
            }
            ".incbin" => {
                let (path, path_span) = self.string("a file name")?;
                let offset = if self.eat(P::Comma) { Some(self.expr()?) } else { None };
                let len = if offset.is_some() && self.eat(P::Comma) { Some(self.expr()?) } else { None };
                Dir::Incbin { path, path_span, offset, len }
            }
            ".db" | ".byte" => Dir::Db(self.list(|c| {
                let here = c.here();
                if let Some(Tok::Str(s)) = c.peek()
                    && matches!(c.peek_at(1), None | Some(Tok::Punct(P::Comma)))
                {
                    c.pos += 1;
                    return Ok(DataItem::Str(s.clone(), here));
                }
                Ok(DataItem::Expr(c.expr()?))
            })?),
            ".dw" | ".word" => Dir::Dw(self.list(|c| c.expr())?),
            ".ds" => {
                let n = self.expr()?;
                let fill = if self.eat(P::Comma) { Some(self.expr()?) } else { None };
                Dir::Ds(n, fill)
            }
            ".assert" => {
                let e = self.expr()?;
                let msg = if self.eat(P::Comma) { Some(self.string("a message")?.0) } else { None };
                Dir::Assert(e, msg)
            }
            ".entry" => Dir::Entry(self.expr()?),
            ".breakpoint" => Dir::Breakpoint(self.list(|c| c.expr())?),
            ".usage" => {
                let (text, span) = self.string("the text")?;
                Dir::Usage(self.usage_parts(&text, span)?)
            }
            _ => return self.error(span, format!("unknown directive `{word}`")),
        };
        Ok(dir)
    }
}

/// A `.usage` value's text and its format after the colon, if any. `{c ? a : b}` has a colon of its own: the format's
/// is a colon more than there are `?`.
pub(crate) fn split_format(inner: &str) -> (&str, Option<&str>) {
    match inner.rfind(':') {
        Some(k) if inner.matches(':').count() > inner.matches('?').count() => (&inner[..k], Some(&inner[k + 1..])),
        _ => (inner, None),
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Ident(n) => format!("`{n}`"),
        Tok::Num(v) => format!("number {v}"),
        Tok::Char(_) => "character literal".into(),
        Tok::Str(_) => "string".into(),
        Tok::Dollar => "`$`".into(),
        Tok::Punct(p) => format!("`{}`", p.text()),
    }
}

/// Parses an expression on its own (for `-D NAME=value`): a literal, maybe negative or computed.
pub fn parse_expr_text(text: &str) -> Result<Expr, String> {
    let toks = lex_line(text).map_err(|e| e.msg)?;
    let mut c = Cursor { toks: &toks, pos: 0, source: 0, line: 1, line_len: text.len() as u32 };
    let e = c.expr().map_err(|e| e.msg)?;
    c.expect_end().map_err(|e| e.msg)?;
    Ok(e)
}

#[cfg(test)]
pub fn parse_line(text: &str, source: SourceId, line: u32) -> Result<Line, ParseError> {
    parse_line_ext(text, source, line, false)
}

/// `internal`: a line of a macro expansion (names may hold an expansion's scope).
pub fn parse_line_ext(text: &str, source: SourceId, line: u32, internal: bool) -> Result<Line, ParseError> {
    let toks = lex_line_ext(text, internal)
        .map_err(|LexError { col, len, msg }| ParseError { span: Span::new(source, line, col, len), msg })?;
    let mut c = Cursor { toks: &toks, pos: 0, source, line, line_len: text.trim_end().len() as u32 };
    let mut labels = Vec::new();
    while let (Some(Tok::Ident(name)), Some(Tok::Punct(P::Colon))) = (c.peek(), c.peek_at(1)) {
        let span = c.here();
        if is_reserved_directive(name) {
            return c.error(span, format!("`{name}` is a directive, not a label"));
        }
        labels.push(Label { name: name.clone(), span });
        c.pos += 2;
    }
    if c.at_end() {
        return Ok(Line { labels, body: Body::Empty });
    }
    let here = c.here();
    let Some(Tok::Ident(word)) = c.peek() else {
        return c.error(
            here,
            format!("expected a label, an instruction or a directive, found {}", describe(c.peek().unwrap())),
        );
    };
    let word = word.clone();
    c.pos += 1;
    let lower = word.to_ascii_lowercase();

    // NAME = expr [@ bank]   |   NAME ?= expr
    if c.is(P::Assign) || c.is(P::QAssign) {
        if !labels.is_empty() {
            return c.error(here, "a constant cannot share its line with a label");
        }
        let default = c.is(P::QAssign);
        c.pos += 1;
        let expr = c.expr()?;
        let bank = if c.eat(P::At) {
            if default {
                return c.error(c.prev_span(), "a `?=` constant has no bank");
            }
            Some(c.expr()?)
        } else {
            None
        };
        c.expect_end()?;
        return Ok(Line { labels, body: Body::Const { name: word, name_span: here, expr, bank, default } });
    }
    // sdas/zasm `NAME .equ value`, `NAME EQU value`
    if let Some(Tok::Ident(next)) = c.peek()
        && matches!(next.to_ascii_lowercase().as_str(), "equ" | ".equ")
    {
        return c.error(c.here(), format!("a constant is written `{word} = value`"));
    }

    if lower.starts_with('.') {
        if !is_directive(&lower) {
            if let Some(hint) = old_directive(&lower) {
                return c.error(here, format!("`{word}` is {hint} here"));
            }
            if c.at_end() {
                return c.error(here, format!("unknown directive `{word}`; a local label ends in a colon: `{word}:`"));
            }
            return c.error(here, format!("unknown directive `{word}`"));
        }
        let dir = c.directive(&lower, here)?;
        c.expect_end()?;
        return Ok(Line { labels, body: Body::Dir { dir, span: here } });
    }
    if let Some(hint) = old_directive(&lower)
        && !c.is(P::Colon)
    {
        return c.error(here, format!("`{word}` is {hint} here"));
    }

    // An instruction. A name followed by an operand but no colon in column 1 was probably meant as a label.
    let mut ops = Vec::new();
    if !c.at_end() {
        ops = c.list(|c| c.operand())?;
    }
    c.expect_end()?;
    Ok(Line { labels, body: Body::Insn { mnem: lower, span: here, ops } })
}

/// The index of the token after a line's leading `label:` pairs.
pub fn label_end(toks: &[Token]) -> usize {
    let mut w = 0;
    while let (Some(Tok::Ident(_)), Some(Tok::Punct(P::Colon))) =
        (toks.get(w).map(|t| &t.tok), toks.get(w + 1).map(|t| &t.tok))
    {
        w += 2;
    }
    w
}

/// Whether the word at `word` is followed by `=` or `?=` (a constant, never a call).
pub fn defines_const(toks: &[Token], word: usize) -> bool {
    matches!(toks.get(word + 1).map(|t| &t.tok), Some(Tok::Punct(P::Assign | P::QAssign)))
}

/// A lexed line and the index of its statement word (the first token after any `label:` pairs), when that
/// token is a name. None when the line does not lex or has no such word.
pub struct Head {
    pub toks: Vec<Token>,
    pub word: usize,
}

impl Head {
    pub fn of(text: &str, internal: bool) -> Option<Head> {
        let toks = lex_line_ext(text, internal).ok()?;
        let w = label_end(&toks);
        matches!(toks.get(w).map(|t| &t.tok), Some(Tok::Ident(_))).then_some(Head { toks, word: w })
    }

    pub fn word(&self) -> &str {
        match &self.toks[self.word].tok {
            Tok::Ident(n) => n,
            _ => "",
        }
    }

    /// The statement word in lower case.
    pub fn lower(&self) -> String {
        self.word().to_ascii_lowercase()
    }

    /// Whether the word is followed by `=` or `?=` (a constant, never a call).
    pub fn is_const(&self) -> bool {
        defines_const(&self.toks, self.word)
    }

    pub fn word_span(&self, source: SourceId, line: u32) -> Span {
        let t = &self.toks[self.word];
        Span::new(source, line, t.col, t.len)
    }

    /// From the word to the last token.
    pub fn stmt_span(&self, source: SourceId, line: u32) -> Span {
        let t = &self.toks[self.word];
        let last = self.toks.last().unwrap_or(t);
        Span::new(source, line, t.col, last.col + last.len - t.col)
    }

    fn cursor(&self, source: SourceId, line: u32, text: &str) -> Cursor<'_> {
        Cursor { toks: &self.toks, pos: self.word + 1, source, line, line_len: text.trim_end().len() as u32 }
    }

    fn no_label(&self, source: SourceId, line: u32, what: &str) -> Result<(), ParseError> {
        if self.word == 0 {
            return Ok(());
        }
        let t = &self.toks[0];
        Err(ParseError {
            span: Span::new(source, line, t.col, t.len),
            msg: format!("`{what}` stands alone: no label on its line"),
        })
    }
}

/// A condition directive (syntax §10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    /// `.if` or `.elif` and its expression.
    Expr(Expr),
    Else,
    Endif,
    /// `.ifdef` (false) or `.ifndef` (true), and the name.
    Ifdef(bool, String, Span),
}

/// Parses a line whose word is one of [`COND_DIRECTIVES`].
pub fn parse_cond(h: &Head, text: &str, source: SourceId, line: u32) -> Result<Cond, ParseError> {
    let word = h.lower();
    h.no_label(source, line, &word)?;
    let mut c = h.cursor(source, line, text);
    let cond = match word.as_str() {
        ".if" | ".elif" => Cond::Expr(c.expr()?),
        ".else" => Cond::Else,
        ".endif" => Cond::Endif,
        _ => {
            let (n, s) = c.name("a name")?;
            Cond::Ifdef(word == ".ifndef", n, s)
        }
    };
    c.expect_end()?;
    Ok(cond)
}

/// `.macro NAME [param {, param}]`: the name and the parameters, with their spans.
pub type MacroHead = ((String, Span), Vec<(String, Span)>);

pub fn parse_macro_head(h: &Head, text: &str, source: SourceId, line: u32) -> Result<MacroHead, ParseError> {
    h.no_label(source, line, ".macro")?;
    let mut c = h.cursor(source, line, text);
    let plain = |c: &mut Cursor, what: &str| -> PResult<(String, Span)> {
        let (n, s) = c.name(what)?;
        if n.contains('.') {
            return c.error(s, format!("`{n}`: {what} has no `.`"));
        }
        Ok((n, s))
    };
    let name = plain(&mut c, "a macro name")?;
    let mut params = Vec::new();
    if !c.at_end() {
        params = c.list(|c| plain(c, "a parameter name"))?;
    }
    c.expect_end()?;
    Ok((name, params))
}

/// `.endm`: no label, nothing after it.
pub fn parse_endm(h: &Head, text: &str, source: SourceId, line: u32) -> Result<(), ParseError> {
    h.no_label(source, line, ".endm")?;
    h.cursor(source, line, text).expect_end()
}

/// The arguments of a macro call: token index ranges after the word, split at commas outside `( )`.
pub fn macro_args(h: &Head) -> Vec<std::ops::Range<usize>> {
    let from = h.word + 1;
    if from >= h.toks.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let (mut start, mut depth) = (from, 0i32);
    for (i, t) in h.toks.iter().enumerate().skip(from) {
        match t.tok {
            Tok::Punct(P::LParen) => depth += 1,
            Tok::Punct(P::RParen) => depth -= 1,
            Tok::Punct(P::Comma) if depth <= 0 => {
                out.push(start..i);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(start..h.toks.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Line {
        parse_line(s, 0, 1).unwrap()
    }

    fn perr(s: &str) -> String {
        parse_line(s, 0, 1).unwrap_err().msg
    }

    fn val(s: &str) -> i64 {
        crate::parse_value(s).unwrap()
    }

    #[test]
    fn precedence() {
        assert_eq!(val("1 + 2 * 3"), 7);
        assert_eq!(val("(1 + 2) * 3"), 9);
        assert_eq!(val("1 << 2 + 1"), 8);
        assert_eq!(val("1 | 2 & 3"), 3);
        assert_eq!(val("1 + 1 == 2"), 1);
        assert_eq!(val("-2 * -3"), 6);
        assert_eq!(val("~0 & 0xFF"), 255);
        assert_eq!(val("0 ? 1 : 1 ? 2 : 3"), 2);
        assert_eq!(val("1 && 0 + 1"), 1);
        assert_eq!(val("10 - 3 - 2"), 5);
    }

    #[test]
    fn statements() {
        let l = p("START:  lp  XREG + 23 ; c");
        assert_eq!(l.labels[0].name, "START");
        let Body::Insn { mnem, ops, .. } = l.body else { panic!() };
        assert_eq!(mnem, "lp");
        assert_eq!(ops.len(), 1);

        let Body::Const { name, bank, default, .. } = p("B3RDSK = 0x4008 @ 3").body else { panic!() };
        assert_eq!((name.as_str(), bank.is_some(), default), ("B3RDSK", true, false));
        assert!(matches!(p("ENTRY ?= 0x40C5").body, Body::Const { default: true, .. }));
        assert!(matches!(p(".loop:").body, Body::Empty));
        assert!(matches!(p("NOP").body, Body::Insn { .. }));
        assert!(matches!(p("   ").body, Body::Empty));
    }

    #[test]
    fn operands() {
        let Body::Insn { ops, .. } = p("ld a, (ix + 0x12)").body else { panic!() };
        assert!(matches!(ops[1], Operand::Indirect(..)));
        let Body::Insn { ops, .. } = p("ld a, (1 + 2) * 3").body else { panic!() };
        assert!(matches!(ops[1], Operand::Expr(..)));
        let Body::Insn { ops, .. } = p("ani #(L), 0x0F").body else { panic!() };
        assert!(matches!(&ops[0], Operand::Hash(inner, _) if matches!(**inner, Operand::Indirect(..))));
        let Body::Insn { ops, .. } = p("ex af, af'").body else { panic!() };
        assert_eq!(ops.len(), 2);
    }

    #[test]
    fn directives() {
        let Body::Dir { dir: Dir::Db(items), .. } = p(r#".db "Hello\r", 0, 'A' + 1"#).body else { panic!() };
        assert_eq!(items.len(), 3);
        assert!(matches!(items[0], DataItem::Str(..)));
        let Body::Dir { dir: Dir::Bank { name, opts, .. }, .. } = p(".bank ROM, size=0x4000, fill=0").body else {
            panic!()
        };
        assert_eq!((name.as_str(), opts.len()), ("ROM", 2));
        assert!(matches!(p(".include \"PC1403.inc\"").body, Body::Dir { dir: Dir::Include(..), .. }));
        assert!(matches!(p(".INCBIN \"f\", 2, 3").body, Body::Dir { dir: Dir::Incbin { len: Some(_), .. }, .. }));
    }

    #[test]
    fn old_forms_are_named() {
        assert_eq!(perr("  ORG $4000"), "hex is written 0x4000 here; `$` is the current address");
        assert_eq!(perr("  ORG 0x4000"), "`ORG` is `.org` here");
        assert_eq!(perr("X EQU 3"), "a constant is written `X = value`");
        assert_eq!(perr("X .equ 3"), "a constant is written `X = value`");
        assert_eq!(perr("  defb 1"), "`defb` is `.db` here");
        assert_eq!(perr("  .ascii \"x\""), "`.ascii` is `.db` here");
        assert_eq!(perr("  ldi xh, >R_GROW"), "sdas `>x` is `hi(x)` here");
        assert_eq!(perr("  .db %1010"), "binary is written 0b1010 here (not `%1010`)");
        assert_eq!(perr("  .db 1 2"), "unexpected number 2 at the end of the statement");
        assert_eq!(perr(".foo"), "unknown directive `.foo`; a local label ends in a colon: `.foo:`");
        assert_eq!(perr(".org: nop"), "`.org` is a directive, not a label");
        assert_eq!(perr("  .db \"ab\" + 1"), "a string is not a value; it can only be a whole `.db` item");
    }
}
