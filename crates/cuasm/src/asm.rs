//! The passes (PLAN §5).
//!
//! - **load**: read the main source and its includes into one flat list of lines (one statement each), make
//!   local names full, register every symbol definition, pick the CPU.
//! - **pass 1**: sizes (from shapes), addresses, outputs, labels. Values needed here must be defined earlier.
//! - **pass 2**: evaluate and encode, write the bytes.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::cpu::{self, Cpu, Endian, Env, InsnError};
use crate::diag::{Diagnostic, Diags, Note, SourceId, Span};
use crate::expr::{BinOp, Expr, ExprKind, Func, Operand, UnOp};
use crate::lexer::Tok;
use crate::parser::{
    Body, COND_DIRECTIVES, Cond, DIRECTIVES, DataItem, Dir, Head, Line, MacroHead, macro_args, parse_cond, parse_endm,
    parse_line_ext, parse_macro_head,
};
use crate::{
    ADDRESS_LIMIT, Assembly, LineRecord, Options, Output, Phase, Resolver, Row, SourceFile, Symbol, SymbolKind, md5,
};

const MAX_INCLUDE_DEPTH: usize = 32;
const MAX_MACRO_DEPTH: usize = 32;
const MAX_EXPANDED_LINES: usize = 1_000_000;
/// Source ids from here on name a macro expansion (`Asm::expansions`), whose lines are its expanded text.
const VIRTUAL: SourceId = 1 << 31;

struct FlatLine {
    src: SourceId,
    line: u32,
    /// None when the line did not parse (its error is already reported).
    parsed: Option<Line>,
    marker: Option<String>,
    /// `.incbin` contents, read during load.
    incbin: Option<Vec<u8>>,
    /// A line of a branch not taken (syntax §10).
    skipped: bool,
    /// A condition's value, 0 or 1, when it was evaluated.
    cond: Option<i64>,
    /// The line calls a macro: its expansion follows.
    call: bool,
}

/// An open `.if` while lines are read.
struct CondFrame {
    span: Span,
    word: String,
    /// The lines around the `.if` are assembled.
    parent: bool,
    /// The current branch is assembled.
    active: bool,
    /// A branch was taken (or the condition failed): later branches are not.
    taken: bool,
    seen_else: bool,
}

/// A `.macro` whose body is being read.
struct MacroDef {
    head: Option<MacroHead>,
    span: Span,
    body: Vec<(String, SourceId, u32)>,
    /// Open conditions in the body.
    depth: i32,
    ok: bool,
}

struct Macro {
    params: Vec<String>,
    /// The body lines: text, file and line.
    body: Vec<(String, SourceId, u32)>,
    /// The name at the definition.
    span: Span,
    /// Expansions so far: the N of `NAME#N.local`.
    count: u32,
}

/// One expansion of a macro call. Its lines have the source id `VIRTUAL | index`.
struct Expansion {
    name: String,
    /// The call statement (in a file, or in an outer expansion).
    call: Span,
    /// Expanded text, and the body line it comes from.
    lines: Vec<(String, SourceId, u32)>,
    /// 1 for a call in a file, 2 for a call inside that expansion …
    depth: u32,
}

/// Replaces every name token equal to a parameter with its argument, outside strings and comments.
fn substitute(text: &str, params: &[String], args: &[String]) -> String {
    let Ok(toks) = crate::lexer::lex_line(text) else { return text.to_string() };
    let mut out = String::new();
    let mut at = 0;
    for t in &toks {
        if let Tok::Ident(n) = &t.tok
            && let Some(k) = params.iter().position(|p| p == n)
        {
            let a = t.col as usize - 1;
            out.push_str(&text[at..a]);
            out.push_str(&args[k]);
            at = a + t.len as usize;
        }
    }
    out.push_str(&text[at..]);
    out
}

#[derive(Default)]
struct SymDef {
    name: String,
    kind: Option<SymbolKind>,
    stmt: usize,
    span: Span,
    // labels (pass 1): run address and output; the output's bank number and name
    label: Option<(i64, usize)>,
    label_bank: Option<i64>,
    label_bank_name: Option<String>,
    // constants
    expr: Option<Expr>,
    bank_expr: Option<Expr>,
    /// `$` where the constant is defined (pass 1).
    dollar: Cell<Option<i64>>,
    /// Further definitions of the same constant: (stmt, expr, span). They must give the same value.
    dups: Vec<(usize, Expr, Span)>,
    cache: Cell<Option<i64>>,
    busy: Cell<bool>,
}

struct Symbols {
    defs: Vec<SymDef>,
    index: HashMap<String, usize>,
    /// `-D` names a condition read.
    used_defines: RefCell<HashSet<String>>,
}

/// How an expression is evaluated: `$`, and in pass 1 the last statement whose symbols may be used. `load`: a
/// condition, decided while the source is read (syntax §10), with the `-D` values.
#[derive(Clone, Copy)]
struct Ctx<'d> {
    dollar: i64,
    limit: Option<usize>,
    load: Option<&'d [(String, i64)]>,
}

type EResult = Result<i64, Diagnostic>;

fn overflow(span: Span) -> Diagnostic {
    Diagnostic::error(Some(span), "arithmetic overflow (values are 64-bit)")
}

impl Symbols {
    fn get(&self, name: &str) -> Option<&SymDef> {
        self.index.get(name).map(|&i| &self.defs[i])
    }

    fn eval(&self, e: &Expr, cx: Ctx) -> EResult {
        let span = e.span;
        Ok(match &e.kind {
            ExprKind::Num(v) | ExprKind::Char(v) => *v,
            ExprKind::Dollar if cx.load.is_some() => {
                return Err(Diagnostic::error(
                    Some(span),
                    "`$` cannot be used in a condition; check addresses with `.assert`",
                ));
            }
            ExprKind::Dollar => cx.dollar,
            ExprKind::Paren(a) => self.eval(a, cx)?,
            ExprKind::Sym(name) => self.value_of(name, span, cx)?,
            ExprKind::Unary(op, a) => {
                let v = self.eval(a, cx)?;
                match op {
                    UnOp::Neg => v.checked_neg().ok_or_else(|| overflow(span))?,
                    UnOp::Plus => v,
                    UnOp::Not => !v,
                    UnOp::LogNot => (v == 0) as i64,
                }
            }
            ExprKind::Binary(op, a, b) => {
                let x = self.eval(a, cx)?;
                // `&&` and `||` do not evaluate their right side when the left decides.
                match op {
                    BinOp::LogAnd if x == 0 => return Ok(0),
                    BinOp::LogOr if x != 0 => return Ok(1),
                    _ => {}
                }
                let y = self.eval(b, cx)?;
                binary(*op, x, y, span, b.span)?
            }
            ExprKind::Cond(c, a, b) => {
                if self.eval(c, cx)? != 0 {
                    self.eval(a, cx)?
                } else {
                    self.eval(b, cx)?
                }
            }
            ExprKind::Call(f, a) => match f {
                Func::Lo => self.eval(a, cx)? & 0xFF,
                Func::Hi => (self.eval(a, cx)? >> 8) & 0xFF,
                Func::Bank => {
                    let Some(name) = a.as_sym() else {
                        return Err(Diagnostic::error(Some(a.span), "`bank()` takes a symbol"));
                    };
                    self.bank_of(name, a.span, cx)?
                        .ok_or_else(|| Diagnostic::error(Some(a.span), format!("{name} has no bank")))?
                }
                Func::HasBank => {
                    let Some(name) = a.as_sym() else {
                        return Err(Diagnostic::error(Some(a.span), "`hasbank()` takes a symbol"));
                    };
                    let d = self.lookup(name, a.span, cx)?;
                    let has =
                        if d.kind == Some(SymbolKind::Const) { d.bank_expr.is_some() } else { d.label_bank.is_some() };
                    has as i64
                }
                Func::Defined => {
                    let Some(name) = a.as_sym() else {
                        return Err(Diagnostic::error(Some(a.span), "`defined()` takes a name"));
                    };
                    if cx.load.is_none() {
                        return Err(Diagnostic::error(
                            Some(span),
                            "`defined()` can only be used in a condition (`.if`, `.elif`)",
                        ));
                    }
                    self.is_defined(name, cx.load) as i64
                }
            },
        })
    }

    /// Whether `name` is a symbol defined so far, or a `-D` name (which then counts as used).
    fn is_defined(&self, name: &str, defines: Option<&[(String, i64)]>) -> bool {
        if self.index.contains_key(name) {
            return true;
        }
        if defines.is_some_and(|d| d.iter().any(|(n, _)| n == name)) {
            self.used_defines.borrow_mut().insert(name.to_string());
            return true;
        }
        false
    }

    fn lookup(&self, name: &str, span: Span, cx: Ctx) -> Result<&SymDef, Diagnostic> {
        let Some(d) = self.get(name) else {
            if cx.load.is_some() {
                return Err(Diagnostic::error(
                    Some(span),
                    format!("`{name}` is not defined above this line; `.ifdef {name}` tests whether it is"),
                ));
            }
            return Err(Diagnostic::error(Some(span), format!("undefined symbol `{name}`")));
        };
        if cx.load.is_some() && d.kind != Some(SymbolKind::Const) {
            return Err(Diagnostic::error(
                Some(span),
                format!(
                    "`{name}` is a label: its address is known only after the conditions are decided; check addresses with `.assert`"
                ),
            )
            .with_note(Some(d.span), format!("`{name}` is defined here")));
        }
        if let Some(limit) = cx.limit
            && d.stmt > limit
        {
            return Err(Diagnostic::error(
                Some(span),
                format!("the value of `{name}` is needed in pass 1 but is defined later (line {})", d.span.line),
            )
            .with_note(Some(d.span), format!("`{name}` is defined here")));
        }
        Ok(d)
    }

