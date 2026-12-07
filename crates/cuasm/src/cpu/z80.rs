//! Z80 (the PC-1600's main CPU). The table is `tables/z80.toml`, the documented set of Zilog's manual; this file
//! matches operand shapes to its rows and adds what a table cannot say (PLAN §1):
//!
//! - `(ix + d)` / `(iy + d)`: the displacement byte, −128..127, goes after the opcode, or before it in the DD CB /
//!   FD CB rows (`DD CB d op`). `(ix)` is `(ix + 0)` where the instruction has no `(ix)` form of its own (`jp`);
//! - a relative jump counts from the next instruction, −128..127;
//! - `bit`/`res`/`set`'s bit number and `rst`'s target are folded into the opcode, `im`'s mode picks it.
//!
//! Shapes: a register or condition name (`c` is both), memory or a port at a register `(hl)`, `(c)`, memory at
//! an index register plus a displacement, a port number `(n)`, memory at an address `(nn)`, and a plain value.
//! The prefixes CB, DD, ED and FD are only bytes of a row.

use std::borrow::Cow;

use super::{Cpu, Endian, Env, InsnError, fit_byte, fit_word, fmt_hex};
use crate::expr::{BinOp, Expr, ExprKind, Operand};

/// One operand of a table row (see the header of `tables/z80.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// The register or condition, by its lower-case name.
    Reg(&'static str),
    /// `(r)`: memory (or the port) at a register.
    Mem(&'static str),
    /// `(ix + d)`, `(iy + d)`.
    Idx(&'static str),
    Imm8,
    Imm16,
    /// `(n)`: a port number.
    Port,
    /// `(nn)`.
    Abs,
    /// A relative jump target, one byte.
    Rel,
    /// A bit number 0..7, folded into the opcode.
    Bit,
    /// `rst`'s target, folded into the opcode.
    Rst,
    /// `im`'s mode.
    Im,
}

impl Shape {
    fn size(self) -> u32 {
        match self {
            Shape::Reg(_) | Shape::Mem(_) | Shape::Bit | Shape::Rst | Shape::Im => 0,
            Shape::Idx(_) | Shape::Imm8 | Shape::Port | Shape::Rel => 1,
            Shape::Imm16 | Shape::Abs => 2,
        }
    }

    fn text(self) -> String {
        match self {
            Shape::Reg(r) => r.into(),
            Shape::Mem(r) => format!("({r})"),
            Shape::Idx(r) => format!("({r} + D)"),
            Shape::Imm8 => "BYTE".into(),
            Shape::Imm16 => "WORD".into(),
            Shape::Port => "(PORT)".into(),
            Shape::Abs => "(ADDR)".into(),
            Shape::Rel => "TARGET".into(),
            Shape::Bit => "BIT".into(),
            Shape::Rst => "0x00..0x38".into(),
            Shape::Im => "0..2".into(),
        }
    }
}

/// One table row: the prefix (0, one byte, or DD CB / FD CB as 0xDDCB / 0xFDCB), the opcode and the operands.
#[derive(Debug)]
pub(crate) struct Op {
    pub prefix: u16,
    pub code: u8,
    pub mnem: &'static str,
    pub ops: &'static [Shape],
}

impl Op {
    fn prefix_len(&self) -> u32 {
        match self.prefix {
            0 => 0,
            0x01..=0xFF => 1,
            _ => 2,
        }
    }

    fn size(&self) -> u32 {
        self.prefix_len() + 1 + self.ops.iter().map(|s| s.size()).sum::<u32>()
    }
}

mod table {
    use super::{Op, Shape};
    include!(concat!(env!("OUT_DIR"), "/z80_table.rs"));
}
/// `REGISTERS`: register and condition names, the operand words that are not symbols (from build.rs).
pub(crate) use table::{OPS, REGISTERS};

pub struct Z80Cpu;
pub static Z80: Z80Cpu = Z80Cpu;

/// The register `name` (any case) is, in lower case.
pub(crate) fn register(name: &str) -> Option<&'static str> {
    REGISTERS.iter().copied().find(|r| r.eq_ignore_ascii_case(name))
}

/// The register an expression names, in lower case.
fn reg(e: &Expr) -> Option<&'static str> {
    register(e.as_sym()?)
}

/// The leftmost term of a chain of `+` and `-`: where `ix` stands in `ix + 3 - 1`.
fn first_term(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Binary(BinOp::Add | BinOp::Sub, a, _) => first_term(a),
        _ => e,
    }
}

