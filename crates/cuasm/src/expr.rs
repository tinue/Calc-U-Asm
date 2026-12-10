//! Expressions: the tree the parser builds and the CPU back-ends inspect for operand shapes.

use crate::diag::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Plus,
    Not,
    LogNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Mul,
    Div,
    Rem,
    Add,
    Sub,
    Shl,
    Shr,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Xor,
    Or,
    LogAnd,
    LogOr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Lo,
    Hi,
    Bank,
    /// `hasbank(sym)`: 1 when `bank(sym)` has a value, else 0.
    HasBank,
    /// `defined(NAME)`: only in conditions (syntax §10).
    Defined,
    /// `machine(NAME)`: 1 when `.machine` names NAME; only in conditions.
    Machine,
    /// `mem(MODULE)`, `mem1(…)`, `mem2(…)`: 1 when that slot's directive names MODULE; only in conditions.
    Mem(crate::machine::Slot),
}

impl Func {
    /// Every function (an editor highlights their names).
    pub const ALL: [Func; 9] = [
        Func::Lo,
        Func::Hi,
        Func::Bank,
        Func::HasBank,
        Func::Defined,
        Func::Machine,
        Func::Mem(crate::machine::Slot::Mem),
        Func::Mem(crate::machine::Slot::Mem1),
        Func::Mem(crate::machine::Slot::Mem2),
    ];

    pub fn from_name(name: &str) -> Option<Func> {
        Func::ALL.into_iter().find(|f| f.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Func::Lo => "lo",
            Func::Hi => "hi",
            Func::Bank => "bank",
            Func::HasBank => "hasbank",
            Func::Defined => "defined",
            Func::Machine => "machine",
            Func::Mem(slot) => slot.name(),
        }
    }

    /// Whether the argument is a name the function looks at, not a value it uses.
    pub fn takes_name(self) -> bool {
        matches!(self, Func::Bank | Func::HasBank | Func::Defined | Func::Machine | Func::Mem(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind {
    Num(i64),
    /// A character literal: a number, kept apart for the listing and for CPUs that care.
    Char(i64),
    /// A name: a symbol, or a register where the CPU reserves it. Local names (`.x`) are made full
    /// (`Global.x`) before assembly.
    Sym(String),
    /// `$`
    Dollar,
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Func, Box<Expr>),
    /// `( … )` as written. Kept so that a CPU can tell `(x)` (memory) from `x`.
    Paren(Box<Expr>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    /// The name, if the expression is a bare name.
    pub fn as_sym(&self) -> Option<&str> {
        match &self.kind {
            ExprKind::Sym(s) => Some(s),
            _ => None,
        }
    }

    /// Calls `f` on every name in the expression, except the name inside `bank(…)` and the other functions that
    /// take a name.
    pub fn for_each_sym(&self, f: &mut dyn FnMut(&str, Span)) {
        match &self.kind {
            ExprKind::Sym(s) => f(s, self.span),
            ExprKind::Num(_) | ExprKind::Char(_) | ExprKind::Dollar => {}
            ExprKind::Unary(_, a) | ExprKind::Paren(a) => a.for_each_sym(f),
            ExprKind::Call(func, a) => {
                if !func.takes_name() {
                    a.for_each_sym(f)
                }
            }
            ExprKind::Binary(_, a, b) => {
                a.for_each_sym(f);
                b.for_each_sym(f);
            }
            ExprKind::Cond(a, b, c) => {
                a.for_each_sym(f);
                b.for_each_sym(f);
                c.for_each_sym(f);
            }
        }
    }

    /// Calls `f` on every name in the expression, the names inside `bank(…)` and the like included.
    pub fn for_each_name(&self, f: &mut dyn FnMut(&str, Span)) {
        match &self.kind {
            ExprKind::Sym(s) => f(s, self.span),
            ExprKind::Num(_) | ExprKind::Char(_) | ExprKind::Dollar => {}
            ExprKind::Unary(_, a) | ExprKind::Paren(a) | ExprKind::Call(_, a) => a.for_each_name(f),
            ExprKind::Binary(_, a, b) => {
                a.for_each_name(f);
                b.for_each_name(f);
            }
            ExprKind::Cond(a, b, c) => {
                a.for_each_name(f);
                b.for_each_name(f);
                c.for_each_name(f);
            }
        }
    }

    /// Rewrites every name with `f` (used to make local names full).
    pub fn map_syms(&mut self, f: &mut dyn FnMut(&mut String, Span)) {
        let span = self.span;
        match &mut self.kind {
            ExprKind::Sym(s) => f(s, span),
            ExprKind::Num(_) | ExprKind::Char(_) | ExprKind::Dollar => {}
            ExprKind::Unary(_, a) | ExprKind::Paren(a) | ExprKind::Call(_, a) => a.map_syms(f),
            ExprKind::Binary(_, a, b) => {
                a.map_syms(f);
                b.map_syms(f);
            }
            ExprKind::Cond(a, b, c) => {
                a.map_syms(f);
                b.map_syms(f);
                c.map_syms(f);
            }
        }
    }
}

/// An instruction operand, by shape (syntax §5: sizes depend on the shape only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operand {
    /// A value or a register name.
    Expr(Expr),
    /// The whole operand in parentheses: `(x)`, `(0x40)`, `(ix + 0x12)`.
    Indirect(Expr, Span),
    /// `#` and an operand: LH5801 `#(0x7800)`, `#(L)`.
    Hash(Box<Operand>, Span),
}

impl Operand {
    pub fn span(&self) -> Span {
        match self {
            Operand::Expr(e) => e.span,
            Operand::Indirect(_, s) | Operand::Hash(_, s) => *s,
        }
    }

    pub fn for_each_expr_mut(&mut self, f: &mut dyn FnMut(&mut Expr)) {
        match self {
            Operand::Expr(e) | Operand::Indirect(e, _) => f(e),
            Operand::Hash(o, _) => o.for_each_expr_mut(f),
        }
    }

    pub fn for_each_expr(&self, f: &mut dyn FnMut(&Expr)) {
        match self {
            Operand::Expr(e) | Operand::Indirect(e, _) => f(e),
            Operand::Hash(o, _) => o.for_each_expr(f),
        }
    }
}