    fn value_of(&self, name: &str, span: Span, cx: Ctx) -> EResult {
        if let Some(defines) = cx.load
            && self.get(name).is_none()
            && let Some((_, v)) = defines.iter().rev().find(|(n, _)| n == name)
        {
            self.used_defines.borrow_mut().insert(name.to_string());
            return Ok(*v);
        }
        let d = self.lookup(name, span, cx)?;
        if let Some((v, _)) = d.label {
            return Ok(v);
        }
        let Some(expr) = &d.expr else {
            // A label pass 1 has not reached: only possible in pass 1, and caught by the limit above.
            return Err(Diagnostic::error(Some(span), format!("`{name}` has no value yet")));
        };
        if let Some(v) = d.cache.get() {
            return Ok(v);
        }
        if d.busy.get() {
            return Err(Diagnostic::error(Some(span), format!("`{name}` is defined in terms of itself"))
                .with_note(Some(d.span), format!("`{name}` is defined here")));
        }
        d.busy.set(true);
        let dollar = d.dollar.get().unwrap_or(0);
        let mut r = self.eval(expr, Ctx { dollar, ..cx });
        d.busy.set(false);
        if cx.load.is_some()
            && let Err(e) = r
        {
            r = Err(Diagnostic::error(Some(span), format!("`{name}` cannot be used in a condition: {}", e.message))
                .with_note(Some(d.span), format!("`{name}` is defined here")));
        }
        if let Ok(v) = r {
            d.cache.set(Some(v));
        }
        r
    }

    /// The bank number of a symbol: a constant's `@ n`, a label's bank number; Ok(None) when it has none.
    fn bank_of(&self, name: &str, span: Span, cx: Ctx) -> Result<Option<i64>, Diagnostic> {
        let d = self.lookup(name, span, cx)?;
        if d.label.is_some() {
            return match (d.label_bank, &d.label_bank_name) {
                (Some(n), _) => Ok(Some(n)),
                (None, Some(b)) => Err(Diagnostic::error(
                    Some(span),
                    format!("`{name}` is in bank {b}, which has no number: `.bank {b}, number=N`"),
                )),
                (None, None) => Ok(None),
            };
        }
        match &d.bank_expr {
            Some(b) => Ok(Some(self.eval(b, Ctx { dollar: d.dollar.get().unwrap_or(0), ..cx })?)),
            None => Ok(None),
        }
    }
}

fn binary(op: BinOp, x: i64, y: i64, span: Span, rspan: Span) -> EResult {
    let of = || overflow(span);
    Ok(match op {
        BinOp::Add => x.checked_add(y).ok_or_else(of)?,
        BinOp::Sub => x.checked_sub(y).ok_or_else(of)?,
        BinOp::Mul => x.checked_mul(y).ok_or_else(of)?,
        BinOp::Div | BinOp::Rem => {
            if y == 0 {
                return Err(Diagnostic::error(Some(rspan), "division by zero"));
            }
            if op == BinOp::Div { x.checked_div(y).ok_or_else(of)? } else { x.checked_rem(y).ok_or_else(of)? }
        }
        BinOp::Shl | BinOp::Shr => {
            if !(0..64).contains(&y) {
                return Err(Diagnostic::error(Some(rspan), format!("shift count {y} is outside 0..63")));
            }
            if op == BinOp::Shl {
                let r = x << y;
                if r >> y != x {
                    return Err(of());
                }
                r
            } else {
                x >> y
            }
        }
        BinOp::Lt => (x < y) as i64,
        BinOp::Le => (x <= y) as i64,
        BinOp::Gt => (x > y) as i64,
        BinOp::Ge => (x >= y) as i64,
        BinOp::Eq => (x == y) as i64,
        BinOp::Ne => (x != y) as i64,
        BinOp::And => x & y,
        BinOp::Xor => x ^ y,
        BinOp::Or => x | y,
        BinOp::LogAnd => (x != 0 && y != 0) as i64,
        BinOp::LogOr => (x != 0 || y != 0) as i64,
    })
}

/// Evaluates an expression without symbols or `$` (for `-D`).
pub(crate) fn eval_constant(e: &Expr) -> Result<i64, String> {
    let syms = Symbols { defs: Vec::new(), index: HashMap::new(), used_defines: RefCell::default() };
    syms.eval(e, Ctx { dollar: 0, limit: None, load: None }).map_err(|d| d.message)
}

/// A byte field: −128..255.
fn check_byte(v: i64, span: Span, what: &str) -> Result<u8, Diagnostic> {
    if (-128..=255).contains(&v) {
        Ok(v as u8)
    } else {
        Err(Diagnostic::error(
            Some(span),
            format!("{v} ({}) does not fit in {what} (-128..255); write lo(x) or x & 0xFF to truncate", fmt_hex(v)),
        ))
    }
}

/// A word field: −32768..65535.
fn check_word(v: i64, span: Span, what: &str) -> Result<u16, Diagnostic> {
    if (-32768..=65535).contains(&v) {
        Ok(v as u16)
    } else {
        Err(Diagnostic::error(
            Some(span),
            format!("{v} ({}) does not fit in {what} (-32768..65535); write x & 0xFFFF to truncate", fmt_hex(v)),
        ))
    }
}

/// `0x12C`, `-0x81`.
fn fmt_hex(v: i64) -> String {
    if v < 0 { format!("-0x{:X}", v.unsigned_abs()) } else { format!("0x{v:X}") }
}