fn first_term_mut(e: &mut Expr) -> &mut Expr {
    if let ExprKind::Binary(BinOp::Add | BinOp::Sub, ..) = e.kind {
        let ExprKind::Binary(_, a, _) = &mut e.kind else { unreachable!() };
        return first_term_mut(a);
    }
    e
}

/// `ix` or `iy`, when an expression is `ix`, or `ix` plus or minus a displacement.
fn index(e: &Expr) -> Option<&'static str> {
    reg(first_term(e)).filter(|r| matches!(*r, "ix" | "iy"))
}

/// The displacement of `(ix + d)`: the expression with `ix` read as 0.
fn displacement(e: &Expr) -> Expr {
    let mut d = e.clone();
    let t = first_term_mut(&mut d);
    t.kind = ExprKind::Num(0);
    d
}

/// Whether an operand has a shape; the value of a value shape, if any.
fn fits(shape: Shape, op: &Operand) -> Option<Option<Cow<'_, Expr>>> {
    match (shape, op) {
        (Shape::Reg(r), Operand::Expr(e)) => (reg(e) == Some(r)).then_some(None),
        (Shape::Mem(r), Operand::Indirect(e, _)) => (reg(e) == Some(r)).then_some(None),
        (Shape::Idx(r), Operand::Indirect(e, _)) => (index(e) == Some(r)).then(|| Some(Cow::Owned(displacement(e)))),
        (Shape::Imm8 | Shape::Imm16 | Shape::Rel | Shape::Bit | Shape::Rst | Shape::Im, Operand::Expr(e)) => {
            reg(e).is_none().then_some(Some(Cow::Borrowed(e)))
        }
        (Shape::Abs | Shape::Port, Operand::Indirect(e, _)) => {
            (reg(e).is_none() && index(e).is_none()).then_some(Some(Cow::Borrowed(e)))
        }
        _ => None,
    }
}

type Vals<'a> = Vec<Option<Cow<'a, Expr>>>;

