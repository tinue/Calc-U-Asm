//! LH5801 (PC-1500) and LH5803 (the PC-1600's second CPU, an alias: PLAN decision 11). The table is
//! `tables/lh5801.toml`, exported from PC-1600-ROM-Dev's `lh5801.py`; this file matches operand shapes to its rows
//! and adds what a table cannot say (PLAN §1):
//!
//! - a branch picks its forward or backward opcode from the target (forward for a distance of 0, as sdas does);
//!   `lop` has only the backward one. The distance counts from the next instruction; both opcodes are two bytes,
//!   so the size never depends on the target;
//! - `vej V` is the one-byte opcode V itself, an even vector C0..F6.
//!
//! Shapes: a register name (`xl`, `x`, `a` …), memory at a register `(x)` and in ME1 `#(x)`, memory at an address
//! `(ADDR)` and `#(ADDR)`, and a plain value. The FD page and the ME1 forms are only rows with the FD prefix.

use super::{Cpu, Endian, Env, InsnError, fit_byte, fit_word, fmt_hex};
use crate::expr::{Expr, Operand};

/// One operand of a table row (see the header of `tables/lh5801.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// The register, by its lower-case name.
    Reg(&'static str),
    /// `(r)`: memory at a 16-bit register.
    Mem(&'static str),
    /// `#(r)`: the same in ME1.
    Me1(&'static str),
    Imm8,
    Imm16,
    /// `(ADDR)`.
    Abs,
    /// `#(ADDR)`.
    Me1Abs,
    /// A branch target, one byte.
    Rel,
    /// The vector byte of `vmj` and the conditional vector calls.
    Vec,
    /// `vej`'s vector, folded into the opcode.
    Vej,
}

impl Shape {
    fn size(self) -> u32 {
        match self {
            Shape::Reg(_) | Shape::Mem(_) | Shape::Me1(_) | Shape::Vej => 0,
            Shape::Imm8 | Shape::Rel | Shape::Vec => 1,
            Shape::Imm16 | Shape::Abs | Shape::Me1Abs => 2,
        }
    }

    fn text(self) -> String {
        match self {
            Shape::Reg(r) => r.into(),
            Shape::Mem(r) => format!("({r})"),
            Shape::Me1(r) => format!("#({r})"),
            Shape::Imm8 => "BYTE".into(),
            Shape::Imm16 => "WORD".into(),
            Shape::Abs => "(ADDR)".into(),
            Shape::Me1Abs => "#(ADDR)".into(),
            Shape::Rel => "TARGET".into(),
            Shape::Vec => "VECTOR".into(),
            Shape::Vej => "VECTOR".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    None,
    Fwd,
    Back,
}

/// One table row: the opcode `code` (FD `code` when `fd`); `last` ends `vej`'s range.
#[derive(Debug)]
#[allow(dead_code)]
pub(crate) struct Op {
    pub fd: bool,
    pub code: u8,
    pub last: u8,
    pub mnem: &'static str,
    pub ops: &'static [Shape],
    pub dir: Dir,
    pub undoc: bool,
}

impl Op {
    fn size(&self) -> u32 {
        1 + self.fd as u32 + self.ops.iter().map(|s| s.size()).sum::<u32>()
    }
}

#[allow(dead_code)]
mod table {
    use super::{Dir, Op, Shape};
    include!(concat!(env!("OUT_DIR"), "/lh5801_table.rs"));
}
pub(crate) use table::OPS;

/// Register and condition names, the operand words that are not symbols.
pub(crate) const REGISTERS: [&str; 15] =
    ["a", "xl", "xh", "yl", "yh", "ul", "uh", "vl", "vh", "x", "y", "u", "v", "s", "p"];

pub struct Lh5801 {
    name: &'static str,
}
pub static LH5801: Lh5801 = Lh5801 { name: "lh5801" };
pub static LH5803: Lh5801 = Lh5801 { name: "lh5803" };

/// The register an expression names, in lower case.
fn reg(e: &Expr) -> Option<&'static str> {
    let s = e.as_sym()?;
    REGISTERS.iter().copied().find(|r| r.eq_ignore_ascii_case(s))
}

/// Whether an operand has a shape; the value of a value shape, if any.
fn fits(shape: Shape, op: &Operand) -> Option<Option<&Expr>> {
    match (shape, op) {
        (Shape::Reg(r), Operand::Expr(e)) => (reg(e) == Some(r)).then_some(None),
        (Shape::Mem(r), Operand::Indirect(e, _)) => (reg(e) == Some(r)).then_some(None),
        (Shape::Me1(r), Operand::Hash(inner, _)) => match &**inner {
            Operand::Indirect(e, _) => (reg(e) == Some(r)).then_some(None),
            _ => None,
        },
        (Shape::Imm8 | Shape::Imm16 | Shape::Rel | Shape::Vec | Shape::Vej, Operand::Expr(e)) => {
            reg(e).is_none().then_some(Some(e))
        }
        (Shape::Abs, Operand::Indirect(e, _)) => reg(e).is_none().then_some(Some(e)),
        (Shape::Me1Abs, Operand::Hash(inner, _)) => match &**inner {
            Operand::Indirect(e, _) => reg(e).is_none().then_some(Some(e)),
            _ => None,
        },
        _ => None,
    }
}

/// The row of `mnem` whose shapes the operands have (the forward one of a branch pair), with the operands' values.
fn row<'a>(mnem: &str, ops: &'a [Operand]) -> Result<(&'static Op, Vec<Option<&'a Expr>>), InsnError> {
    let mut rows = OPS.iter().filter(|o| o.mnem == mnem).peekable();
    if rows.peek().is_none() {
        return Err(InsnError::Unknown);
    }
    let mut forms = Vec::new();
    for o in rows {
        if o.ops.len() == ops.len() {
            let vals: Option<Vec<_>> = o.ops.iter().zip(ops).map(|(&s, op)| fits(s, op)).collect();
            if let Some(vals) = vals {
                return Ok((o, vals));
            }
        }
        let form = o.ops.iter().map(|s| s.text()).collect::<Vec<_>>().join(", ");
        let form = if form.is_empty() { format!("`{mnem}`") } else { format!("`{mnem} {form}`") };
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
    if let [Operand::Hash(inner, s), ..] | [_, Operand::Hash(inner, s), ..] = ops
        && !matches!(**inner, Operand::Indirect(..))
    {
        return Err(InsnError::At(Some(*s), "`#` is written before parentheses: `#(x)`, `#(ADDR)`".into()));
    }
    let span = ops.first().map(Operand::span);
    Err(InsnError::At(span, format!("no form of `{mnem}` takes these operands; its forms: {}", forms.join(", "))))
}

impl Cpu for Lh5801 {
    fn name(&self) -> &'static str {
        self.name
    }
    fn endian(&self) -> Endian {
        Endian::Big
    }
    fn is_register(&self, ident: &str) -> bool {
        REGISTERS.iter().any(|r| r.eq_ignore_ascii_case(ident))
    }
    fn registers(&self) -> Vec<&'static str> {
        REGISTERS.to_vec()
    }
    fn mnemonics(&self) -> Vec<&'static str> {
        let mut m: Vec<&'static str> = OPS.iter().map(|o| o.mnem).collect();
        m.sort_unstable();
        m.dedup();
        m
    }
    fn size(&self, mnem: &str, ops: &[Operand]) -> Result<u32, InsnError> {
        row(mnem, ops).map(|(o, _)| o.size())
    }
    fn encode(&self, mnem: &str, ops: &[Operand], env: &mut dyn Env, out: &mut Vec<u8>) -> Result<(), InsnError> {
        let (op, vals) = row(mnem, ops)?;
        // Every value first, so that each bad operand is reported.
        let mut got = Vec::new();
        let mut failed = false;
        for e in vals.iter().flatten() {
            match env.eval(e) {
                Ok(v) => got.push(v),
                Err(_) => failed = true,
            }
        }
        if failed {
            return Err(InsnError::Reported);
        }
        let mut vals = vals.into_iter().flatten().zip(got);
        let start = out.len();
        let mut code = op.code;
        let mut tail = Vec::new();
        for &shape in op.ops {
            match shape {
                Shape::Reg(_) | Shape::Mem(_) | Shape::Me1(_) => {}
                Shape::Imm8 | Shape::Vec => {
                    let (e, v) = vals.next().expect("a value per value shape");
                    let what = if shape == Shape::Vec { "a vector byte" } else { "a byte operand" };
                    tail.push(fit_byte(v, what).map_err(|m| InsnError::At(Some(e.span), m))?);
                }
                Shape::Imm16 | Shape::Abs | Shape::Me1Abs => {
                    let (e, v) = vals.next().expect("a value per value shape");
                    let what = if shape == Shape::Imm16 { "a word operand" } else { "an address" };
                    let w = fit_word(v, what).map_err(|m| InsnError::At(Some(e.span), m))?;
                    tail.extend(w.to_be_bytes());
                }
                Shape::Vej => {
                    let (e, v) = vals.next().expect("a value per value shape");
                    if !(0xC0..=0xF6).contains(&v) || v % 2 != 0 {
                        return Err(InsnError::At(
                            Some(e.span),
                            format!("{v} ({}) is not a `vej` vector: an even value 0xC0..0xF6", fmt_hex(v)),
                        ));
                    }
                    code = v as u8;
                }
                Shape::Rel => {
                    let (e, target) = vals.next().expect("a value per value shape");
                    let next = env.pc() + op.size() as i64;
                    let Some(d) = target.checked_sub(next) else {
                        return Err(InsnError::At(Some(e.span), format!("branch target {target} is out of range")));
                    };
                    let back = OPS.iter().find(|o| o.mnem == mnem && o.dir == Dir::Back);
                    let (n, c) = match (op.dir, back) {
                        (Dir::Fwd, Some(b)) if d < 0 => (-d, b.code),
                        (Dir::Fwd, _) => (d, op.code),
                        _ => (-d, op.code),
                    };
                    if n < 0 {
                        return Err(InsnError::At(
                            Some(e.span),
                            format!("`{mnem}` branches backward only, but the target is {d} bytes ahead"),
                        ));
                    }
                    if n > 255 {
                        let dir = if d < 0 { "back" } else { "ahead" };
                        return Err(InsnError::At(
                            Some(e.span),
                            format!("branch target out of range: {n} bytes {dir} of the next instruction, at most 255"),
                        ));
                    }
                    code = c;
                    tail.push(n as u8);
                }
            }
        }
        if op.fd {
            out.push(0xFD);
        }
        out.push(code);
        out.extend(tail);
        debug_assert_eq!(out.len() - start, op.size() as usize);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(src: &str) -> Vec<u8> {
        crate::tests::bytes(&format!(".cpu lh5801\n{src}"))
    }

    fn first_error(src: &str) -> String {
        crate::tests::first_error(&format!(".cpu lh5801\n{src}"))
    }

    #[test]
    fn each_shape_list_has_one_row_but_branch_pairs() {
        for (i, a) in OPS.iter().enumerate() {
            for b in &OPS[i + 1..] {
                if a.mnem == b.mnem && a.ops == b.ops {
                    assert_eq!((a.dir, b.dir), (Dir::Fwd, Dir::Back), "{} {:?}", a.mnem, a.ops);
                }
            }
        }
    }

    #[test]
    fn shapes() {
        assert_eq!(
            bytes("lda xl\nlda (x)\nlda #(u)\nlda (0x7A07)\nLDA #(0xF00A)\nldi a, 0x41\nldi xh, 0x78\nldi s, 0x7BFF"),
            vec![
                0x04, 0x05, 0xFD, 0x25, 0xA5, 0x7A, 0x07, 0xFD, 0xA5, 0xF0, 0x0A, 0xB5, 0x41, 0x48, 0x78, 0xAA, 0x7B,
                0xFF
            ]
        );
        assert_eq!(
            bytes("ani #(0xF00B), 0xFD\nbii (x), 1\nsta #(X)"),
            vec![0xFD, 0xE9, 0xF0, 0x0B, 0xFD, 0x4D, 1, 0xFD, 0x0E]
        );
        assert_eq!(
            bytes("pop u\npsh a\ninc xh\nrtn\nsbc vl\nlda (v)"),
            vec![0xFD, 0x2A, 0xFD, 0xC8, 0xFD, 0x40, 0x9A, 0x30, 0x35]
        );
        assert_eq!(
            bytes("R = 0x7885\nsta (R)\nldi uh, hi(R)\nldi ul, lo(R)"),
            vec![0xAE, 0x78, 0x85, 0x68, 0x78, 0x6A, 0x85]
        );
        assert_eq!(
            bytes("sjp 0xE22B\njmp 0x1234\nvmj 0x3E\nvzs 4"),
            vec![0xBE, 0xE2, 0x2B, 0xBA, 0x12, 0x34, 0xCD, 0x3E, 0xCB, 4]
        );
        assert_eq!(bytes(".dw 0x1234"), vec![0x12, 0x34]);
    }

    #[test]
    fn vej_is_its_vector() {
        assert_eq!(bytes("vej 0xC0\nvej 0xF6\nvej 0xE4"), vec![0xC0, 0xF6, 0xE4]);
        assert_eq!(first_error("vej 0xC1"), "193 (0xC1) is not a `vej` vector: an even value 0xC0..0xF6");
        assert_eq!(first_error("vej 0xF8"), "248 (0xF8) is not a `vej` vector: an even value 0xC0..0xF6");
    }

    #[test]
    fn branches_pick_the_direction() {
        // n counts from the next instruction; 0 is forward.
        assert_eq!(
            bytes(".org 0x100\nL: bch L + 2\nbzs L\nbcr M\nM: lop ul, L\nbch $ + 2 + 255\nbch $ + 2 - 255"),
            vec![0x8E, 0x00, 0x9B, 0x04, 0x81, 0x00, 0x88, 0x08, 0x8E, 0xFF, 0x9E, 0xFF]
        );
        assert_eq!(bytes("L: lop ul, L + 2"), vec![0x88, 0x00]);
        assert_eq!(first_error("L: lop ul, L + 3"), "`lop` branches backward only, but the target is 1 bytes ahead");
        assert_eq!(
            first_error("bch $ + 2 + 256"),
            "branch target out of range: 256 bytes ahead of the next instruction, at most 255"
        );
        assert_eq!(
            first_error("bch $ + 2 - 256"),
            "branch target out of range: 256 bytes back of the next instruction, at most 255"
        );
    }

    #[test]
    fn errors() {
        assert_eq!(first_error("frob"), "unknown instruction `frob` for cpu lh5801");
        assert_eq!(first_error("ldi a, 256").split(" (").next(), Some("256"));
        assert_eq!(
            first_error("inc s"),
            "no form of `inc` takes these operands; its forms: `inc xl`, `inc x`, `inc yl`, `inc y`, `inc ul`, \
             `inc u`, `inc vl`, `inc a`, `inc xh`, `inc yh`, `inc uh`, `inc vh`"
        );
        assert_eq!(first_error("sta #x"), "`#` is written before parentheses: `#(x)`, `#(ADDR)`");
        assert_eq!(first_error("L = 1\nxl: rtn"), "`xl` is a register of cpu lh5801; it cannot be a symbol");
    }

    #[test]
    fn lh5803_is_an_alias() {
        assert_eq!(crate::tests::bytes(".cpu lh5803\nlda #(u)\nrtn"), vec![0xFD, 0x25, 0x9A]);
    }
}
