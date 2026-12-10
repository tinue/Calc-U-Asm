//! Z80 (the PC-1600's main CPU). The table is `tables/z80.toml`, the documented set of Zilog's manual and the
//! undocumented rows; this file matches operand shapes to its rows and adds what a table cannot say:
//!
//! - `.cpu z80` assembles the documented rows and refuses an undocumented one by name; `.cpu z80u` assembles both;
//! - `(ix + d)` / `(iy + d)`: the displacement byte, −128..127, goes after the opcode, or before it in the DD CB /
//!   FD CB rows (`DD CB d op`). `(ix)` is `(ix + 0)` where the instruction has no `(ix)` form of its own (`jp`);
//! - a relative jump counts from the next instruction, −128..127;
//! - `bit`/`res`/`set`'s bit number and `rst`'s target are folded into the opcode, `im`'s mode picks it.
//!
//! Shapes: a register or condition name (`c` is both), memory or a port at a register `(hl)`, `(c)`, memory at
//! an index register plus a displacement, a port number `(n)`, memory at an address `(nn)`, and a plain value.
//! The prefixes CB, DD, ED and FD are only bytes of a row.

use std::borrow::Cow;

use super::{Cpu, Endian, Env, InsnError, byte, eval_all, find_name, fmt_hex, no_form, sorted, word};
use crate::disasm::{Flow, Insn, Need, Op as DOp, byte_at, take};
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
    /// The number 0, nothing encoded (`out (c), 0`).
    Zero,
}

impl Shape {
    fn size(self) -> u32 {
        match self {
            Shape::Reg(_) | Shape::Mem(_) | Shape::Bit | Shape::Rst | Shape::Im | Shape::Zero => 0,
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
            Shape::Zero => "0".into(),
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
    /// Undocumented: only `.cpu z80u` assembles it.
    pub undoc: bool,
}

/// A duplicate opcode: the CPU runs `prefix code` exactly as the row's `of_prefix of_code` (same operand bytes).
/// Nothing assembles to it; the decoder writes it as `.db`.
#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))] // `prefix` and `code` serve the table tests; the decoder indexes by them
pub(crate) struct Dup {
    pub prefix: u16,
    pub code: u8,
    pub of_prefix: u16,
    pub of_code: u8,
}

impl Op {
    fn prefix_len(&self) -> u32 {
        match self.prefix {
            0 => 0,
            0x01..=0xFF => 1,
            _ => 2,
        }
    }

    pub(crate) fn size(&self) -> u32 {
        self.prefix_len() + 1 + self.ops.iter().map(|s| s.size()).sum::<u32>()
    }
}

mod table {
    use super::{Dup, Op, Shape};
    include!(concat!(env!("OUT_DIR"), "/z80_table.rs"));
}
use table::DECODE;
pub(crate) use table::DUPS;
/// `REGISTERS`: register and condition names, the operand words that are not symbols (from build.rs).
pub(crate) use table::{OPS, REGISTERS};

/// The prefix pages of [`DECODE`], in its order.
const PAGES: [u16; 7] = [0, 0xCB, 0xDD, 0xED, 0xFD, 0xDDCB, 0xFDCB];

/// The row a decode index entry names, and whether it is a duplicate (then with the opcode it runs as).
fn slot_row(page: usize, code: u8) -> Option<(&'static Op, u8, bool)> {
    match DECODE[page][code as usize] {
        0 => None,
        s if s & 0x8000 != 0 => {
            let d = &DUPS[(s & 0x7FFF) as usize];
            let of_page = PAGES.iter().position(|&p| p == d.of_prefix).expect("a duplicate's page");
            let (row, _, _) = slot_row(of_page, d.of_code).expect("a duplicate stands for a row");
            Some((row, d.of_code, true))
        }
        s => Some((&OPS[s as usize - 1], code, false)),
    }
}

/// What a row does to the program counter.
fn flow(o: &Op) -> Flow {
    let n = o.ops.len();
    match o.mnem {
        "jp" if matches!(o.ops[0], Shape::Mem(_)) => Flow::Indirect,
        "jp" | "jr" if n == 2 => Flow::CondJump,
        "jp" | "jr" => Flow::Jump,
        "djnz" => Flow::CondJump,
        "call" if n == 2 => Flow::CondCall,
        "call" | "rst" => Flow::Call,
        "ret" if n == 1 => Flow::CondReturn,
        "ret" | "reti" | "retn" => Flow::Return,
        "halt" => Flow::Halt,
        _ => Flow::None,
    }
}

/// `z80` (the documented set) or `z80u` (with the undocumented rows).
pub struct Z80Cpu {
    name: &'static str,
    undoc: bool,
}
pub static Z80: Z80Cpu = Z80Cpu { name: "z80", undoc: false };
pub static Z80U: Z80Cpu = Z80Cpu { name: "z80u", undoc: true };

/// The register `name` (any case) is, in lower case.
pub(crate) fn register(name: &str) -> Option<&'static str> {
    find_name(&REGISTERS, name)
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
        (
            Shape::Imm8 | Shape::Imm16 | Shape::Rel | Shape::Bit | Shape::Rst | Shape::Im | Shape::Zero,
            Operand::Expr(e),
        ) => reg(e).is_none().then_some(Some(Cow::Borrowed(e))),
        (Shape::Abs | Shape::Port, Operand::Indirect(e, _)) => {
            (reg(e).is_none() && index(e).is_none()).then_some(Some(Cow::Borrowed(e)))
        }
        _ => None,
    }
}

