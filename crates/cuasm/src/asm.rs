//! The passes (PLAN §5).
//!
//! - **load**: read the main source and its includes into one flat list of lines (one statement each), make
//!   local names full, register every symbol definition, pick the CPU.
//! - **pass 1**: sizes (from shapes), addresses, outputs, labels. Values needed here must be defined earlier.
//! - **pass 2**: evaluate and encode, write the bytes.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::cpu::{self, Cpu, Endian, Env, InsnError};
use crate::diag::{Diagnostic, Diags, SourceId, Span};
use crate::expr::{BinOp, Expr, ExprKind, Func, Operand, UnOp};
use crate::parser::{Body, DataItem, Dir, Line, parse_line};
use crate::{
    ADDRESS_LIMIT, Assembly, LineRecord, Options, Output, Phase, Resolver, Row, SourceFile, Symbol, SymbolKind, md5,
};

const MAX_INCLUDE_DEPTH: usize = 32;

struct FlatLine {
    src: SourceId,
    line: u32,
    /// None when the line did not parse (its error is already reported).
    parsed: Option<Line>,
    marker: Option<String>,
    /// `.incbin` contents, read during load.
    incbin: Option<Vec<u8>>,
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
}

/// How an expression is evaluated: `$`, and in pass 1 the last statement whose symbols may be used.
#[derive(Clone, Copy)]
struct Ctx {
    dollar: i64,
    limit: Option<usize>,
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
            },
        })
    }

    fn lookup(&self, name: &str, span: Span, cx: Ctx) -> Result<&SymDef, Diagnostic> {
        let Some(d) = self.get(name) else {
            return Err(Diagnostic::error(Some(span), format!("undefined symbol `{name}`")));
        };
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
        let r = self.eval(expr, Ctx { dollar, limit: cx.limit });
        d.busy.set(false);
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
            Some(b) => Ok(Some(self.eval(b, Ctx { dollar: d.dollar.get().unwrap_or(0), limit: cx.limit })?)),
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
    let syms = Symbols { defs: Vec::new(), index: HashMap::new() };
    syms.eval(e, Ctx { dollar: 0, limit: None }).map_err(|d| d.message)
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
}

pub(crate) fn assemble(main: &str, resolver: &mut dyn Resolver, opts: &Options) -> Assembly {
    let mut a = Asm {
        opts,
        resolver,
        sources: Vec::new(),
        source_index: HashMap::new(),
        lines: Vec::new(),
        syms: Symbols { defs: Vec::new(), index: HashMap::new() },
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
        let path = self.sources[id as usize].path.clone();
        for (n, raw) in text.lines().enumerate() {
            let line_no = n as u32 + 1;
            let parsed = match parse_line(raw, id, line_no) {
                Ok(l) => Some(l),
                Err(e) => {
                    self.diags.error(e.span, e.msg);
                    None
                }
            };
            let idx = self.lines.len();
            let marker = self.pending_marker.take();
            self.lines.push(FlatLine { src: id, line: line_no, parsed, marker, incbin: None });
            self.register(idx, scope);

            let Some(Line { body: Body::Dir { dir, span }, .. }) = &self.lines[idx].parsed else { continue };
            let span = *span;
            match dir.clone() {
                Dir::Include(file, file_span) => {
                    if self.include_stack.len() > MAX_INCLUDE_DEPTH {
                        self.diags.error(file_span, format!("includes nested deeper than {MAX_INCLUDE_DEPTH}"));
                        continue;
                    }
                    match self.resolver.load(Some(&path), &file) {
                        Ok(t) => {
                            if self.include_stack.contains(&t.path) {
                                self.diags.error(file_span, format!("`{}` includes itself", t.path));
                                continue;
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
                Dir::Incbin { path: file, path_span, .. } => match self.resolver.load_binary(Some(&path), &file) {
                    Ok(bytes) => self.lines[idx].incbin = Some(bytes),
                    Err(e) => self.diags.error(path_span, format!("cannot read {file}: {e}")),
                },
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
    }

    /// Makes local names full and records the line's symbol definitions.
    fn register(&mut self, idx: usize, scope: &mut Option<String>) {
        let Some(mut line) = self.lines[idx].parsed.take() else { return };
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
                *scope = Some(l.name.clone());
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
        let cx = Ctx { dollar: self.run_now() as i64, limit: Some(stmt) };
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
        let mut records = Vec::new();
        for i in 0..self.lines.len() {
            let p = self.layout[i];
            let fl = &self.lines[i];
            let mut row = Row { src: fl.src, line: fl.line, marker: fl.marker.clone(), ..Default::default() };
            let Some(line) = self.lines[i].parsed.take() else {
                rows.push(row);
                continue;
            };
            let cx = Ctx { dollar: p.run as i64, limit: None };
            if !line.labels.is_empty() {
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
                    records.push(LineRecord { output: fi, load: p.load, run: p.run, len: p.size, span });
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
        let v = match self.syms.value_of(name, span, Ctx { dollar: 0, limit: None }) {
            Ok(v) => v,
            Err(e) => {
                self.diags.push(e);
                return None;
            }
        };
        if d.stmt == i {
            if let Some(b) = &d.bank_expr
                && let Err(e) = self.syms.eval(b, Ctx { dollar: d.dollar.get().unwrap_or(0), limit: None })
            {
                self.diags.push(e);
            }
            return Some(v);
        }
        // A repeated definition: the same value, or an error.
        let (_, e, dspan) = d.dups.iter().find(|(s, _, _)| *s == i)?.clone();
        let first = d.span;
        match self.syms.eval(&e, Ctx { dollar: self.layout[i].run as i64, limit: None }) {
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
        let text = &self.sources[s.source as usize].text;
        let line = text.lines().nth(s.line as usize - 1).unwrap_or("");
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

    fn finish(mut self, outputs: Vec<Output>, rows: Vec<Row>, records: Vec<LineRecord>) -> Assembly {
        for (name, _) in &self.opts.defines {
            if !self.defines_used.contains(name) {
                self.diags.push(Diagnostic::warning(None, format!("-D {name}: the source has no `{name} ?= …`")));
            }
        }
        let mut symbols = Vec::new();
        for d in &self.syms.defs {
            let Some(kind) = d.kind else { continue };
            let cx = Ctx { dollar: 0, limit: None };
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
                        Some(b) => self.syms.eval(b, Ctx { dollar: d.dollar.get().unwrap_or(0), limit: None }).ok(),
                        None => None,
                    };
                    (v, bank, None)
                }
                None => continue, // a label pass 1 never placed (its line failed)
            };
            symbols.push(Symbol { name: d.name.clone(), value, bank, output, kind, defined_at: d.span });
        }
        let phases =
            self.phases.iter().filter_map(|p| Some(Phase { output: self.outs[p.output].final_index?, ..*p })).collect();
        // Source order: by the first flat line of each (file, line); diagnostics without a place go last.
        let mut order: HashMap<(SourceId, u32), usize> = HashMap::new();
        for (i, l) in self.lines.iter().enumerate() {
            order.entry((l.src, l.line)).or_insert(i);
        }
        let mut diagnostics = self.diags.list;
        diagnostics.sort_by_key(|d| match d.span {
            Some(s) => order.get(&(s.source, s.line)).copied().unwrap_or(usize::MAX - 1),
            None => usize::MAX,
        });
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
        self.syms.eval(e, Ctx { dollar: self.pc, limit: None }).map_err(|d| {
            self.diags.push(d);
            InsnError::Reported
        })
    }

    fn pc(&self) -> i64 {
        self.pc
    }
}
