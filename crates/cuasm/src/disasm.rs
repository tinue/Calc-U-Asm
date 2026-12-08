//! The decoder (PLAN §11, M4): bytes → [`Insn`] → cuasm text.
//!
//! [`decode`] reads one instruction from the CPU's tables (the rows the assembler encodes with, through a decode
//! index per prefix page that build.rs makes); [`render`] writes it in the syntax of `docs/syntax.md`. The
//! invariant: under the same `.cpu`, assembling the rendered text gives back the decoded bytes. What cannot be
//! written so is an `.db` of its bytes with the instruction in a comment, and [`Insn::data`] set:
//!
//! - sc61860: an unknown opcode, an alternative opcode of a mnemonic (`nopw` CD, `liih` 73 …);
//! - lh5801/lh5803: an unknown opcode, a backward branch over 0 bytes (`bch` assembles that as forward);
//! - z80: a duplicate opcode (ED 4C = `neg` …), an undocumented row under `.cpu z80`, DD/FD before an opcode
//!   without an index form (the CPU drops the prefix: `.db 0xDD`, then the opcode decodes alone), an ED opcode
//!   outside the set (a two-byte no-op);
//! - no cpu: every byte.

use std::collections::{BTreeMap, HashMap};

use crate::cpu::Cpu;

/// What an instruction does to the program counter (as Calc-U's `disasm::Flow`, for step over / out).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// Falls through to the next instruction.
    None,
    /// Unconditional transfer to [`Insn::target`].
    Jump,
    /// Conditional transfer (branch, loop) or fall through.
    CondJump,
    /// Pushes a return address, then transfers (`sjp`, `call`, `cal`, `rst`).
    Call,
    /// A conditional call (`call nz, …`; the LH5801's `vcr` … `vvs`, whose `target` is the vector's address).
    CondCall,
    /// LH5801 `vej`/`vmj`: a call through the vector at [`Insn::target`] (FFxx); the caller reads the handler.
    Vector,
    /// Pops the return address.
    Return,
    /// `ret cc`.
    CondReturn,
    /// Stops until an interrupt (`halt`, `hlt`, `off`).
    Halt,
    /// A transfer with no static target: `jp (hl)`, LH5801 `stx p`, SC61860 `dtc`.
    Indirect,
}