type Vals<'a> = Vec<Option<Cow<'a, Expr>>>;

/// A row's operands as written in a message: `(ix + D), b`.
fn form(o: &Op) -> String {
    o.ops.iter().map(|s| s.text()).collect::<Vec<_>>().join(", ")
}

/// Whether row `o` takes the first of `ops` as written (for [`no_form`]).
fn takes_first(o: &Op, ops: &[Operand]) -> bool {
    matches!((o.ops.first(), ops.first()), (Some(&s), Some(op)) if fits(s, op).is_some())
}

/// `.cpu z80`'s refusal of an undocumented row.
fn undocumented(o: &Op) -> InsnError {
    let text = format!("{} {}", o.mnem, form(o));
    InsnError::At(None, format!("`{}` is undocumented; `.cpu z80u` assembles it", text.trim_end()))
}

/// The row of `mnem` whose shapes the operands have, with the operands' values; undocumented rows only when
/// `undoc` (else refused by name).
fn row<'a>(mnem: &str, ops: &'a [Operand], undoc: bool) -> Result<(&'static Op, Vals<'a>), InsnError> {
    let mut rows = OPS.iter().filter(|o| o.mnem == mnem).peekable();
    if rows.peek().is_none() {
        return Err(InsnError::Unknown);
    }
    for o in rows {
        if o.ops.len() == ops.len() {
            let vals: Option<Vals<'a>> = o.ops.iter().zip(ops).map(|(&s, op)| fits(s, op)).collect();
            if let Some(vals) = vals {
                return if o.undoc && !undoc { Err(undocumented(o)) } else { Ok((o, vals)) };
            }
        }
    }
    if let Some(Operand::Hash(_, s)) = ops.iter().find(|o| matches!(o, Operand::Hash(..))) {
        return Err(InsnError::At(Some(*s), "the z80 has no `#` operands".into()));
    }
    let mut forms = OPS.iter().filter(|o| o.mnem == mnem && (undoc || !o.undoc)).peekable();
    match forms.peek() {
        Some(_) => Err(no_form(mnem, ops, forms.map(|o| (form(o), takes_first(o, ops))))),
        // `sll` under `.cpu z80`.
        None => Err(InsnError::At(None, format!("`{mnem}` is undocumented; `.cpu z80u` assembles it"))),
    }
}

fn at(e: &Expr, m: String) -> InsnError {
    InsnError::At(Some(e.span), m)
}