/// The row of `mnem` whose shapes the operands have, with the operands' values.
fn row<'a>(mnem: &str, ops: &'a [Operand]) -> Result<(&'static Op, Vals<'a>), InsnError> {
    let mut rows = OPS.iter().filter(|o| o.mnem == mnem).peekable();
    if rows.peek().is_none() {
        return Err(InsnError::Unknown);
    }
    for o in rows {
        if o.ops.len() == ops.len() {
            let vals: Option<Vals<'a>> = o.ops.iter().zip(ops).map(|(&s, op)| fits(s, op)).collect();
            if let Some(vals) = vals {
                return Ok((o, vals));
            }
        }
    }
    if let Some(Operand::Hash(_, s)) = ops.iter().find(|o| matches!(o, Operand::Hash(..))) {
        return Err(InsnError::At(Some(*s), "the z80 has no `#` operands".into()));
    }
    let mut forms = Vec::new();
    for o in OPS.iter().filter(|o| o.mnem == mnem) {
        let form = o.ops.iter().map(|s| s.text()).collect::<Vec<_>>().join(", ");
        let form = if form.is_empty() { format!("`{mnem}`") } else { format!("`{mnem} {form}`") };
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
    let span = ops.first().map(Operand::span);
    Err(InsnError::At(span, format!("no form of `{mnem}` takes these operands; its forms: {}", forms.join(", "))))
}

fn at(e: &Expr, m: String) -> InsnError {
    InsnError::At(Some(e.span), m)
}

impl Cpu for Z80Cpu {
    fn name(&self) -> &'static str {
        "z80"
    }
    fn endian(&self) -> Endian {
        Endian::Little
    }
    fn is_register(&self, ident: &str) -> bool {
        register(ident).is_some()
    }
    fn registers(&self) -> Vec<&'static str> {
        REGISTERS.to_vec()
    }
    fn is_mnemonic(&self, word: &str) -> bool {
        OPS.iter().any(|o| o.mnem.eq_ignore_ascii_case(word))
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
        let mut vals = vals.iter().flatten().zip(got);
        let start = out.len();
        let mut code = op.code;
        let mut disp = None;
        let mut tail = Vec::new();
        for &shape in op.ops {
            if matches!(shape, Shape::Reg(_) | Shape::Mem(_)) {
                continue;
            }
            let (e, v) = vals.next().expect("a value per value shape");
            match shape {
                Shape::Reg(_) | Shape::Mem(_) => unreachable!(),
                Shape::Idx(r) => {
                    if !(-128..=127).contains(&v) {
                        return Err(at(
                            e,
                            format!("displacement {v} ({}) of `({r} + d)` is not in -128..127", fmt_hex(v)),
                        ));
                    }
                    disp = Some(v as u8);
                }
                Shape::Imm8 | Shape::Port => {
                    let what = if shape == Shape::Port { "a port number" } else { "a byte operand" };
                    tail.push(fit_byte(v, what).map_err(|m| at(e, m))?);
                }
                Shape::Imm16 | Shape::Abs => {
                    let what = if shape == Shape::Imm16 { "a word operand" } else { "an address" };
                    tail.extend(fit_word(v, what).map_err(|m| at(e, m))?.to_le_bytes());
                }
                Shape::Rel => {
                    let next = env.pc() + op.size() as i64;
                    let Some(d) = v.checked_sub(next) else {
                        return Err(at(e, format!("jump target {v} is out of range")));
                    };
                    if !(-128..=127).contains(&d) {
                        return Err(at(
                            e,
                            format!("jump target out of range: {d} bytes from the next instruction, -128..127"),
                        ));
                    }
                    tail.push(d as u8);
                }
                Shape::Bit => {
                    if !(0..=7).contains(&v) {
                        return Err(at(e, format!("bit number {v} is not in 0..7")));
                    }
                    code += 8 * v as u8;
                }
                Shape::Rst => {
                    if !(0..=0x38).contains(&v) || v % 8 != 0 {
                        return Err(at(e, format!("{v} ({}) is not an `rst` target: 0x00, 0x08 … 0x38", fmt_hex(v))));
                    }
                    code += v as u8;
                }
                Shape::Im => {
                    code = match v {
                        0 => 0x46,
                        1 => 0x56,
                        2 => 0x5E,
                        _ => return Err(at(e, format!("interrupt mode {v} is not 0, 1 or 2"))),
                    };
                }
            }
        }
        match op.prefix {
            0 => {}
            p @ 0x01..=0xFF => out.push(p as u8),
            p => out.extend(p.to_be_bytes()),
        }
        if op.prefix > 0xFF {
            out.push(disp.expect("a DD CB row has a displacement"));
            out.push(code);
        } else {
            out.push(code);
            out.extend(disp);
        }
        out.extend(tail);
        debug_assert_eq!(out.len() - start, op.size() as usize);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(src: &str) -> Vec<u8> {
        crate::tests::bytes(&format!(".cpu z80\n{src}"))
    }

    fn first_error(src: &str) -> String {
        crate::tests::first_error(&format!(".cpu z80\n{src}"))
    }

    /// The opcodes a row covers: a folded bit number or `rst` target gives 8, `im` 3.
    fn codes(o: &Op) -> Vec<u8> {
        match o.ops.iter().find(|s| matches!(s, Shape::Bit | Shape::Rst | Shape::Im)) {
            Some(Shape::Bit | Shape::Rst) => (0..8).map(|k| o.code + 8 * k).collect(),
            Some(_) => vec![0x46, 0x56, 0x5E],
            None => vec![o.code],
        }
    }

    #[test]
    fn the_documented_set_is_complete() {
        let page = |p: u16| {
            let mut v: Vec<u8> = OPS.iter().filter(|o| o.prefix == p).flat_map(codes).collect();
            v.sort_unstable();
            assert!(v.windows(2).all(|w| w[0] != w[1]), "prefix {p:X}: an opcode twice");
            v
        };
        // Every unprefixed opcode but the prefixes; every CB opcode but sll (30..37).
        let all = |skip: &dyn Fn(u8) -> bool| (0..=255u8).filter(|&c| !skip(c)).collect::<Vec<_>>();
        assert_eq!(page(0), all(&|c| matches!(c, 0xCB | 0xDD | 0xED | 0xFD)));
        assert_eq!(page(0xCB), all(&|c| (0x30..=0x37).contains(&c)));
        // Zilog's ED set: 56 opcodes; DD and FD: 39 each, DD CB and FD CB: 7 shifts and 3 × 8 bit opcodes.
        assert_eq!(page(0xED).len(), 56);
        for (x, xcb) in [(0xDD, 0xDDCB), (0xFD, 0xFDCB)] {
            assert_eq!(page(x).len(), 39);
            assert_eq!(page(xcb).len(), 31);
        }
    }

    #[test]
    fn shapes() {
        assert_eq!(
            bytes("nop\nld a, b\nld a, (hl)\nld hl, 0x1234\nld a, (0x1234)\nld (0xC000), hl\nld bc, (0xC002)"),
            vec![0x00, 0x78, 0x7E, 0x21, 0x34, 0x12, 0x3A, 0x34, 0x12, 0x22, 0x00, 0xC0, 0xED, 0x4B, 0x02, 0xC0]
        );
        assert_eq!(
            bytes("in a, (0x40)\nout (c), a\nin b, (c)\nex af, af'\nEX AF, AF'\nex (sp), ix\njp (iy)\njp (hl)"),
            vec![0xDB, 0x40, 0xED, 0x79, 0xED, 0x40, 0x08, 0x08, 0xDD, 0xE3, 0xFD, 0xE9, 0xE9]
        );
        assert_eq!(
            bytes("push af\npop iy\nadd a, 5\nsub 5\ncp (hl)\nadc hl, sp\nld sp, ix\nld i, a\nld a, r"),
            vec![0xF5, 0xFD, 0xE1, 0xC6, 5, 0xD6, 5, 0xBE, 0xED, 0x7A, 0xDD, 0xF9, 0xED, 0x47, 0xED, 0x5F]
        );
        assert_eq!(
            bytes("call nz, 0x1234\nret c\njp m, 0\nrst 0x20\nim 0\nim 1\nim 2"),
            vec![0xC4, 0x34, 0x12, 0xD8, 0xFA, 0, 0, 0xE7, 0xED, 0x46, 0xED, 0x56, 0xED, 0x5E]
        );
        assert_eq!(bytes(".dw 0x1234"), vec![0x34, 0x12]);
    }

    #[test]
    fn index_registers() {
        assert_eq!(
            bytes("DX = 5\nld a, (ix + 0x12)\nld a, (ix)\nld (iy - 128), 0xFF\nld b, (ix + DX - 1)\ninc (iy + 127)"),
            vec![0xDD, 0x7E, 0x12, 0xDD, 0x7E, 0, 0xFD, 0x36, 0x80, 0xFF, 0xDD, 0x46, 4, 0xFD, 0x34, 0x7F]
        );
        assert_eq!(
            bytes("bit 7, (iy + 5)\nset 0, (ix - 1)\nrlc (ix + 2)\nsrl (iy)"),
            vec![0xFD, 0xCB, 5, 0x7E, 0xDD, 0xCB, 0xFF, 0xC6, 0xDD, 0xCB, 2, 0x06, 0xFD, 0xCB, 0, 0x3E]
        );
        assert_eq!(first_error("ld a, (ix + 128)"), "displacement 128 (0x80) of `(ix + d)` is not in -128..127");
        assert_eq!(first_error("ld a, (iy - 129)"), "displacement -129 (-0x81) of `(iy + d)` is not in -128..127");
    }

    #[test]
    fn bits_are_folded() {
        assert_eq!(
            bytes("bit 0, a\nbit 7, (hl)\nres 3, b\nset 5, l"),
            vec![0xCB, 0x47, 0xCB, 0x7E, 0xCB, 0x98, 0xCB, 0xED]
        );
        assert_eq!(first_error("bit 8, a"), "bit number 8 is not in 0..7");
        assert_eq!(first_error("rst 0x21"), "33 (0x21) is not an `rst` target: 0x00, 0x08 … 0x38");
        assert_eq!(first_error("im 3"), "interrupt mode 3 is not 0, 1 or 2");
    }

    #[test]
    fn relative_jumps() {
        // d counts from the next instruction.
        assert_eq!(
            bytes(".org 0x100\nLOOP: jr LOOP\njr nz, LOOP + 2 + 127\ndjnz $ - 126\njr c, $ + 2"),
            vec![0x18, 0xFE, 0x20, 0x7D, 0x10, 0x80, 0x38, 0x00]
        );
        assert_eq!(
            first_error("jr $ + 2 + 128"),
            "jump target out of range: 128 bytes from the next instruction, -128..127"
        );
        assert_eq!(
            first_error("jr $ + 2 - 129"),
            "jump target out of range: -129 bytes from the next instruction, -128..127"
        );
    }

    #[test]
    fn errors() {
        assert_eq!(first_error("frob"), "unknown instruction `frob` for cpu z80");
        assert_eq!(first_error("ld a, 256").split(" (").next(), Some("256"));
        assert_eq!(
            first_error("ex hl, de"),
            "no form of `ex` takes these operands; its forms: `ex af, af'`, `ex (sp), hl`, `ex de, hl`, `ex (sp), ix`, \
             `ex (sp), iy`"
        );
        assert_eq!(first_error("X = 1\nhl: ret"), "`hl` is a register of cpu z80; it cannot be a symbol");
    }
}
