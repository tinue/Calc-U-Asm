//! Symbols and expression evaluation: definitions, `$`, banks, and what pass 1 may already use.

use super::*;

pub(super) struct SymDef {
    pub(super) name: String,
    pub(super) kind: SymbolKind,
    pub(super) stmt: usize,
    pub(super) span: Span,
    // labels (pass 1): run address and output; the output's bank number and name
    pub(super) label: Option<(i64, usize)>,
    pub(super) label_bank: Option<i64>,
    pub(super) label_bank_name: Option<String>,
    // constants
    pub(super) expr: Option<Expr>,
    pub(super) bank_expr: Option<Expr>,
    /// `$` where the constant is defined (pass 1).
    pub(super) dollar: Option<i64>,
    /// Further definitions of the same constant: (stmt, expr, span). They must give the same value.
    pub(super) dups: Vec<(usize, Expr, Span)>,
    pub(super) cache: Cell<Option<i64>>,
    pub(super) busy: Cell<bool>,
}

#[derive(Default)]
pub(super) struct Symbols {
    pub(super) defs: Vec<SymDef>,
    pub(super) index: HashMap<String, usize>,
    /// `-D` names the source used: by a condition, or as the value of a `?=` constant.
    pub(super) used_defines: RefCell<HashSet<String>>,
}

/// How an expression is evaluated: `$`, and in pass 1 the last statement whose symbols may be used. `load`: a
/// condition, decided while the source is read (syntax §10), with the `-D` values.
#[derive(Clone, Copy)]
pub(super) struct Ctx<'d> {
    pub(super) dollar: i64,
    pub(super) limit: Option<usize>,
    pub(super) load: Option<&'d [(String, i64)]>,
    /// In a condition: the `.machine` and `.mem` names given so far, for `machine()` and `mem()`.
    pub(super) selection: Option<Selection<'d>>,
}

/// The `.machine` names and the `.mem`, `.mem1`, `.mem2` modules (by `Slot::index`), each with where it stands.
#[derive(Clone, Copy)]
pub(super) struct Selection<'d> {
    pub(super) machines: &'d [(String, Span)],
    pub(super) mems: &'d [Vec<(String, Span)>; 3],
}

impl Ctx<'_> {
    /// Pass 2 (and after): every symbol is known.
    pub(super) fn at(dollar: i64) -> Self {
        Ctx { dollar, limit: None, load: None, selection: None }
    }
}

pub(super) type EResult = Result<i64, Diagnostic>;

pub(super) fn overflow(span: Span) -> Diagnostic {
    Diagnostic::error(Some(span), "arithmetic overflow (values are 64-bit)")
}

impl Symbols {
    pub(super) fn get(&self, name: &str) -> Option<&SymDef> {
        self.index.get(name).map(|&i| &self.defs[i])
    }

    pub(super) fn eval(&self, e: &Expr, cx: Ctx) -> EResult {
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
                    let has = if d.kind == SymbolKind::Const { d.bank_expr.is_some() } else { d.label_bank.is_some() };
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
                Func::Machine | Func::Mem(_) => {
                    let what = if *f == Func::Machine { "a machine name" } else { "a module name" };
                    let Some(name) = a.as_sym() else {
                        return Err(Diagnostic::error(Some(a.span), format!("`{}()` takes {what}", f.name())));
                    };
                    let Some(sel) = cx.selection else {
                        return Err(Diagnostic::error(
                            Some(span),
                            format!("`{}()` can only be used in a condition (`.if`, `.elif`)", f.name()),
                        ));
                    };
                    let name = name.to_ascii_lowercase();
                    let (known, given) = match f {
                        Func::Mem(slot) => (machine::check_module(*slot, &name), &sel.mems[slot.index()]),
                        _ => (machine::check_name(&name), &sel.machines.to_vec()),
                    };
                    if let Some(e) = known {
                        return Err(Diagnostic::error(Some(a.span), e));
                    }
                    given.iter().any(|(n, _)| *n == name) as i64
                }
            },
        })
    }

    /// Whether `name` is a symbol defined so far, or a `-D` name (which then counts as used).
    pub(super) fn is_defined(&self, name: &str, defines: Option<&[(String, i64)]>) -> bool {
        if self.index.contains_key(name) {
            return true;
        }
        if defines.is_some_and(|d| d.iter().any(|(n, _)| n == name)) {
            self.used_defines.borrow_mut().insert(name.to_string());
            return true;
        }
        false
    }

    pub(super) fn lookup(&self, name: &str, span: Span, cx: Ctx) -> Result<&SymDef, Diagnostic> {
        let Some(d) = self.get(name) else {
            if cx.load.is_some() {
                return Err(Diagnostic::error(
                    Some(span),
                    format!("`{name}` is not defined above this line; `.ifdef {name}` tests whether it is"),
                ));
            }
            return Err(Diagnostic::error(Some(span), format!("undefined symbol `{name}`")));
        };
        if cx.load.is_some() && d.kind != SymbolKind::Const {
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

    pub(super) fn value_of(&self, name: &str, span: Span, cx: Ctx) -> EResult {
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
        let dollar = d.dollar.unwrap_or(0);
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
    pub(super) fn bank_of(&self, name: &str, span: Span, cx: Ctx) -> Result<Option<i64>, Diagnostic> {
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
            Some(b) => Ok(Some(self.eval(b, Ctx { dollar: d.dollar.unwrap_or(0), ..cx })?)),
            None => Ok(None),
        }
    }
}

pub(super) fn binary(op: BinOp, x: i64, y: i64, span: Span, rspan: Span) -> EResult {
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
    let syms = Symbols::default();
    syms.eval(e, Ctx::at(0)).map_err(|d| d.message)
}