fn push_word(out: &mut Vec<u8>, w: u16, endian: Endian) {
    match endian {
        Endian::Little => out.extend(w.to_le_bytes()),
        Endian::Big => out.extend(w.to_be_bytes()),
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Placed {
    /// Pass 1 accepted the statement (else pass 2 skips it).
    ok: bool,
    out: usize,
    load: u32,
    run: u32,
    size: u32,
}

#[derive(Default)]
struct OutState {
    name: Option<String>,
    opened_at: Option<Span>,
    size: Option<u32>,
    fill: u8,
    base: Option<u32>,
    number: Option<i64>,
    /// Location counter (load address).
    lc: u32,
    /// Written ranges: start -> (end, statement).
    written: BTreeMap<u32, (u32, usize)>,
    /// Final placement: (start, end) after pass 1, None when the output has no bytes.
    range: Option<(u32, u32)>,
    /// Index into Assembly::outputs.
    final_index: Option<usize>,
}

struct OpenPhase {
    load: u32,
    run: u32,
    span: Span,
    out: usize,
}

struct Asm<'a> {
    opts: &'a Options,
    resolver: &'a mut dyn Resolver,
    sources: Vec<SourceFile>,
    source_index: HashMap<String, SourceId>,
    lines: Vec<FlatLine>,
    syms: Symbols,
    diags: Diags,
    cpu: Option<&'static dyn Cpu>,
    cpu_span: Option<Span>,
    /// `.machine`: the name and the directive.
    machine: Option<(String, Span)>,
    defines_used: HashSet<String>,
    // pass 1
    outs: Vec<OutState>,
    cur: usize,
    phase: Option<OpenPhase>,
    phases: Vec<Phase>,
    layout: Vec<Placed>,
    first_bytes: Option<Span>,
    // load
    include_stack: Vec<String>,
    pending_marker: Option<String>,
    incbin_slice: HashMap<usize, (usize, usize)>,
    macros: HashMap<String, Macro>,
    expansions: Vec<Expansion>,
    /// The macros being expanded, outermost first.
    exp_stack: Vec<String>,
    expanded_lines: usize,
    /// The expansion limit was reached: no more expansions.
    expansion_stopped: bool,
}

pub(crate) fn assemble(main: &str, resolver: &mut dyn Resolver, opts: &Options) -> Assembly {
    let mut a = Asm {
        opts,
        resolver,
        sources: Vec::new(),
        source_index: HashMap::new(),
        lines: Vec::new(),
        syms: Symbols { defs: Vec::new(), index: HashMap::new(), used_defines: RefCell::default() },
        diags: Diags::new(opts.max_errors),
        cpu: None,
        cpu_span: None,
        machine: None,
        defines_used: HashSet::new(),
        outs: vec![OutState { fill: 0xFF, ..Default::default() }],
        cur: 0,
        phase: None,
        phases: Vec::new(),
        layout: Vec::new(),
        first_bytes: None,
        include_stack: Vec::new(),
        pending_marker: None,
        incbin_slice: HashMap::new(),
        macros: HashMap::new(),
        expansions: Vec::new(),
        exp_stack: Vec::new(),
        expanded_lines: 0,
        expansion_stopped: false,
    };
    if let Some(name) = &opts.cpu {
        match cpu::by_name(name) {
            Some(c) => a.cpu = Some(c),
            None => a.diags.push(Diagnostic::error(None, unknown_cpu(name))),
        }
    }
    match a.resolver.load(None, main) {
        Ok(text) => {
            let id = a.add_source(text);
            let mut scope = None;
            a.include_stack.push(a.sources[id as usize].path.clone());
            a.load_file(id, &mut scope);
            a.pass1();
            let (outputs, rows, records) = a.pass2();
            a.finish(outputs, rows, records)
        }
        Err(e) => {
            a.diags.push(Diagnostic::error(None, format!("cannot read {main}: {e}")));
            a.finish(Vec::new(), Vec::new(), Vec::new())
        }
    }
}

fn unknown_cpu(name: &str) -> String {
    match cpu::planned(name) {
        Some(m) => format!("cpu `{name}` is not available yet (milestone {m}); this build knows `none`, `sc61860`"),
        None => format!("unknown cpu `{name}`; known: none, sc61860 (lh5801, lh5803 and z80 follow)"),
    }
}

impl<'a> Asm<'a> {
    fn add_source(&mut self, t: crate::SourceText) -> SourceId {
        if let Some(&id) = self.source_index.get(&t.path) {
            return id;
        }
        let id = self.sources.len() as SourceId;
        self.source_index.insert(t.path.clone(), id);
        self.sources.push(SourceFile { id, path: t.path, md5: md5::hex(t.text.as_bytes()), text: t.text });
        id
    }

    // ------------------------------------------------------------------ load

    fn load_file(&mut self, id: SourceId, scope: &mut Option<String>) {
        let text = self.sources[id as usize].text.clone();
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        self.load_lines(id, &lines, scope);
    }

    /// The path a line's `.include` and `.incbin` are found from: its file, or for an expanded line the file of the
    /// macro's body.
    fn path_of(&self, src: SourceId, line: u32) -> String {
        let src = if src >= VIRTUAL {
            self.expansions[(src - VIRTUAL) as usize].lines.get(line as usize - 1).map(|l| l.1).unwrap_or(0)
        } else {
            src
        };
        self.sources.get(src as usize).map(|s| s.path.clone()).unwrap_or_default()
    }

    /// The text of a line of a file or of an expansion.
    fn line_text(&self, src: SourceId, line: u32) -> &str {
        if src >= VIRTUAL {
            let e = &self.expansions[(src - VIRTUAL) as usize];
            return e.lines.get(line as usize - 1).map(|l| l.0.as_str()).unwrap_or("");
        }
        self.sources[src as usize].text.lines().nth(line as usize - 1).unwrap_or("")
    }

    fn push_line(&mut self, src: SourceId, line: u32, parsed: Option<Line>) -> usize {
        let idx = self.lines.len();
        let marker = self.pending_marker.take();
        self.lines.push(FlatLine { src, line, parsed, marker, incbin: None, skipped: false, cond: None, call: false });
        idx
    }

    /// Reads lines of a file or of a macro expansion (syntax §10, §11): conditions, macro definitions and calls,
    /// includes, and every other line parsed and registered.
    fn load_lines(&mut self, src: SourceId, lines: &[String], scope: &mut Option<String>) {
        let internal = src >= VIRTUAL;
        let mut conds: Vec<CondFrame> = Vec::new();
        let mut def: Option<MacroDef> = None;
        // Inside a `.macro` … `.endm` of a skipped block: its condition directives are not followed.
        let mut skip_def = false;
        for (n, raw) in lines.iter().enumerate() {
            let line_no = n as u32 + 1;
            let raw = raw.as_str();
            let head = Head::of(raw, internal);
            let word = head.as_ref().map(Head::lower).unwrap_or_default();

            if let Some(d) = &mut def {
                self.push_line(src, line_no, Some(Line::empty()));
                if self.def_line(d, head.as_ref(), &word, raw, src, line_no) {
                    let d = def.take().expect("a definition is open");
                    self.define_macro(d);
                }
                continue;
            }
            let active = conds.last().is_none_or(|c| c.active);
            if !active && skip_def {
                skip_def = word != ".endm";
                let idx = self.push_line(src, line_no, None);
                self.lines[idx].skipped = true;
                continue;
            }
            if let Some(h) = &head
                && COND_DIRECTIVES.contains(&word.as_str())
            {
                self.cond_line(&mut conds, h, &word, raw, src, line_no, scope);
                continue;
            }
            if !active {
                skip_def = word == ".macro";
                let idx = self.push_line(src, line_no, None);
                self.lines[idx].skipped = true;
                continue;
            }
            if let Some(h) = &head {
                if word == ".macro" && internal {
                    self.push_line(src, line_no, Some(Line::empty()));
                    self.diags.error(h.word_span(src, line_no), "a macro cannot be defined by a macro's expansion");
                    continue;
                }
                if word == ".macro" {
                    self.push_line(src, line_no, Some(Line::empty()));
                    let head = match parse_macro_head(h, raw, src, line_no) {
                        Ok(x) => Some(x),
                        Err(e) => {
                            self.diags.error(e.span, e.msg);
                            None
                        }
                    };
                    let span = h.stmt_span(src, line_no);
                    def = Some(MacroDef { head, span, body: Vec::new(), depth: 0, ok: true });
                    continue;
                }
                if word == ".endm" {
                    self.push_line(src, line_no, Some(Line::empty()));
                    self.diags.error(h.word_span(src, line_no), "`.endm` without `.macro`");
                    continue;
                }
                if !h.is_const() && self.macros.contains_key(h.word()) {
                    self.call_line(h, raw, src, line_no, scope);
                    continue;
                }
            }
            self.plain_line(raw, src, line_no, internal, scope);
        }
        if let Some(d) = def {
            self.diags.error(d.span, "`.macro` without `.endm` in this file");
        }
        for c in conds {
            let place = if internal { "this macro body".to_string() } else { self.path_of(src, 1) };
            self.diags.error(c.span, format!("`{}` is not closed in {place}", c.word));
        }
    }

    /// A line that is not a condition, a macro definition or a call.
    fn plain_line(&mut self, raw: &str, src: SourceId, line_no: u32, internal: bool, scope: &mut Option<String>) {
        let parsed = match parse_line_ext(raw, src, line_no, internal) {
            Ok(l) => Some(l),
            Err(e) => {
                self.diags.error(e.span, e.msg);
                None
            }
        };
        let idx = self.push_line(src, line_no, parsed);
        self.register(idx, scope);

        let Some(Line { body: Body::Dir { dir, span }, .. }) = &self.lines[idx].parsed else { return };
        let span = *span;
        match dir.clone() {
            Dir::Include(_, file_span) if internal => {
                self.diags.error(file_span, "`.include` cannot be used in a macro expansion");
            }
            Dir::Include(file, file_span) => {
                if self.include_stack.len() > MAX_INCLUDE_DEPTH {
                    self.diags.error(file_span, format!("includes nested deeper than {MAX_INCLUDE_DEPTH}"));
                    return;
                }
                let path = self.path_of(src, line_no);
                match self.resolver.load(Some(&path), &file) {
                    Ok(t) => {
                        if self.include_stack.contains(&t.path) {
                            self.diags.error(file_span, format!("`{}` includes itself", t.path));
                            return;
                        }
                        let child = self.add_source(t);
                        let child_path = self.sources[child as usize].path.clone();
                        self.pending_marker = Some(format!("; ---- {child_path} (included at line {line_no})"));
                        self.include_stack.push(child_path);
                        self.load_file(child, scope);
                        self.include_stack.pop();
                        self.pending_marker = Some(format!("; ---- back in {path}"));
                    }
                    Err(e) => self.diags.error(file_span, format!("cannot include {file}: {e}")),
                }
            }
            Dir::Incbin { path: file, path_span, .. } => {
                let path = self.path_of(src, line_no);
                match self.resolver.load_binary(Some(&path), &file) {
                    Ok(bytes) => self.lines[idx].incbin = Some(bytes),
                    Err(e) => self.diags.error(path_span, format!("cannot read {file}: {e}")),
                }
            }
            Dir::Cpu(name, name_span) => self.set_cpu(&name, name_span, span),
            Dir::Machine(name, _) => match &self.machine {
                Some((_, prev)) => {
                    let prev = *prev;
                    self.diags.push(
                        Diagnostic::error(Some(span), "`.machine` is given twice")
                            .with_note(Some(prev), "first given here"),
                    )
                }
                None => self.machine = Some((name, span)),
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------------ conditions (syntax §10)

    #[allow(clippy::too_many_arguments)]
    fn cond_line(
        &mut self,
        conds: &mut Vec<CondFrame>,
        h: &Head,
        word: &str,
        raw: &str,
        src: SourceId,
        line_no: u32,
        scope: &Option<String>,
    ) {
        let idx = self.push_line(src, line_no, Some(Line::empty()));
        let span = h.word_span(src, line_no);
        let opens = matches!(word, ".if" | ".ifdef" | ".ifndef");
        // Whether the lines around this directive are assembled: only then is it looked at closely.
        let live = if opens { conds.last().is_none_or(|c| c.active) } else { conds.last().is_none_or(|c| c.parent) };
        if !opens && conds.is_empty() {
            self.diags.error(span, format!("`{word}` without `.if`"));
            return;
        }
        if !live {
            if opens {
                conds.push(CondFrame {
                    span,
                    word: word.to_string(),
                    parent: false,
                    active: false,
                    taken: true,
                    seen_else: false,
                });
            } else if word == ".endif" {
                conds.pop();
            }
            return;
        }
        let parsed = match parse_cond(h, raw, src, line_no) {
            Ok(c) => Some(c),
            Err(e) => {
                self.diags.error(e.span, e.msg);
                None
            }
        };
        if opens {
            let v = parsed.and_then(|c| self.cond_value(c, idx, scope));
            self.lines[idx].cond = v.map(|v| (v != 0) as i64);
            let on = v.is_some_and(|v| v != 0);
            conds.push(CondFrame {
                span,
                word: word.to_string(),
                parent: true,
                active: on,
                taken: v.is_none() || on,
                seen_else: false,
            });
            return;
        }
        let top = conds.last_mut().expect("checked above");
        match word {
            ".endif" => {
                conds.pop();
            }
            ".else" => {
                if top.seen_else {
                    self.diags.error(span, "`.else` after `.else`");
                    top.active = false;
                    return;
                }
                top.seen_else = true;
                top.active = !top.taken;
                top.taken = true;
            }
            _ => {
                if top.seen_else {
                    self.diags.error(span, "`.elif` after `.else`");
                    top.active = false;
                    return;
                }
                if top.taken {
                    top.active = false;
                    return;
                }
                let v = parsed.and_then(|c| self.cond_value(c, idx, scope));
                self.lines[idx].cond = v.map(|v| (v != 0) as i64);
                let on = v.is_some_and(|v| v != 0);
                let top = conds.last_mut().expect("checked above");
                top.active = on;
                top.taken = v.is_none() || on;
            }
        }
    }

    /// The value of a condition; None after an error (reported).
    fn cond_value(&mut self, c: Cond, idx: usize, scope: &Option<String>) -> Option<i64> {
        let opts = self.opts;
        match c {
            Cond::If(mut e) | Cond::Elif(mut e) => {
                let mut ok = true;
                e.map_syms(&mut |name, span| {
                    if name.starts_with('.') {
                        match scope {
                            Some(s) => *name = format!("{s}{name}"),
                            None => {
                                self.diags.error(span, format!("local name `{name}` has no global label before it"));
                                ok = false;
                            }
                        }
                    }
                });
                if !ok {
                    return None;
                }
                let cx = Ctx { dollar: 0, limit: Some(idx), load: Some(opts.defines.as_slice()) };
                match self.syms.eval(&e, cx) {
                    Ok(v) => Some(v),
                    Err(d) => {
                        self.diags.push(d);
                        None
                    }
                }
            }
            Cond::Ifdef(not, mut name, span) => {
                if name.starts_with('.') {
                    match scope {
                        Some(s) => name = format!("{s}{name}"),
                        None => {
                            self.diags.error(span, format!("local name `{name}` has no global label before it"));
                            return None;
                        }
                    }
                }
                let defined = self.syms.is_defined(&name, Some(opts.defines.as_slice()));
                Some((defined != not) as i64)
            }
            Cond::Else | Cond::Endif => None,
        }
    }

    // ------------------------------------------------------------------ macros (syntax §11)

    /// One line of a macro definition; true at its `.endm`.
    fn def_line(
        &mut self,
        d: &mut MacroDef,
        h: Option<&Head>,
        word: &str,
        raw: &str,
        src: SourceId,
        line: u32,
    ) -> bool {
        if let Err(e) = crate::lexer::lex_line(raw) {
            self.diags.error(Span::new(src, line, e.col, e.len), e.msg);
            d.ok = false;
            return false;
        }
        let Some(h) = h else {
            d.body.push((raw.to_string(), src, line));
            return false;
        };
        match word {
            ".endm" => {
                if let Err(e) = parse_endm(h, raw, src, line) {
                    self.diags.error(e.span, e.msg);
                }
                if d.depth > 0 {
                    self.diags.error(h.word_span(src, line), "the body's conditions are not closed: `.endif` missing");
                    d.ok = false;
                }
                return true;
            }
            ".macro" => {
                self.diags.error(h.word_span(src, line), "a macro cannot be defined inside another (`.endm` missing?)");
                d.ok = false;
            }
            ".include" => {
                self.diags.error(h.word_span(src, line), "`.include` cannot be used in a macro body");
                d.ok = false;
            }
            ".if" | ".ifdef" | ".ifndef" => d.depth += 1,
            ".endif" => {
                d.depth -= 1;
                if d.depth < 0 {
                    self.diags.error(h.word_span(src, line), "`.endif` without `.if` in this macro body");
                    d.ok = false;
                    d.depth = 0;
                }
            }
            _ => {}
        }
        d.body.push((raw.to_string(), src, line));
        false
    }

    fn define_macro(&mut self, d: MacroDef) {
        let Some(((name, name_span), params)) = d.head else { return };
        if !d.ok {
            return;
        }
        let mut ok = self.check_macro_name(&name, name_span, "a macro");
        for (i, (p, ps)) in params.iter().enumerate() {
            ok &= self.check_macro_name(p, *ps, "a parameter");
            if params[..i].iter().any(|(q, _)| q == p) {
                self.diags.error(*ps, format!("parameter `{p}` is given twice"));
                ok = false;
            }
        }
        if !ok {
            return;
        }
        let params: Vec<String> = params.into_iter().map(|(p, _)| p).collect();
        if let Some(m) = self.macros.get(&name) {
            let same = m.params == params
                && m.body.len() == d.body.len()
                && m.body.iter().zip(&d.body).all(|(a, b)| a.0 == b.0);
            if !same {
                let first = m.span;
                self.diags.push(
                    Diagnostic::error(Some(name_span), format!("macro `{name}` is already defined, differently"))
                        .with_note(Some(first), "first defined here"),
                );
            }
            return;
        }
        self.macros.insert(name, Macro { params, body: d.body, span: name_span, count: 0 });
    }

    /// A macro or parameter name may not be a mnemonic or register of the CPU.
    fn check_macro_name(&mut self, name: &str, span: Span, what: &str) -> bool {
        let Some(c) = self.cpu else { return true };
        let clash = if c.is_mnemonic(name) {
            "a mnemonic"
        } else if c.is_register(name) {
            "a register"
        } else {
            return true;
        };
        self.diags.error(span, format!("`{name}` is {clash} of cpu {}; it cannot be {what}", c.name()));
        false
    }

    /// A line that calls a macro: its labels, then the expansion.
    fn call_line(&mut self, h: &Head, raw: &str, src: SourceId, line_no: u32, scope: &mut Option<String>) {
        let word_col = h.toks[h.word].col as usize;
        let labels = raw.get(..word_col - 1).unwrap_or("");
        let parsed = match parse_line_ext(labels, src, line_no, src >= VIRTUAL) {
            Ok(l) => Some(l),
            Err(e) => {
                self.diags.error(e.span, e.msg);
                None
            }
        };
        let idx = self.push_line(src, line_no, parsed);
        self.lines[idx].call = true;
        self.register(idx, scope);
        self.expand(h, raw, src, line_no, scope);
    }

    fn expand(&mut self, h: &Head, raw: &str, src: SourceId, line_no: u32, scope: &Option<String>) {
        if self.expansion_stopped {
            return;
        }
        let name = h.word().to_string();
        let call = h.stmt_span(src, line_no);
        if self.exp_stack.contains(&name) {
            let chain: Vec<&str> = self.exp_stack.iter().map(String::as_str).chain([name.as_str()]).collect();
            let from = self.exp_stack.iter().position(|n| *n == name).unwrap_or(0);
            self.diags.error(call, format!("macro `{name}` calls itself: {}", chain[from..].join(" → ")));
            return;
        }
        if self.exp_stack.len() >= MAX_MACRO_DEPTH {
            self.diags.error(call, format!("macro calls nested deeper than {MAX_MACRO_DEPTH}"));
            return;
        }
        let m = &self.macros[&name];
        let (params, body) = (m.params.clone(), m.body.clone());

        // Arguments: the text of each, local names made full in the caller's scope.
        let ranges = macro_args(h);
        if ranges.len() != params.len() {
            let takes = match params.len() {
                0 => "no arguments".to_string(),
                1 => "1 argument".to_string(),
                n => format!("{n} arguments"),
            };
            self.diags.error(call, format!("macro `{name}` takes {takes}, {} given", ranges.len()));
            return;
        }
        let mut args = Vec::with_capacity(ranges.len());
        for (k, r) in ranges.into_iter().enumerate() {
            if r.is_empty() {
                self.diags.error(call, format!("argument {} of macro `{name}` is empty", k + 1));
                return;
            }
            let mut text = String::new();
            let mut at = h.toks[r.start].col as usize - 1;
            for t in &h.toks[r.clone()] {
                let (a, b) = (t.col as usize - 1, (t.col + t.len) as usize - 1);
                text.push_str(&raw[at..a]);
                match &t.tok {
                    Tok::Ident(n) if n.starts_with('.') && !DIRECTIVES.contains(&n.to_ascii_lowercase().as_str()) => {
                        match scope {
                            Some(s) => text.push_str(&format!("{s}{n}")),
                            None => {
                                self.diags.error(
                                    Span::new(src, line_no, t.col, t.len),
                                    format!("local name `{n}` has no global label before it"),
                                );
                                return;
                            }
                        }
                    }
                    _ => text.push_str(&raw[a..b]),
                }
                at = b;
            }
            args.push(text);
        }

        self.expanded_lines += body.len();
        if self.expanded_lines > MAX_EXPANDED_LINES {
            self.diags.error(call, format!("macro expansions grow beyond {MAX_EXPANDED_LINES} lines"));
            self.expansion_stopped = true;
            return;
        }
        let m = self.macros.get_mut(&name).expect("looked up above");
        m.count += 1;
        let count = m.count;

        let mut lines = Vec::with_capacity(body.len());
        for (text, bsrc, bline) in &body {
            lines.push((substitute(text, &params, &args), *bsrc, *bline));
        }
        let texts: Vec<String> = lines.iter().map(|l| l.0.clone()).collect();
        let id = VIRTUAL | self.expansions.len() as SourceId;
        self.expansions.push(Expansion { name: name.clone(), call, lines, depth: self.exp_stack.len() as u32 + 1 });
        self.exp_stack.push(name.clone());
        let mut inner = Some(format!("{name}#{count}"));
        self.load_lines(id, &texts, &mut inner);
        self.exp_stack.pop();
    }

    fn set_cpu(&mut self, name: &str, name_span: Span, span: Span) {
        let Some(c) = cpu::by_name(name) else {
            self.diags.error(name_span, unknown_cpu(name));
            return;
        };
        if let Some(prev) = self.cpu_span {
            self.diags
                .push(Diagnostic::error(Some(span), "`.cpu` is given twice").with_note(Some(prev), "first given here"));
            return;
        }
        if let Some(cur) = self.cpu
            && cur.name() != c.name()
        {
            self.diags.error(name_span, format!("`.cpu {}` disagrees with --cpu {}", c.name(), cur.name()));
            return;
        }
        self.cpu = Some(c);
        self.cpu_span = Some(span);
        let mut defined: Vec<(String, Span)> = self.macros.iter().map(|(n, m)| (n.clone(), m.span)).collect();
        defined.sort_by_key(|(_, s)| (s.source, s.line));
        for (n, s) in defined {
            if !self.check_macro_name(&n, s, "a macro") {
                self.macros.remove(&n);
            }
        }
    }

    /// The outermost expansion a line belongs to.
    fn root_expansion(&self, mut src: SourceId) -> Option<usize> {
        if src < VIRTUAL {
            return None;
        }
        loop {
            let i = (src - VIRTUAL) as usize;
            src = self.expansions[i].call.source;
            if src < VIRTUAL {
                return Some(i);
            }
        }
    }

    /// The call line in a file a place in an expansion stands for.
    fn place(&self, mut s: Span) -> Span {
        while s.source >= VIRTUAL {
            s = self.expansions[(s.source - VIRTUAL) as usize].call;
        }
        s
    }

    /// A place in an expansion as the source has it: the call line, and a note per level (syntax §8).
    fn resolve(&self, mut s: Span) -> (Span, Vec<Note>) {
        let mut notes = Vec::new();
        while s.source >= VIRTUAL {
            let e = &self.expansions[(s.source - VIRTUAL) as usize];
            if let Some((_, bsrc, bline)) = e.lines.get(s.line as usize - 1) {
                let text = self.line_text(*bsrc, *bline);
                let at = match Head::of(text, false) {
                    Some(h) => {
                        let first = &h.toks[0];
                        let last = h.toks.last().unwrap_or(first);
                        Span::new(*bsrc, *bline, first.col, last.col + last.len - first.col)
                    }
                    None => {
                        let col = text.len() - text.trim_start().len() + 1;
                        Span::new(*bsrc, *bline, col as u32, text.trim().len().max(1) as u32)
                    }
                };
                let what = if notes.is_empty() { "in macro" } else { "called from macro" };
                notes.push(Note { span: Some(at), message: format!("{what} `{}`", e.name) });
            }
            s = e.call;
        }
        (s, notes)
    }

    /// Makes local names full and records the line's symbol definitions.
    fn register(&mut self, idx: usize, scope: &mut Option<String>) {
        let Some(mut line) = self.lines[idx].parsed.take() else { return };
        // In an expansion every `.x` belongs to the expansion: a label there starts no scope.
        let starts_scope = self.lines[idx].src < VIRTUAL;
        let mut labels = Vec::new();
        for mut l in std::mem::take(&mut line.labels) {
            if l.name.starts_with('.') {
                match scope {
                    Some(s) => l.name = format!("{s}{}", l.name),
                    None => {
                        self.diags.error(l.span, format!("local label `{}` has no global label before it", l.name));
                        continue;
                    }
                }
                self.define(idx, &l.name, SymbolKind::Local, l.span, None, None);
            } else {
                if starts_scope {
                    *scope = Some(l.name.clone());
                }
                self.define(idx, &l.name, SymbolKind::Label, l.span, None, None);
            }
            labels.push(l);
        }
        line.labels = labels;

        let mut qualify = |e: &mut Expr, diags: &mut Diags| {
            e.map_syms(&mut |name, span| {
                if name.starts_with('.') {
                    match scope {
                        Some(s) => *name = format!("{s}{name}"),
                        None => diags.error(span, format!("local name `{name}` has no global label before it")),
                    }
                }
            })
        };
        match &mut line.body {
            Body::Empty => {}
            Body::Const { name, name_span, expr, bank, default } => {
                qualify(expr, &mut self.diags);
                if let Some(b) = bank {
                    qualify(b, &mut self.diags);
                }
                let mut ok = true;
                if name.starts_with('.') {
                    match scope {
                        Some(s) => *name = format!("{s}{name}"),
                        None => {
                            self.diags
                                .error(*name_span, format!("local constant `{name}` has no global label before it"));
                            ok = false;
                        }
                    }
                }
                if let Some(&(_, v)) = self.opts.defines.iter().rev().find(|(n, _)| n == name) {
                    self.defines_used.insert(name.clone());
                    if *default {
                        *expr = Expr { kind: ExprKind::Num(v), span: expr.span };
                    } else {
                        self.diags
                            .error(*name_span, format!("-D {name} cannot override `{name} = …`; declare it with `?=`"));
                    }
                }
                if ok {
                    let (name, span, expr, bank) = (name.clone(), *name_span, expr.clone(), bank.clone());
                    self.define(idx, &name, SymbolKind::Const, span, Some(expr), bank);
                }
            }
            Body::Insn { ops, .. } => {
                for op in ops {
                    op.for_each_expr_mut(&mut |e| qualify(e, &mut self.diags));
                }
            }
            Body::Dir { dir, .. } => {
                let mut q = |e: &mut Expr| qualify(e, &mut self.diags);
                match dir {
                    Dir::Case(a, b) => {
                        q(a);
                        q(b);
                    }
                    Dir::Org(e) | Dir::Phase(e) | Dir::Assert(e, _) => q(e),
                    Dir::Bank { opts, .. } => opts.iter_mut().for_each(|o| q(&mut o.value)),
                    Dir::Incbin { offset, len, .. } => {
                        offset.iter_mut().chain(len.iter_mut()).for_each(q);
                    }
                    Dir::Db(items) => items.iter_mut().for_each(|i| {
                        if let DataItem::Expr(e) = i {
                            q(e)
                        }
                    }),
                    Dir::Dw(es) => es.iter_mut().for_each(q),
                    Dir::Ds(n, fill) => {
                        q(n);
                        fill.iter_mut().for_each(q);
                    }
                    Dir::Cpu(..) | Dir::Machine(..) | Dir::Dephase | Dir::Include(..) => {}
                }
            }
        }
        self.lines[idx].parsed = Some(line);
    }

    fn define(
        &mut self,
        stmt: usize,
        name: &str,
        kind: SymbolKind,
        span: Span,
        expr: Option<Expr>,
        bank_expr: Option<Expr>,
    ) {
        let bare = name.rsplit('.').next().unwrap_or(name);
        if let Some(c) = self.cpu
            && c.is_register(bare)
        {
            self.diags.error(span, format!("`{bare}` is a register of cpu {}; it cannot be a symbol", c.name()));
            return;
        }
        if let Some(&i) = self.syms.index.get(name) {
            let d = &mut self.syms.defs[i];
            if kind == SymbolKind::Const
                && d.kind == Some(SymbolKind::Const)
                && let Some(e) = expr
            {
                d.dups.push((stmt, e, span));
                return;
            }
            let first = d.span;
            self.diags.push(
                Diagnostic::error(Some(span), format!("`{name}` is already defined"))
                    .with_note(Some(first), "first defined here"),
            );
            return;
        }
        self.syms.index.insert(name.to_string(), self.syms.defs.len());
        self.syms.defs.push(SymDef {
            name: name.to_string(),
            kind: Some(kind),
            stmt,
            span,
            expr,
            bank_expr,
            ..Default::default()
        });
    }

    // ------------------------------------------------------------------ pass 1

    fn run_now(&self) -> u32 {
        let lc = self.outs[self.cur].lc;
        match &self.phase {
            Some(p) => p.run.wrapping_add(lc.wrapping_sub(p.load)),
            None => lc,
        }
    }

    fn eval1(&mut self, e: &Expr, stmt: usize) -> Option<i64> {
        let cx = Ctx { dollar: self.run_now() as i64, limit: Some(stmt), load: None };
        match self.syms.eval(e, cx) {
            Ok(v) => Some(v),
            Err(d) => {
                self.diags.push(d);
                None
            }
        }
    }

    /// A pass-1 value that must lie in `lo..=hi`.
    fn eval1_in(&mut self, e: &Expr, stmt: usize, lo: i64, hi: i64, what: &str) -> Option<i64> {
        let v = self.eval1(e, stmt)?;
        if (lo..=hi).contains(&v) {
            Some(v)
        } else {
            self.diags.error(e.span, format!("{what} {} is outside {}..{}", fmt_hex(v), fmt_hex(lo), fmt_hex(hi)));
            None
        }
    }

    fn stmt_span(&self, i: usize) -> Span {
        let l = &self.lines[i];
        match &l.parsed {
            Some(Line { body: Body::Insn { span, .. } | Body::Dir { span, .. }, .. }) => *span,
            Some(Line { body: Body::Const { name_span, .. }, .. }) => *name_span,
            Some(Line { labels, .. }) if !labels.is_empty() => labels[0].span,
            _ => Span::new(l.src, l.line, 1, 1),
        }
    }

    /// Places `size` bytes at the location counter; false when they do not fit.
    fn emit(&mut self, i: usize, size: u32, span: Span) -> bool {
        let run = self.run_now();
        let o = &mut self.outs[self.cur];
        let load = o.lc;
        let end = load as u64 + size as u64;
        if end > ADDRESS_LIMIT as u64 || run as u64 + size as u64 > ADDRESS_LIMIT as u64 {
            self.diags.error(span, format!("{size} bytes at 0x{load:04X} go beyond 0xFFFF"));
            return false;
        }
        let end = end as u32;
        if size > 0 {
            if let Some((&s, &(e, by))) = o.written.range(..end).next_back()
                && e > load
            {
                let at = s.max(load);
                let by_span = self.stmt_span(by);
                self.diags.push(
                    Diagnostic::error(
                        Some(span),
                        format!("bytes at 0x{at:04X} overwrite bytes already written (line {})", by_span.line),
                    )
                    .with_note(Some(by_span), "written here"),
                );
                return false;
            }
            let o = &mut self.outs[self.cur];
            o.written.insert(load, (end, i));
            o.lc = end;
            self.first_bytes.get_or_insert(span);
        }
        true
    }

    fn pass1(&mut self) {
        for i in 0..self.lines.len() {
            let Some(line) = self.lines[i].parsed.take() else {
                self.layout.push(Placed {
                    ok: false,
                    out: self.cur,
                    load: self.outs[self.cur].lc,
                    run: self.run_now(),
                    size: 0,
                });
                continue;
            };
            let run = self.run_now();
            for l in &line.labels {
                if let Some(&k) = self.syms.index.get(&l.name) {
                    let out = &self.outs[self.cur];
                    let (number, name) = (out.number, out.name.clone());
                    let d = &mut self.syms.defs[k];
                    if d.stmt == i && d.kind != Some(SymbolKind::Const) {
                        d.label = Some((run as i64, self.cur));
                        d.label_bank = number;
                        d.label_bank_name = name;
                    }
                }
            }
            let before = Placed { ok: true, out: self.cur, load: self.outs[self.cur].lc, run, size: 0 };
            let (ok, size, after) = self.pass1_body(i, &line.body);
            let mut placed = if after {
                Placed { ok, out: self.cur, load: self.outs[self.cur].lc, run: self.run_now(), size: 0 }
            } else {
                before
            };
            if ok && size > 0 {
                let span = self.stmt_span_of(&line, i);
                placed.ok = self.emit(i, size, span);
                placed.size = if placed.ok { size } else { 0 };
            } else {
                placed.ok = ok;
            }
            self.layout.push(placed);
            self.lines[i].parsed = Some(line);
        }
        if let Some(p) = self.phase.take() {
            self.diags.error(p.span, "`.phase` without `.dephase`");
        }
        self.place_outputs();
    }

    fn stmt_span_of(&self, line: &Line, i: usize) -> Span {
        match &line.body {
            Body::Insn { span, .. } | Body::Dir { span, .. } => *span,
            _ => Span::new(self.lines[i].src, self.lines[i].line, 1, 1),
        }
    }

    /// Pass 1 of one statement: (accepted, size, placed after the statement rather than before).
    fn pass1_body(&mut self, i: usize, body: &Body) -> (bool, u32, bool) {
        match body {
            Body::Empty => (true, 0, false),
            Body::Const { name, .. } => {
                if let Some(&k) = self.syms.index.get(name) {
                    let run = self.run_now() as i64;
                    let d = &self.syms.defs[k];
                    if d.stmt == i {
                        d.dollar.set(Some(run));
                    }
                }
                (true, 0, false)
            }
            Body::Insn { mnem, span, ops } => {
                let word = self.span_text(*span);
                if let Some(m) = self.macros.get(&word) {
                    let def = m.span;
                    self.diags.push(
                        Diagnostic::error(Some(*span), format!("macro `{word}` is used before its definition"))
                            .with_note(Some(def), "defined here"),
                    );
                    return (false, 0, false);
                }
                let Some(c) = self.cpu else {
                    self.diags.error(*span, "no cpu: start the source with `.cpu NAME` or pass --cpu");
                    return (false, 0, false);
                };
                match c.size(mnem, ops) {
                    Ok(n) => (true, n, false),
                    Err(e) => {
                        self.insn_error(c, mnem, *span, e);
                        (false, 0, false)
                    }
                }
            }
            Body::Dir { dir, span } => self.pass1_dir(i, dir, *span),
        }
    }

    fn insn_error(&mut self, c: &dyn Cpu, mnem: &str, span: Span, e: InsnError) {
        match e {
            InsnError::Unknown if c.name() == "none" => {
                self.diags.error(span, format!("`{mnem}`: cpu none has no instructions, only data directives"))
            }
            InsnError::Unknown => self.diags.error(span, format!("unknown instruction `{mnem}` for cpu {}", c.name())),
            InsnError::At(s, msg) => self.diags.error(s.unwrap_or(span), msg),
            InsnError::Reported => {}
        }
    }

    fn pass1_dir(&mut self, i: usize, dir: &Dir, span: Span) -> (bool, u32, bool) {
        let fail = (false, 0, false);
        match dir {
            Dir::Cpu(..) => {
                if let Some(first) = self.first_bytes {
                    self.diags.push(
                        Diagnostic::error(Some(span), "`.cpu` must come before the first byte")
                            .with_note(Some(first), "first byte here"),
                    );
                    return fail;
                }
                (true, 0, false)
            }
            Dir::Machine(name, name_span) => {
                // The machine, the CPU it needs, and the milestone that brings it.
                let (needs, later) = match name.as_str() {
                    "pc1403" => ("sc61860", None),
                    "pc1500" => ("lh5801", Some("M2")),
                    "pc1600" => ("z80", Some("M3")),
                    _ => {
                        self.diags.error(*name_span, format!("unknown machine `{name}`; known: pc1403"));
                        return fail;
                    }
                };
                if let Some(m) = later {
                    self.diags.error(*name_span, format!("`.machine {name}` is not available yet (milestone {m})"));
                    return fail;
                }
                if self.cpu.map(|c| c.name()) != Some(needs) {
                    self.diags.error(*name_span, format!("`.machine {name}` needs cpu {needs}"));
                    return fail;
                }
                (true, 0, false)
            }
            Dir::Case(..) => {
                if self.cpu.map(|c| c.name()) != Some("sc61860") {
                    self.diags.error(span, "`.case` is for cpu sc61860 only");
                    return fail;
                }
                (true, 3, false)
            }
            Dir::Org(e) => {
                if let Some(p) = &self.phase {
                    let ps = p.span;
                    self.diags.push(
                        Diagnostic::error(Some(span), "`.org` inside `.phase`; end the phase with `.dephase` first")
                            .with_note(Some(ps), "the phase starts here"),
                    );
                    return fail;
                }
                let Some(v) = self.eval1_in(e, i, 0, ADDRESS_LIMIT as i64 - 1, "address") else { return fail };
                self.outs[self.cur].lc = v as u32;
                (true, 0, true)
            }
            Dir::Bank { name, name_span, opts } => self.pass1_bank(i, name, *name_span, opts, span),
            Dir::Phase(e) => {
                if let Some(p) = &self.phase {
                    let ps = p.span;
                    self.diags.push(
                        Diagnostic::error(Some(span), "`.phase` inside `.phase`")
                            .with_note(Some(ps), "the phase starts here"),
                    );
                    return fail;
                }
                let Some(v) = self.eval1_in(e, i, 0, ADDRESS_LIMIT as i64 - 1, "address") else { return fail };
                self.phase = Some(OpenPhase { load: self.outs[self.cur].lc, run: v as u32, span, out: self.cur });
                (true, 0, true)
            }
            Dir::Dephase => {
                let Some(p) = self.phase.take() else {
                    self.diags.error(span, "`.dephase` without `.phase`");
                    return fail;
                };
                let size = self.outs[p.out].lc - p.load;
                self.phases.push(Phase { output: p.out, load: p.load, run: p.run, size });
                (true, 0, true)
            }
            Dir::Include(..) | Dir::Assert(..) => (true, 0, false),
            Dir::Incbin { offset, len, .. } => {
                let Some(total) = self.lines[i].incbin.as_ref().map(|b| b.len()) else { return fail };
                let off = match offset {
                    Some(e) => match self.eval1_in(e, i, 0, total as i64, "offset") {
                        Some(v) => v as usize,
                        None => return fail,
                    },
                    None => 0,
                };
                let n = match len {
                    Some(e) => match self.eval1_in(e, i, 0, (total - off) as i64, "length") {
                        Some(v) => v as usize,
                        None => return fail,
                    },
                    None => total - off,
                };
                self.incbin_slice.insert(i, (off, n));
                (true, n as u32, false)
            }
            Dir::Db(items) => {
                let n: usize = items.iter().map(|it| if let DataItem::Str(s, _) = it { s.len() } else { 1 }).sum();
                (true, n as u32, false)
            }
            Dir::Dw(es) => {
                if self.cpu.is_none() {
                    self.diags.error(span, "`.dw` needs a cpu for its byte order: add `.cpu NAME` or pass --cpu");
                    return fail;
                }
                (true, 2 * es.len() as u32, false)
            }
            Dir::Ds(n, _) => match self.eval1_in(n, i, 0, ADDRESS_LIMIT as i64, "count") {
                Some(v) => (true, v as u32, false),
                None => fail,
            },
        }
    }

    fn pass1_bank(
        &mut self,
        i: usize,
        name: &str,
        name_span: Span,
        opts: &[crate::parser::BankOpt],
        span: Span,
    ) -> (bool, u32, bool) {
        let fail = (false, 0, false);
        if let Some(p) = &self.phase {
            let ps = p.span;
            self.diags.push(
                Diagnostic::error(Some(span), "`.bank` inside `.phase`").with_note(Some(ps), "the phase starts here"),
            );
            return fail;
        }
        let (mut size, mut fill, mut base, mut number) = (None, None, None, None);
        let mut ok = true;
        for o in opts {
            let lim = ADDRESS_LIMIT as i64;
            let slot = match o.key.as_str() {
                "size" => (&mut size, 1, lim),
                "fill" => (&mut fill, -128, 255),
                "base" => (&mut base, 0, lim - 1),
                "number" => (&mut number, 0, i64::MAX),
                _ => {
                    self.diags.error(
                        o.key_span,
                        format!("unknown bank option `{}`; known: size=, fill=, base=, number=", o.key),
                    );
                    ok = false;
                    continue;
                }
            };
            if slot.0.is_some() {
                self.diags.error(o.key_span, format!("`{}=` is given twice", o.key));
                ok = false;
                continue;
            }
            let (lo, hi) = (slot.1, slot.2);
            let v = self.eval1_in(&o.value, i, lo, hi, &o.key);
            match o.key.as_str() {
                "size" => size = v,
                "fill" => fill = v,
                "base" => base = v,
                _ => number = v,
            }
            ok &= v.is_some();
        }
        if !ok {
            return fail;
        }
        if let Some(k) = self.outs.iter().position(|o| o.name.as_deref() == Some(name)) {
            let o = &self.outs[k];
            let same = size.is_none_or(|v| o.size == Some(v as u32))
                && fill.is_none_or(|v| o.fill == v as u8)
                && base.is_none_or(|v| o.base == Some(v as u32))
                && number.is_none_or(|v| o.number == Some(v));
            if !same {
                let at = o.opened_at;
                self.diags.push(
                    Diagnostic::error(Some(name_span), format!("bank {name} was opened with other options"))
                        .with_note(at, "opened here"),
                );
                return fail;
            }
            self.cur = k;
        } else {
            self.outs.push(OutState {
                name: Some(name.to_string()),
                opened_at: Some(name_span),
                size: size.map(|v| v as u32),
                fill: fill.map(|v| v as u8).unwrap_or(0xFF),
                base: base.map(|v| v as u32),
                number,
                lc: base.unwrap_or(0) as u32,
                ..Default::default()
            });
            self.cur = self.outs.len() - 1;
        }
        (true, 0, true)
    }

    /// Start and end of every output, checked against `base=` and `size=`.
    fn place_outputs(&mut self) {
        let mut next = 0;
        for k in 0..self.outs.len() {
            let o = &self.outs[k];
            if o.written.is_empty() && o.size.is_none() {
                continue;
            }
            let lowest = o.written.keys().next().copied();
            let highest = o.written.values().map(|&(e, _)| e).max();
            let start = o.base.or(lowest).unwrap_or(0);
            let end = match o.size {
                Some(s) => start as u64 + s as u64,
                None => highest.unwrap_or(start) as u64,
            };
            let label = o.name.clone().unwrap_or_else(|| "main".into());
            if end > ADDRESS_LIMIT as u64 {
                if let Some(at) = o.opened_at {
                    self.diags.error(at, format!("bank {label} would end beyond 0xFFFF (0x{start:04X} + size)"));
                }
                continue;
            }
            let end = end as u32;
            let mut bad = None;
            for (&s, &(e, by)) in &o.written {
                if s < start {
                    bad = Some((by, format!("bytes at 0x{s:04X} lie below the base 0x{start:04X} of bank {label}")));
                    break;
                }
                if e > end {
                    bad = Some((
                        by,
                        format!(
                            "bytes at 0x{:04X} lie beyond the size of bank {label} (0x{start:04X}..0x{end:04X})",
                            s.max(end)
                        ),
                    ));
                    break;
                }
            }
            if let Some((by, msg)) = bad {
                let sp = self.stmt_span(by);
                self.diags.error(sp, msg);
                continue;
            }
            let o = &mut self.outs[k];
            o.range = Some((start, end));
            o.final_index = Some(next);
            next += 1;
        }
    }

    // ------------------------------------------------------------------ pass 2

    fn pass2(&mut self) -> (Vec<Output>, Vec<Row>, Vec<LineRecord>) {
        let mut bufs: Vec<Option<Vec<u8>>> =
            self.outs.iter().map(|o| o.range.map(|(s, e)| vec![o.fill; (e - s) as usize])).collect();
        let mut rows = Vec::with_capacity(self.lines.len());
        let mut records: Vec<LineRecord> = Vec::new();
        let mut roots: Vec<Option<usize>> = Vec::new();
        for i in 0..self.lines.len() {
            let p = self.layout[i];
            let fl = &self.lines[i];
            let mut row = Row {
                src: fl.src,
                line: fl.line,
                marker: fl.marker.clone(),
                skipped: fl.skipped,
                cond: fl.cond.map(|v| v != 0),
                ..Default::default()
            };
            if fl.src >= VIRTUAL {
                let depth = self.expansions[(fl.src - VIRTUAL) as usize].depth;
                row.expansion = Some((self.line_text(fl.src, fl.line).to_string(), depth));
                let at = self.place(Span::new(fl.src, fl.line, 1, 1));
                (row.src, row.line) = (at.source, at.line);
            }
            let call = fl.call;
            let Some(line) = self.lines[i].parsed.take() else {
                rows.push(row);
                continue;
            };
            let cx = Ctx { dollar: p.run as i64, limit: None, load: None };
            if !line.labels.is_empty() || call {
                row.addr = Some((p.out, p.load, p.run));
            }
            let mut bytes: Option<Vec<u8>> = None;
            let mut col_span = None;
            match &line.body {
                Body::Empty => {}
                Body::Const { name, name_span, .. } => row.value = self.pass2_const(i, name, *name_span),
                Body::Insn { mnem, span, ops } if p.ok => {
                    col_span = Some(*span);
                    let c = self.cpu.expect("pass 1 accepted an instruction without a cpu");
                    if self.opts.warnings.cross_bank {
                        self.check_cross_bank(p.out, ops);
                    }
                    let mut out = Vec::new();
                    let mut env = Env2 { syms: &self.syms, diags: &mut self.diags, pc: p.run as i64 };
                    match c.encode(mnem, ops, &mut env, &mut out) {
                        Ok(()) => bytes = Some(out),
                        Err(e) => self.insn_error(c, mnem, *span, e),
                    }
                }
                Body::Insn { .. } => {}
                Body::Dir { dir, span } => {
                    col_span = Some(*span);
                    match dir {
                        Dir::Org(_) | Dir::Bank { .. } | Dir::Phase(_) | Dir::Dephase if p.ok => {
                            row.addr = Some((p.out, p.load, p.run));
                            row.hide_addr = matches!(dir, Dir::Bank { .. });
                        }
                        Dir::Assert(e, msg) => self.pass2_assert(e, msg.as_deref(), cx),
                        _ if p.ok && p.size > 0 => bytes = self.pass2_data(i, dir, cx),
                        _ => {}
                    }
                    if let Dir::Ds(..) = dir {
                        row.elided = p.size.saturating_sub(4);
                    }
                }
            }
            if let Some(mut b) = bytes {
                let span = col_span.unwrap_or(Span::new(row.src, row.line, 1, 1));
                if b.len() != p.size as usize {
                    self.diags
                        .error(span, format!("internal error: {} bytes encoded, {} placed in pass 1", b.len(), p.size));
                    b.resize(p.size as usize, self.outs[p.out].fill);
                }
                if let (Some(buf), Some((start, _)), Some(fi)) =
                    (&mut bufs[p.out], self.outs[p.out].range, self.outs[p.out].final_index)
                {
                    let off = (p.load - start) as usize;
                    buf[off..off + b.len()].copy_from_slice(&b);
                    // An expansion's adjacent bytes form one record: the debugger steps over a call (syntax §9).
                    let root = self.root_expansion(span.source);
                    match records.last_mut() {
                        Some(r)
                            if root.is_some()
                                && roots.last() == Some(&root)
                                && r.output == fi
                                && r.load + r.len == p.load
                                && r.run + r.len == p.run =>
                        {
                            r.len += p.size
                        }
                        _ => {
                            records.push(LineRecord { output: fi, load: p.load, run: p.run, len: p.size, span });
                            roots.push(root);
                        }
                    }
                }
                row.addr = Some((p.out, p.load, p.run));
                if row.elided > 0 {
                    b.truncate(4);
                }
                row.bytes = b;
            }
            self.lines[i].parsed = Some(line);
            rows.push(row);
        }
        // Rows name raw output indexes; turn them into final ones.
        for r in &mut rows {
            if let Some((o, l, ru)) = r.addr {
                r.addr = self.outs[o].final_index.map(|f| (f, l, ru));
            }
        }
        let outputs = self
            .outs
            .iter()
            .zip(bufs)
            .filter_map(|(o, b)| {
                let (start, _) = o.range?;
                Some(Output {
                    bank: o.name.clone(),
                    number: o.number,
                    start,
                    bytes: b?,
                    fill: o.fill,
                    sized: o.size.is_some(),
                })
            })
            .collect();
        (outputs, rows, records)
    }

    fn pass2_const(&mut self, i: usize, name: &str, span: Span) -> Option<i64> {
        let &k = self.syms.index.get(name)?;
        let d = &self.syms.defs[k];
        if d.kind != Some(SymbolKind::Const) {
            return None;
        }
        let v = match self.syms.value_of(name, span, Ctx { dollar: 0, limit: None, load: None }) {
            Ok(v) => v,
            Err(e) => {
                self.diags.push(e);
                return None;
            }
        };
        if d.stmt == i {
            if let Some(b) = &d.bank_expr
                && let Err(e) = self.syms.eval(b, Ctx { dollar: d.dollar.get().unwrap_or(0), limit: None, load: None })
            {
                self.diags.push(e);
            }
            return Some(v);
        }
        // A repeated definition: the same value, or an error.
        let (_, e, dspan) = d.dups.iter().find(|(s, _, _)| *s == i)?.clone();
        let first = d.span;
        match self.syms.eval(&e, Ctx { dollar: self.layout[i].run as i64, limit: None, load: None }) {
            Ok(w) if w == v => Some(w),
            Ok(w) => {
                self.diags.push(
                    Diagnostic::error(
                        Some(dspan),
                        format!("`{name}` is redefined with another value ({}, was {})", fmt_hex(w), fmt_hex(v)),
                    )
                    .with_note(Some(first), "first defined here"),
                );
                Some(w)
            }
            Err(err) => {
                self.diags.push(err);
                None
            }
        }
    }

    fn pass2_assert(&mut self, e: &Expr, msg: Option<&str>, cx: Ctx) {
        match self.syms.eval(e, cx) {
            Ok(0) => {
                let text = self.span_text(e.span);
                let m = match msg {
                    Some(m) => format!("assertion failed: {m}"),
                    None => format!("assertion failed: {text}"),
                };
                self.diags.error(e.span, m);
            }
            Ok(_) => {}
            Err(d) => self.diags.push(d),
        }
    }

    fn span_text(&self, s: Span) -> String {
        let line = self.line_text(s.source, s.line);
        let a = (s.col as usize - 1).min(line.len());
        let b = (a + s.len as usize).min(line.len());
        line.get(a..b).unwrap_or("").to_string()
    }

    /// Bytes of a data directive.
    fn pass2_data(&mut self, i: usize, dir: &Dir, cx: Ctx) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut ok = true;
        let endian = self.cpu.map(|c| c.endian()).unwrap_or(Endian::Little);
        let eval = |e: &Expr, syms: &Symbols, diags: &mut Diags| match syms.eval(e, cx) {
            Ok(v) => Some(v),
            Err(d) => {
                diags.push(d);
                None
            }
        };
        let byte = |e: &Expr, out: &mut Vec<u8>, what: &str, syms: &Symbols, diags: &mut Diags| -> bool {
            match eval(e, syms, diags).map(|v| check_byte(v, e.span, what)) {
                Some(Ok(b)) => {
                    out.push(b);
                    true
                }
                Some(Err(d)) => {
                    diags.push(d);
                    out.push(0);
                    false
                }
                None => {
                    out.push(0);
                    false
                }
            }
        };
        match dir {
            Dir::Db(items) => {
                for it in items {
                    match it {
                        DataItem::Str(s, _) => out.extend_from_slice(s),
                        DataItem::Expr(e) => ok &= byte(e, &mut out, "a byte", &self.syms, &mut self.diags),
                    }
                }
            }
            Dir::Dw(es) => {
                for e in es {
                    let w = match self.syms.eval(e, cx).and_then(|v| check_word(v, e.span, "a word")) {
                        Ok(w) => w,
                        Err(d) => {
                            self.diags.push(d);
                            ok = false;
                            0
                        }
                    };
                    push_word(&mut out, w, endian);
                }
            }
            Dir::Case(k, a) => {
                ok &= byte(k, &mut out, "the key byte", &self.syms, &mut self.diags);
                let w = match self.syms.eval(a, cx).and_then(|v| check_word(v, a.span, "the address word")) {
                    Ok(w) => w,
                    Err(d) => {
                        self.diags.push(d);
                        ok = false;
                        0
                    }
                };
                push_word(&mut out, w, Endian::Big);
            }
            Dir::Ds(_, fill) => {
                let size = self.layout[i].size as usize;
                let f = match fill {
                    None => self.outs[self.layout[i].out].fill,
                    Some(e) => {
                        let mut one = Vec::new();
                        ok &= byte(e, &mut one, "the fill byte", &self.syms, &mut self.diags);
                        one[0]
                    }
                };
                out.resize(size, f);
            }
            Dir::Incbin { .. } => {
                let (off, n) = *self.incbin_slice.get(&i)?;
                out.extend_from_slice(&self.lines[i].incbin.as_ref()?[off..off + n]);
            }
            _ => return None,
        }
        ok.then_some(out)
    }

    fn check_cross_bank(&mut self, cur: usize, ops: &[Operand]) {
        let Some((cs, ce)) = self.outs[cur].range else { return };
        let mut warn = Vec::new();
        for op in ops {
            op.for_each_expr(&mut |e| {
                e.for_each_sym(true, &mut |name, span| {
                    let Some(d) = self.syms.get(name) else { return };
                    let Some((_, o)) = d.label else { return };
                    if o == cur {
                        return;
                    }
                    let Some((s, e)) = self.outs[o].range else { return };
                    if s < ce && cs < e {
                        let here = self.outs[cur].name.clone().unwrap_or_else(|| "main".into());
                        let there = self.outs[o].name.clone().unwrap_or_else(|| "main".into());
                        warn.push((span, format!("bank {here} refers to {there}:{name} directly, and the two banks share addresses; use the slot or stub")));
                    }
                })
            });
        }
        for (span, msg) in warn {
            self.diags.warning(span, msg);
        }
    }

    // ------------------------------------------------------------------ results

    fn finish(mut self, outputs: Vec<Output>, rows: Vec<Row>, mut records: Vec<LineRecord>) -> Assembly {
        self.defines_used.extend(self.syms.used_defines.borrow().iter().cloned());
        for (name, _) in &self.opts.defines {
            if !self.defines_used.contains(name) {
                self.diags.push(Diagnostic::warning(None, format!("-D {name}: the source has no `{name} ?= …`")));
            }
        }
        let mut symbols = Vec::new();
        for d in &self.syms.defs {
            let Some(kind) = d.kind else { continue };
            let cx = Ctx { dollar: 0, limit: None, load: None };
            let (value, bank, output) = match d.label {
                Some((v, o)) => (v, d.label_bank, self.outs[o].final_index),
                None if kind == SymbolKind::Const => {
                    let v = match self.syms.value_of(&d.name, d.span, cx) {
                        Ok(v) => v,
                        Err(e) => {
                            self.diags.push(e);
                            continue;
                        }
                    };
                    let bank = match &d.bank_expr {
                        Some(b) => {
                            self.syms.eval(b, Ctx { dollar: d.dollar.get().unwrap_or(0), limit: None, load: None }).ok()
                        }
                        None => None,
                    };
                    (v, bank, None)
                }
                None => continue, // a label pass 1 never placed (its line failed)
            };
            let defined_at = self.place(d.span);
            symbols.push(Symbol { name: d.name.clone(), value, bank, output, kind, defined_at });
        }
        let phases =
            self.phases.iter().filter_map(|p| Some(Phase { output: self.outs[p.output].final_index?, ..*p })).collect();
        // Source order: by the first flat line of each (file, line); diagnostics without a place go last.
        let mut order: HashMap<(SourceId, u32), usize> = HashMap::new();
        for (i, l) in self.lines.iter().enumerate() {
            order.entry((l.src, l.line)).or_insert(i);
        }
        let mut diagnostics = std::mem::take(&mut self.diags.list);
        diagnostics.sort_by_key(|d| match d.span {
            Some(s) => order.get(&(s.source, s.line)).copied().unwrap_or(usize::MAX - 1),
            None => usize::MAX,
        });
        // Places in expansions become the call lines, with the macro notes (syntax §8).
        let mut seen = HashSet::new();
        diagnostics.retain_mut(|d| {
            if let Some(s) = d.span
                && s.source >= VIRTUAL
            {
                let (at, mut notes) = self.resolve(s);
                d.span = Some(at);
                notes.append(&mut d.notes);
                d.notes = notes;
            }
            for n in &mut d.notes {
                if let Some(s) = n.span
                    && s.source >= VIRTUAL
                {
                    n.span = Some(self.place(s));
                }
            }
            seen.insert((d.span, d.message.clone()))
        });
        for r in &mut records {
            r.span = self.place(r.span);
        }
        Assembly {
            cpu: self.cpu.map(|c| c.name().to_string()),
            machine: self.machine.as_ref().map(|(m, _)| m.clone()),
            outputs,
            symbols,
            lines: records,
            phases,
            sources: self.sources,
            diagnostics,
            rows,
        }
    }
}

struct Env2<'s> {
    syms: &'s Symbols,
    diags: &'s mut Diags,
    pc: i64,
}

impl Env for Env2<'_> {
    fn eval(&mut self, e: &Expr) -> Result<i64, InsnError> {
        self.syms.eval(e, Ctx { dollar: self.pc, limit: None, load: None }).map_err(|d| {
            self.diags.push(d);
            InsnError::Reported
        })
    }

    fn pc(&self) -> i64 {
        self.pc
    }
}