/// One operand of a decoded instruction; each kind has its printer in [`render`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// A register or condition: `a`, `hl`, `af'`, `nz`, `xl`.
    Reg(&'static str),
    /// Memory (or a port) at a register: `(hl)`, `(x)`, `(c)`.
    Mem(&'static str),
    /// LH5801 memory at a register in ME1: `#(x)`.
    Me1(&'static str),
    /// Z80 `(ix + d)`: the index register and the displacement.
    Idx(&'static str, i8),
    /// A byte: `0x41`.
    Imm8(u8),
    /// A word, printed by name when the names know it: `0x1234`, `SYSFLG`.
    Imm16(u16),
    /// A Z80 port number: `(0x40)`, by name when the names know it ([`Names::port`]).
    Port(u8),
    /// Memory at an address, printed by name when known: `(0x7A07)`.
    Abs(u16),
    /// LH5801 memory at an address in ME1: `#(0xF00A)` (never by name: ME1 is another address space).
    Me1Abs(u16),
    /// A relative jump's target. It may lie outside 0..0xFFFF when the jump wraps around: it is printed so
    /// (`-0x7E`), which assembles to the same bytes; [`Insn::target`] holds it wrapped.
    Target(i32),
    /// An LH5801 vector byte (`vej`, `vmj`, `vcr` …): `0xC0`.
    Vector(u8),
    /// A small number printed in decimal: a bit number, `im`'s mode, `ptc`'s entry count, the 0 of `out (c), 0`.
    Num(u8),
    /// An SC61860 `.case` jump-table entry: the key byte and the address (by name when known).
    Case(u8, u16),
}

/// One decoded instruction, or the bytes written as `.db` ([`Insn::data`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insn {
    /// The address of its first byte.
    pub addr: u16,
    /// Its length in bytes, at least 1.
    pub len: usize,
    /// Its bytes (`len` of them).
    pub bytes: Vec<u8>,
    /// The mnemonic, lower case; `.case` for a jump-table entry; empty for an unknown opcode.
    pub mnem: &'static str,
    pub ops: Vec<Op>,
    pub flow: Flow,
    /// The static target of a jump or call (wrapped to 16 bits), or the vector's address (FFxx) for LH5801 vector
    /// calls. None for indirect transfers and everything else.
    pub target: Option<u16>,
    /// An undocumented opcode (it runs, but no manual lists it).
    pub undoc: bool,
    /// Written as `.db` with the instruction in a comment: the text would not assemble to these bytes under the
    /// same `.cpu` (see the module's list).
    pub data: bool,
}

/// `bytes` ends before the instruction does: it needs this many bytes from its address (more than given).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need(pub usize);

/// Names for addresses, used where [`render`] prints a word: targets, `Imm16`, `Abs`, `.case` addresses; and, if
/// the implementation gives them ([`Names::port`]), for Z80 port numbers. A closure `Fn(u16) -> Option<String>`, a
/// map, or [`NoNames`] (none of them names a port). The name must be a symbol the assembling source defines.
pub trait Names {
    fn name(&self, addr: u16) -> Option<String>;

    /// The name of a Z80 port (`out (P_CGC), a`). None by default: ports are printed as numbers.
    fn port(&self, _port: u8) -> Option<String> {
        None
    }
}

impl<F: Fn(u16) -> Option<String>> Names for F {
    fn name(&self, addr: u16) -> Option<String> {
        self(addr)
    }
}

impl Names for HashMap<u16, String> {
    fn name(&self, addr: u16) -> Option<String> {
        self.get(&addr).cloned()
    }
}

impl Names for BTreeMap<u16, String> {
    fn name(&self, addr: u16) -> Option<String> {
        self.get(&addr).cloned()
    }
}

/// No names: every address is printed as a number.
pub struct NoNames;

impl Names for NoNames {
    fn name(&self, _: u16) -> Option<String> {
        None
    }
}

/// Decodes the instruction at `addr` from `bytes` (which start at `addr`) under `cpu`.
pub fn decode(cpu: &dyn Cpu, addr: u16, bytes: &[u8]) -> Result<Insn, Need> {
    cpu.decode(addr, bytes)
}

/// Decodes an SC61860 `.case` entry (the key byte and a big-endian address) at `addr`: the 3-byte entries after
/// `dtc`, as many as the `ptc` before it counts. A linear decode cannot tell a table from code; the caller that
/// knows (a tracer, a `ptc` it has seen) asks for the entries.
pub fn decode_case(addr: u16, bytes: &[u8]) -> Result<Insn, Need> {
    let b = take(bytes, 3)?;
    let to = u16::from_be_bytes([b[1], b[2]]);
    Ok(Insn::new(addr, b, ".case", vec![Op::Case(b[0], to)], Flow::None))
}

/// The instruction as cuasm text: `ld a, (ix + 0x12)`, or `.db 0xED, 0x4C ; neg` for [`Insn::data`].
/// `cpu` is the CPU it was decoded for (every CPU prints the same operand kinds alike today).
pub fn render(cpu: &dyn Cpu, insn: &Insn, names: &dyn Names) -> String {
    match render_parts(cpu, insn, names) {
        (text, Some(comment)) => format!("{text} ; {comment}"),
        (text, None) => text,
    }
}

/// [`render`] in two parts: the text that assembles, and the comment of a `.db` (the instruction it stands for, or
/// `unknown opcode`), for a caller that writes its own comment column.
pub fn render_parts(_cpu: &dyn Cpu, insn: &Insn, names: &dyn Names) -> (String, Option<String>) {
    let text = instruction_text(insn, names);
    if insn.data {
        let db: Vec<String> = insn.bytes.iter().map(|&b| hex8(b)).collect();
        let comment = if insn.mnem.is_empty() { "unknown opcode".to_string() } else { text };
        (format!(".db {}", db.join(", ")), Some(comment))
    } else {
        (text, None)
    }
}

fn instruction_text(insn: &Insn, names: &dyn Names) -> String {
    let ops: Vec<String> = insn.ops.iter().map(|o| render_operand(*o, names)).collect();
    if ops.is_empty() { insn.mnem.to_string() } else { format!("{} {}", insn.mnem, ops.join(", ")) }
}

fn hex8(v: u8) -> String {
    format!("0x{v:02X}")
}

fn word(v: u16, names: &dyn Names) -> String {
    names.name(v).unwrap_or_else(|| format!("0x{v:04X}"))
}

/// One operand as [`render`] writes it (one printer per operand kind): `(ix + 0x12)`, `SYSFLG`.
pub fn render_operand(op: Op, names: &dyn Names) -> String {
    match op {
        Op::Reg(r) => r.to_string(),
        Op::Mem(r) => format!("({r})"),
        Op::Me1(r) => format!("#({r})"),
        Op::Idx(r, d) => {
            let sign = if d < 0 { '-' } else { '+' };
            format!("({r} {sign} {})", hex8(d.unsigned_abs()))
        }
        Op::Imm8(v) | Op::Vector(v) => hex8(v),
        Op::Imm16(v) => word(v, names),
        Op::Port(v) => format!("({})", names.port(v).unwrap_or_else(|| hex8(v))),
        Op::Abs(v) => format!("({})", word(v, names)),
        Op::Me1Abs(v) => format!("#(0x{v:04X})"),
        Op::Target(t) => match u16::try_from(t) {
            Ok(a) => word(a, names),
            Err(_) => crate::cpu::fmt_hex(t.into()),
        },
        Op::Num(n) => n.to_string(),
        Op::Case(k, a) => format!("{}, {}", hex8(k), word(a, names)),
    }
}

// ---------------------------------------------------------------- helpers for the CPUs' decoders

impl Insn {
    /// An instruction of `bytes` (its whole length); its target is the relative target or word operand of a
    /// transfer.
    pub(crate) fn new(addr: u16, bytes: &[u8], mnem: &'static str, ops: Vec<Op>, flow: Flow) -> Insn {
        let target = transfer_target(flow, &ops);
        Insn { addr, len: bytes.len(), bytes: bytes.to_vec(), mnem, ops, flow, target, undoc: false, data: false }
    }
}

/// The first `n` bytes, or how many are needed.
pub(crate) fn take(bytes: &[u8], n: usize) -> Result<&[u8], Need> {
    bytes.get(..n).ok_or(Need(n))
}

/// The byte at `i`, or how many are needed.
pub(crate) fn byte_at(bytes: &[u8], i: usize) -> Result<u8, Need> {
    bytes.get(i).copied().ok_or(Need(i + 1))
}

/// `n` bytes the CPU does not know as an instruction: `.db`, no mnemonic.
pub(crate) fn unknown(addr: u16, bytes: &[u8], n: usize) -> Result<Insn, Need> {
    let mut i = Insn::new(addr, take(bytes, n)?, "", Vec::new(), Flow::None);
    i.data = true;
    Ok(i)
}

/// The static target of a transfer: its relative target or its word operand.
fn transfer_target(flow: Flow, ops: &[Op]) -> Option<u16> {
    if !matches!(flow, Flow::Jump | Flow::CondJump | Flow::Call | Flow::CondCall) {
        return None;
    }
    ops.iter().find_map(|o| match *o {
        Op::Target(t) => Some(t as u16),
        Op::Imm16(v) => Some(v),
        _ => None,
    })
}

#[cfg(test)]
mod tests;