impl Cpu for Z80Cpu {
    fn name(&self) -> &'static str {
        self.name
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
    /// Under `.cpu z80` too an undocumented mnemonic (`sll`) is one, so that no macro takes its name.
    fn is_mnemonic(&self, word: &str) -> bool {
        OPS.iter().any(|o| o.mnem.eq_ignore_ascii_case(word))
    }
    fn mnemonics(&self) -> Vec<&'static str> {
        sorted(OPS.iter().filter(|o| self.undoc || !o.undoc).map(|o| o.mnem))
    }
    fn size(&self, mnem: &str, ops: &[Operand]) -> Result<u32, InsnError> {
        row(mnem, ops, self.undoc).map(|(o, _)| o.size())
    }
    /// `.db` (flagged undocumented) for a duplicate, for an undocumented row under `.cpu z80`, for DD/FD before an
    /// opcode without an index form (one byte: the CPU drops the prefix and runs the next byte as an opcode of
    /// its own) and for ED outside the set (two bytes, a no-op). The last two read `nop` in the comment.
    fn decode(&self, addr: u16, bytes: &[u8]) -> Result<Insn, Need> {
        let &b0 = bytes.first().ok_or(Need(1))?;
        // The page, the prefix length, the opcode, and whether the displacement comes before it (DD CB d op).
        let (page, plen, code, disp_first) = match b0 {
            0xCB => (1, 1, byte_at(bytes, 1)?, false),
            0xED => (3, 1, byte_at(bytes, 1)?, false),
            0xDD | 0xFD => {
                let x = if b0 == 0xDD { 0 } else { 1 };
                match byte_at(bytes, 1)? {
                    0xCB => (5 + x, 2, byte_at(bytes, 3)?, true),
                    c => (2 + 2 * x, 1, c, false),
                }
            }
            c => (0, 0, c, false),
        };
        let Some((op, folded, dup)) = slot_row(page, code) else {
            // No row: page DD/FD (the prefix alone) or ED (a two-byte no-op); every other page is full.
            let n = if page == 3 { 2 } else { 1 };
            let mut insn = Insn::new(addr, take(bytes, n)?, "nop", Vec::new(), Flow::None);
            (insn.undoc, insn.data) = (true, true);
            return Ok(insn);
        };
        let len = plen + 1 + op.ops.iter().map(|s| s.size() as usize).sum::<usize>();
        let b = take(bytes, len)?;
        let next = i32::from(addr) + len as i32;
        let mut pos = plen + 1;
        let disp = if !op.ops.iter().any(|s| matches!(s, Shape::Idx(_))) {
            0
        } else if disp_first {
            b[2] as i8
        } else {
            pos += 1;
            b[pos - 1] as i8
        };
        let mut ops = Vec::with_capacity(op.ops.len());
        for &shape in op.ops {
            ops.push(match shape {
                Shape::Reg(r) => DOp::Reg(r),
                Shape::Mem(r) => DOp::Mem(r),
                Shape::Idx(r) => DOp::Idx(r, disp),
                Shape::Imm8 => DOp::Imm8(b[pos]),
                Shape::Port => DOp::Port(b[pos]),
                Shape::Imm16 => DOp::Imm16(u16::from_le_bytes([b[pos], b[pos + 1]])),
                Shape::Abs => DOp::Abs(u16::from_le_bytes([b[pos], b[pos + 1]])),
                Shape::Rel => DOp::Target(next + i32::from(b[pos] as i8)),
                Shape::Bit => DOp::Num((folded - op.code) / 8),
                Shape::Rst => DOp::Imm8(folded - op.code),
                Shape::Im => DOp::Num(match folded {
                    0x46 => 0,
                    0x56 => 1,
                    _ => 2,
                }),
                Shape::Zero => DOp::Num(0),
            });
            if !matches!(shape, Shape::Idx(_)) {
                pos += shape.size() as usize;
            }
        }
        let mut insn = Insn::new(addr, b, op.mnem, ops, flow(op));
        if let ("rst", &[DOp::Imm8(t)]) = (op.mnem, insn.ops.as_slice()) {
            insn.target = Some(u16::from(t));
        }
        insn.undoc = op.undoc || dup;
        insn.data = dup || op.undoc && !self.undoc;
        Ok(insn)
    }
    fn encode(&self, mnem: &str, ops: &[Operand], env: &mut dyn Env, out: &mut Vec<u8>) -> Result<(), InsnError> {
        let (op, vals) = row(mnem, ops, self.undoc)?;
        // Every value first, so that each bad operand is reported.
        let mut got = eval_all(env, vals.iter().flatten().map(|e| &**e))?.into_iter();
        let start = out.len();
        let mut code = op.code;
        let mut disp = None;
        let mut tail = Vec::new();
        // `vals` holds a value for each value shape of the row, None for a register.
        for (&shape, e) in op.ops.iter().zip(&vals) {
            let Some(e) = e else { continue };
            let v = got.next().expect("a value per value shape");
            match shape {
                Shape::Reg(_) | Shape::Mem(_) => {}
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
                    tail.push(byte(v, e, what)?);
                }
                Shape::Imm16 | Shape::Abs => {
                    let what = if shape == Shape::Imm16 { "a word operand" } else { "an address" };
                    tail.extend(word(v, e, what, Endian::Little)?);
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
                Shape::Zero => {
                    if v != 0 {
                        return Err(at(e, format!("`out (c), 0` writes 0 only, not {v}")));
                    }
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
            0 => out.push(code),
            p @ 0x01..=0xFF => out.extend([p as u8, code]),
            // DD CB d op: the displacement before the opcode.
            p => {
                out.extend(p.to_be_bytes());
                out.push(disp.take().expect("a DD CB row has a displacement"));
                out.push(code);
            }
        }
        out.extend(disp);
        out.extend(tail);
        debug_assert_eq!(out.len() - start, op.size() as usize);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::table::DUPS;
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
            let mut v: Vec<u8> = OPS.iter().filter(|o| o.prefix == p && !o.undoc).flat_map(codes).collect();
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

    /// Every opcode of every page is a row or a duplicate under `.cpu z80u`, except what the CPU does not decode as
    /// an instruction: DD/FD before an opcode without h, l, hl or (hl) (the CPU runs the opcode alone), ED outside
    /// 40..7F and the block instructions, ED 77 and 7F (no-ops).
    #[test]
    fn the_undocumented_set_is_complete() {
        let page = |p: u16| {
            let rows = OPS.iter().filter(|o| o.prefix == p).flat_map(codes);
            let mut v: Vec<u8> = rows.chain(DUPS.iter().filter(|d| d.prefix == p).map(|d| d.code)).collect();
            v.sort_unstable();
            assert!(v.windows(2).all(|w| w[0] != w[1]), "prefix {p:X}: an opcode twice");
            v
        };
        let all = |keep: &dyn Fn(u8) -> bool| (0..=255u8).filter(|&c| keep(c)).collect::<Vec<_>>();
        assert_eq!(page(0xCB), all(&|_| true));
        assert_eq!(page(0xDDCB), all(&|_| true));
        assert_eq!(page(0xFDCB), all(&|_| true));
        let block = |c: u8| c & 0xE4 == 0xA0;
        assert_eq!(page(0xED), all(&|c| (0x40..0x80).contains(&c) && c != 0x77 && c != 0x7F || block(c)));
        // DD / FD: the unprefixed opcodes with h, l, hl or (hl), but `ex de, hl`.
        let hl = |s: &Shape| matches!(s, Shape::Reg("h" | "l" | "hl") | Shape::Mem("hl"));
        let mut with_hl: Vec<u8> =
            OPS.iter().filter(|o| o.prefix == 0 && o.code != 0xEB && o.ops.iter().any(hl)).map(|o| o.code).collect();
        with_hl.sort_unstable();
        assert_eq!(page(0xDD), with_hl);
        assert_eq!(page(0xFD), with_hl);
        // A duplicate stands for a row's opcode.
        for d in DUPS {
            assert!(OPS.iter().any(|o| o.prefix == d.of_prefix && codes(o).contains(&d.of_code)), "{d:?}");
        }
        assert_eq!((OPS.iter().filter(|o| o.undoc).count(), DUPS.len()), (244, 132));
    }

    #[test]
    fn undocumented() {
        let u = |src: &str| crate::tests::bytes(&format!(".cpu z80u\n{src}"));
        assert_eq!(
            u("ld ixh, 5\nld a, iyl\nadd a, ixl\nsub iyh\nld ixl, ixh\ninc iyl\nld IXH, b"),
            vec![0xDD, 0x26, 5, 0xFD, 0x7D, 0xDD, 0x85, 0xFD, 0x94, 0xDD, 0x6C, 0xFD, 0x2C, 0xDD, 0x60]
        );
        assert_eq!(
            u("sll b\nsll (hl)\nsll (ix + 3)\nin (c)\nout (c), 0"),
            vec![0xCB, 0x30, 0xCB, 0x36, 0xDD, 0xCB, 3, 0x36, 0xED, 0x70, 0xED, 0x71]
        );
        assert_eq!(
            u("rlc (ix + 2), b\nsrl (iy - 1), a\nres 3, (ix), c\nset 7, (iy + 5), l"),
            vec![0xDD, 0xCB, 2, 0x00, 0xFD, 0xCB, 0xFF, 0x3F, 0xDD, 0xCB, 0, 0x99, 0xFD, 0xCB, 5, 0xFD]
        );
        // The documented set as under `.cpu z80`.
        assert_eq!(u("ld a, (ix + 0x12)\nneg\nim 2"), bytes("ld a, (ix + 0x12)\nneg\nim 2"));
        assert_eq!(crate::tests::first_error(".cpu z80u\nout (c), 1"), "`out (c), 0` writes 0 only, not 1");
        // `.cpu z80` names what it refuses.
        assert_eq!(first_error("ld a, ixh"), "`ld a, ixh` is undocumented; `.cpu z80u` assembles it");
        assert_eq!(first_error("sll b"), "`sll b` is undocumented; `.cpu z80u` assembles it");
        assert_eq!(first_error("sll 5"), "`sll` is undocumented; `.cpu z80u` assembles it");
        assert_eq!(first_error("in (c)"), "`in (c)` is undocumented; `.cpu z80u` assembles it");
        assert_eq!(first_error("out (c), 0"), "`out (c), 0` is undocumented; `.cpu z80u` assembles it");
        assert_eq!(first_error("rlc (ix + 2), b"), "`rlc (ix + D), b` is undocumented; `.cpu z80u` assembles it");
        assert_eq!(first_error("X = 1\nixh: ret"), "`ixh` is a register of cpu z80; it cannot be a symbol");
        assert!(!Z80.mnemonics().contains(&"sll") && Z80U.mnemonics().contains(&"sll"));
        assert_eq!(crate::machine::check("pc1600", Some("z80u")), None);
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
        // Only the rows that take the first operand as written; at most 12 forms, then a count.
        assert_eq!(
            first_error("ld (hl), (hl)"),
            "no form of `ld` takes these operands; the forms with this first operand: `ld (hl), BYTE`, `ld (hl), b`, \
             `ld (hl), c`, `ld (hl), d`, `ld (hl), e`, `ld (hl), h`, `ld (hl), l`, `ld (hl), a`"
        );
        let all = first_error("ld 1, 2");
        assert!(all.starts_with("no form of `ld` takes these operands; its forms: `ld bc, WORD`, "), "{all}");
        assert!(all.ends_with("`ld a, (ADDR)` and 120 more"), "{all}");
        assert_eq!(first_error("X = 1\nhl: ret"), "`hl` is a register of cpu z80; it cannot be a symbol");
    }
}
