//! SC61860 (PC-1245 … PC-1475, PC-1403). The table is `tables/sc61860.toml`, made from PC-1403-Ref's
//! `CPU/data/sc61860-opcodes.csv`; this file adds the hooks a table cannot express (PLAN §1):
//!
//! - direction-free relative jumps `jr`, `jrnz`, `jrnc`, `jrz`, `jrc` pick the `p` (forward) or `m` (backward)
//!   opcode from the target; both are two bytes, so the size never depends on it;
//! - `lp n` folds n (0..63) into the opcode 80+n;
//! - `cal addr` folds the top five address bits into E0+hi5, for a target in 0000..1FFF;
//! - `ptc k, addr` (CASE1) is the opcode, the byte k and the big-endian word addr.
//!
//! The CPU has no register operands, so no name is reserved. A whole operand in parentheses is a value:
//! there is no memory operand to tell it from.

use super::{Cpu, Endian, Env, InsnError, byte, fmt_hex, sorted, word};
use crate::disasm::{Flow, Insn, Need, Op as DOp, take, transfer_target, unknown};
use crate::expr::{Expr, Operand};

/// How the bytes after the opcode are made (see the header of `tables/sc61860.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    None,
    Imm8,
    Imm16,
    RelFwd,
    RelBack,
    Lp,
    Cal,
    Ptc,
}

impl Kind {
    pub(crate) fn size(self) -> u32 {
        match self {
            Kind::None | Kind::Lp => 1,
            Kind::Imm8 | Kind::RelFwd | Kind::RelBack | Kind::Cal => 2,
            Kind::Imm16 => 3,
            Kind::Ptc => 4,
        }
    }

    fn operands(self) -> usize {
        match self {
            Kind::None => 0,
            Kind::Ptc => 2,
            _ => 1,
        }
    }
}

/// One table row: the opcodes `code..=last` (a range only for `lp` and `cal`). `last` and [`UNKNOWN`] serve the
/// table tests and the sweeps.
#[derive(Debug)]
#[allow(dead_code)]
pub(crate) struct Op {
    pub code: u8,
    pub last: u8,
    pub mnem: &'static str,
    pub operand: Kind,
    pub undoc: bool,
    pub alt: bool,
}

#[allow(dead_code)]
mod table {
    use super::{Kind, Op};
    include!(concat!(env!("OUT_DIR"), "/sc61860_table.rs"));
}
use table::DECODE;
pub(crate) use table::OPS;
#[cfg(test)]
use table::UNKNOWN;

/// The direction-free jumps and the stem of their `p`/`m` rows.
const DIRECTION_FREE: [&str; 5] = ["jr", "jrnz", "jrnc", "jrz", "jrc"];

/// The row a mnemonic assembles to (never an `alt` row).
fn lookup(mnem: &str) -> Option<&'static Op> {
    OPS.iter().find(|o| !o.alt && o.mnem == mnem)
}

/// The forward and backward rows of a direction-free jump.
fn pair(mnem: &str) -> Option<(&'static Op, &'static Op)> {
    if !DIRECTION_FREE.contains(&mnem) {
        return None;
    }
    let with = |suffix| OPS.iter().find(|o| !o.alt && o.mnem.strip_prefix(mnem) == Some(suffix));
    Some((with("p").expect("table has every forward jump"), with("m").expect("table has every backward jump")))
}

pub struct Sc61860;
pub static SC61860: Sc61860 = Sc61860;

fn value(op: &Operand) -> Result<&Expr, InsnError> {
    match op {
        Operand::Expr(e) | Operand::Indirect(e, _) => Ok(e),
        Operand::Hash(_, s) => Err(InsnError::At(Some(*s), "sc61860 has no `#` operands".into())),
    }
}

/// Checks the operand count and shape; the row the mnemonic stands for (the forward one of a pair).
fn row(mnem: &str, ops: &[Operand]) -> Result<&'static Op, InsnError> {
    let op = match pair(mnem) {
        Some((p, _)) => p,
        None => lookup(mnem).ok_or(InsnError::Unknown)?,
    };
    let want = op.operand.operands();
    if ops.len() != want {
        let what = match want {
            0 => "no operand".to_string(),
            1 => "one operand".to_string(),
            n => format!("{n} operands"),
        };
        let span = ops.get(want).or(ops.first()).map(Operand::span);
        return Err(InsnError::At(span, format!("`{mnem}` takes {what}")));
    }
    for o in ops {
        value(o)?;
    }
    Ok(op)
}

/// What a mnemonic does to the program counter.
fn flow(mnem: &str) -> Flow {
    match mnem {
        "jp" | "jrp" | "jrm" => Flow::Jump,
        "jpnz" | "jpnc" | "jpz" | "jpc" | "loop" => Flow::CondJump,
        m if m.starts_with("jr") => Flow::CondJump,
        "call" | "cal" => Flow::Call,
        "rtn" => Flow::Return,
        "halt" => Flow::Halt,
        "dtc" => Flow::Indirect,
        _ => Flow::None,
    }
}

impl Cpu for Sc61860 {
    fn name(&self) -> &'static str {
        "sc61860"
    }
    fn endian(&self) -> Endian {
        Endian::Big
    }
    fn is_register(&self, _: &str) -> bool {
        false
    }
    fn registers(&self) -> Vec<&'static str> {
        Vec::new()
    }
    fn has_case_tables(&self) -> bool {
        true
    }
    fn mnemonics(&self) -> Vec<&'static str> {
        sorted(OPS.iter().map(|o| o.mnem).chain(DIRECTION_FREE))
    }
    fn size(&self, mnem: &str, ops: &[Operand]) -> Result<u32, InsnError> {
        row(mnem, ops).map(|o| o.operand.size())
    }
    /// Relative jumps keep their row's direction (`jrnzp`, `jrm`), so they reassemble whatever the distance; an
    /// alternative opcode (`alt`) is `.db`. `dtc`'s table is not followed: see [`crate::disasm::decode_case`].
    fn decode(&self, addr: u16, bytes: &[u8]) -> Result<Insn, Need> {
        let &c = bytes.first().ok_or(Need(1))?;
        let slot = DECODE[0][c as usize];
        if slot == 0 {
            return unknown(addr, bytes, 1);
        }
        let op = &OPS[slot as usize - 1];
        let b = take(bytes, op.operand.size() as usize)?;
        let word = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
        let next = i32::from(addr) + 1; // relative jumps count from the operand byte
        let ops = match op.operand {
            Kind::None => vec![],
            Kind::Imm8 => vec![DOp::Imm8(b[1])],
            Kind::Imm16 => vec![DOp::Imm16(word(1))],
            Kind::RelFwd => vec![DOp::Target(next + i32::from(b[1]))],
            Kind::RelBack => vec![DOp::Target(next - i32::from(b[1]))],
            Kind::Lp => vec![DOp::Imm8(c - op.code)],
            Kind::Cal => vec![DOp::Imm16(u16::from(c - op.code) << 8 | u16::from(b[1]))],
            Kind::Ptc => vec![DOp::Num(b[1]), DOp::Imm16(word(2))],
        };
        let flow = flow(op.mnem);
        let mut insn = Insn::new(addr, b, op.mnem, ops, flow, None);
        insn.target = transfer_target(flow, &insn.ops);
        insn.undoc = op.undoc;
        insn.data = op.alt;
        Ok(insn)
    }
    fn encode(&self, mnem: &str, ops: &[Operand], env: &mut dyn Env, out: &mut Vec<u8>) -> Result<(), InsnError> {
        let op = row(mnem, ops)?;
        let next = env.pc() + 1; // relative jumps count from the operand byte
        match op.operand {
            Kind::None => out.push(op.code),
            Kind::Imm8 => {
                let e = value(&ops[0])?;
                let v = env.eval(e)?;
                out.extend([op.code, byte(v, e, "a byte operand")?]);
            }
            Kind::Imm16 => {
                let e = value(&ops[0])?;
                let v = env.eval(e)?;
                out.push(op.code);
                out.extend(word(v, e, "a word operand", Endian::Big)?);
            }
            Kind::RelFwd | Kind::RelBack => {
                let e = value(&ops[0])?;
                let target = env.eval(e)?;
                let Some(d) = target.checked_sub(next) else {
                    return Err(InsnError::At(Some(e.span), format!("jump target {target} is out of range")));
                };
                let (code, n) = match pair(mnem) {
                    Some((p, m)) => {
                        if d >= 0 {
                            (p.code, d)
                        } else {
                            (m.code, -d)
                        }
                    }
                    None => {
                        let fwd = op.operand == Kind::RelFwd;
                        let n = if fwd { d } else { -d };
                        if n < 0 {
                            let (wrong, other) = if fwd {
                                (format!("jumps forward, but the target is {} bytes back", -d), 'm')
                            } else {
                                (format!("jumps backward, but the target is {d} bytes ahead"), 'p')
                            };
                            let stem = &mnem[..mnem.len() - 1];
                            let hint = if DIRECTION_FREE.contains(&stem) {
                                format!("; use `{stem}{other}`, or `{stem}` to pick the direction")
                            } else {
                                String::new()
                            };
                            return Err(InsnError::At(Some(e.span), format!("`{mnem}` {wrong}{hint}")));
                        }
                        (op.code, n)
                    }
                };
                if n > 255 {
                    let dir = if d < 0 { "back" } else { "ahead" };
                    return Err(InsnError::At(
                        Some(e.span),
                        format!("jump target out of range: {n} bytes {dir}, at most 255"),
                    ));
                }
                out.extend([code, n as u8]);
            }
            Kind::Lp => {
                let e = value(&ops[0])?;
                let v = env.eval(e)?;
                if !(0..=0x3F).contains(&v) {
                    return Err(InsnError::At(
                        Some(e.span),
                        format!("{v} ({}) is not an `lp` address (0..63); use `lip` for the others", fmt_hex(v)),
                    ));
                }
                out.push(op.code + v as u8);
            }
            Kind::Cal => {
                let e = value(&ops[0])?;
                let v = env.eval(e)?;
                if !(0..=0x1FFF).contains(&v) {
                    return Err(InsnError::At(
                        Some(e.span),
                        format!("`cal` reaches 0x0000..0x1FFF, not {}; use `call`", fmt_hex(v)),
                    ));
                }
                out.extend([op.code | (v >> 8) as u8, v as u8]);
            }
            Kind::Ptc => {
                let (k, a) = (value(&ops[0])?, value(&ops[1])?);
                let kv = env.eval(k);
                let av = env.eval(a);
                let (kv, av) = (kv?, av?);
                out.extend([op.code, byte(kv, k, "the key byte")?]);
                out.extend(word(av, a, "the address word", Endian::Big)?);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_opcode_is_a_row_or_unknown() {
        let mut seen = [0u8; 256];
        for o in OPS {
            for c in o.code..=o.last {
                seen[c as usize] += 1;
            }
        }
        for &u in UNKNOWN {
            seen[u as usize] += 1;
        }
        assert!(seen.iter().all(|&n| n == 1));
        assert_eq!(UNKNOWN.len(), 16);
    }

    #[test]
    fn each_mnemonic_has_one_canonical_row() {
        for o in OPS {
            let canon: Vec<_> = OPS.iter().filter(|r| r.mnem == o.mnem && !r.alt).collect();
            assert_eq!(canon.len(), 1, "{}", o.mnem);
        }
        for m in DIRECTION_FREE {
            assert!(lookup(m).is_none(), "{m} is both a row and direction-free");
            assert!(pair(m).is_some());
        }
    }

    // ------------------------------------------------------------ through the assembler

    fn bytes(src: &str) -> Vec<u8> {
        crate::tests::bytes(&format!(".cpu sc61860\n{src}"))
    }

    fn first_error(src: &str) -> String {
        crate::tests::first_error(&format!(".cpu sc61860\n{src}"))
    }

    #[test]
    fn plain_rows() {
        assert_eq!(
            bytes("lii 0x17\nLIDP 0x1234\nrtn\ncpid 3\ndata\nnopw\nnopt\nliih 1"),
            vec![0x00, 0x17, 0x10, 0x12, 0x34, 0x37, 0xD7, 0x03, 0x35, 0x4D, 0xCE, 0x72, 0x01]
        );
        assert_eq!(bytes(".dw 0x1234"), vec![0x12, 0x34]);
        assert_eq!(bytes("lia -1\nlia (2 + 3) * 2"), vec![0x02, 0xFF, 0x02, 10]);
        assert!(first_error("lia 256").starts_with("256 (0x100) does not fit in a byte operand"));
        assert!(first_error("jp 0x10000").starts_with("65536 (0x10000) does not fit in a word operand"));
        assert_eq!(first_error("rtn 1"), "`rtn` takes no operand");
        assert_eq!(first_error("lia"), "`lia` takes one operand");
        assert_eq!(first_error("ptc 1"), "`ptc` takes 2 operands");
        assert_eq!(first_error("case1 1, 2"), "unknown instruction `case1` for cpu sc61860");
        assert_eq!(first_error("lia #1"), "sc61860 has no `#` operands");
    }

    #[test]
    fn lp_and_cal_fold_into_the_opcode() {
        assert_eq!(
            bytes("lp 0\nlp 63\ncal 0\ncal 0x1FFF\ncal 0x0123"),
            vec![0x80, 0xBF, 0xE0, 0x00, 0xFF, 0xFF, 0xE1, 0x23]
        );
        assert_eq!(first_error("lp 64"), "64 (0x40) is not an `lp` address (0..63); use `lip` for the others");
        assert_eq!(first_error("lp -1"), "-1 (-0x1) is not an `lp` address (0..63); use `lip` for the others");
        assert_eq!(first_error("cal 0x2000"), "`cal` reaches 0x0000..0x1FFF, not 0x2000; use `call`");
    }

    #[test]
    fn relative_jumps() {
        // Explicit direction: n counts from the operand byte.
        assert_eq!(bytes(".org 0x100\nX: jrnzp X + 1\njrnzm X"), vec![0x28, 0x00, 0x29, 0x03]);
        assert_eq!(bytes(".org 0x100\nX: jrp X + 256\nloop X"), vec![0x2C, 0xFF, 0x2F, 0x03]);
        // Direction-free: P for a target at or after the operand byte, M before it.
        assert_eq!(
            bytes(".org 0x100\nX: jr X + 1\njrz X\njrc Y\njrnc X\nY: jrnz Y"),
            vec![0x2C, 0x00, 0x39, 0x03, 0x3A, 0x03, 0x2B, 0x07, 0x29, 0x01]
        );
        assert_eq!(bytes(".org 0x100\nX: jr X + 256\njr X - 252"), vec![0x2C, 0xFF, 0x2D, 0xFF]);
        assert_eq!(first_error("jrz ~0x7FFF_FFFF_FFFF_FFFF"), "jump target -9223372036854775808 is out of range");
        assert_eq!(first_error(".org 0x100\nX: jr X + 257"), "jump target out of range: 256 bytes ahead, at most 255");
        assert_eq!(first_error(".org 0x100\nX: jr X - 255"), "jump target out of range: 256 bytes back, at most 255");
        assert_eq!(
            first_error(".org 0x100\nX: jrzp X"),
            "`jrzp` jumps forward, but the target is 1 bytes back; use `jrzm`, or `jrz` to pick the direction"
        );
        assert_eq!(
            first_error(".org 0x100\nX: jrcm X + 5"),
            "`jrcm` jumps backward, but the target is 4 bytes ahead; use `jrcp`, or `jrc` to pick the direction"
        );
        assert_eq!(first_error(".org 0x100\nX: loop X + 5"), "`loop` jumps backward, but the target is 4 bytes ahead");
    }

    #[test]
    fn case_tables() {
        let src = ".org 0x200\nptc 2, DONE\ndtc\n.case 0x41, A1\n.case 'B', 0x1234\n.dw DONE\nA1: rtn\nDONE: rtn";
        assert_eq!(
            bytes(src),
            vec![0x7A, 0x02, 0x02, 0x0E, 0x69, 0x41, 0x02, 0x0D, 0x42, 0x12, 0x34, 0x02, 0x0E, 0x37, 0x37]
        );
        assert!(first_error("ptc 256, 0").starts_with("256 (0x100) does not fit in the key byte"));
    }

    #[test]
    fn no_register_names() {
        // Every name is free for symbols: the CPU has no register operands.
        assert_eq!(bytes("A = 1\nX: lia A\njp X"), vec![0x02, 0x01, 0x79, 0x00, 0x00]);
    }

    /// Splits one CSV line (quoted fields with `""` escapes).
    fn csv_fields(line: &str) -> Vec<String> {
        let (mut out, mut cur, mut q, mut chars) = (Vec::new(), String::new(), false, line.chars().peekable());
        while let Some(c) = chars.next() {
            match (c, q) {
                ('"', true) if chars.peek() == Some(&'"') => {
                    cur.push('"');
                    chars.next();
                }
                ('"', _) => q = !q,
                (',', false) => out.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            }
        }
        out.push(cur);
        out
    }

    /// Gate 2 and the drift test (PLAN §1, §8.1): every CSV row is a table row with the same opcodes, name and
    /// size, every unknown row is unknown here, and encoding each row's mnemonic gives its opcode (the canonical
    /// one for mnemonics with alternates). Skipped when PC-1403-Ref is not checked out.
    #[test]
    fn sc61860_table_matches_ref_csv() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let refdir = std::env::var_os("SC61860_REF")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| root.join("../sharp/PC-1403/PC-1403-Ref"));
        let path = refdir.join("CPU/data/sc61860-opcodes.csv");
        let Ok(text) = std::fs::read_to_string(&path) else {
            eprintln!("skipped: {} not found (set SC61860_REF)", path.display());
            return;
        };
        let mut lines = text.lines();
        let head = csv_fields(lines.next().unwrap());
        let col = |n: &str| head.iter().position(|h| h == n).unwrap();
        let (c_op, c_mn, c_by, c_st) = (col("op"), col("mnemonic"), col("bytes"), col("status"));
        let mut rows = 0;
        for line in lines.filter(|l| !l.trim().is_empty()) {
            let f = csv_fields(line);
            let (op, mn, by, st) = (&f[c_op], &f[c_mn], &f[c_by], &f[c_st]);
            let lo = u8::from_str_radix(&op[..2], 16).unwrap();
            let hi = if op.contains('-') { u8::from_str_radix(&op[op.len() - 2..], 16).unwrap() } else { lo };
            if st == "unknown" {
                assert!(UNKNOWN.contains(&lo) && lo == hi, "{op}: unknown in the CSV, a row here");
                continue;
            }
            rows += 1;
            let row = OPS.iter().find(|o| o.code == lo).unwrap_or_else(|| panic!("{op} {mn}: missing"));
            assert_eq!(row.last, hi, "{op}");
            let ours = match mn.trim_end_matches('?').to_ascii_lowercase().as_str() {
                "case1" => "ptc".to_string(),
                "case2" => "dtc".to_string(),
                m => m.to_string(),
            };
            assert_eq!(row.mnem, ours, "{op}");
            assert_eq!(row.undoc, st == "undoc", "{op} {mn}: status");
            if mn != "CASE2" {
                let size: u32 = by.parse().unwrap_or_else(|_| panic!("{op}: bytes `{by}`"));
                assert_eq!(row.operand.size(), size, "{op} {mn}: size");
            }
            // Encode: canonical rows give their own opcode, alternates the canonical one.
            let operand = match row.operand {
                Kind::None => "",
                Kind::Lp => " 0x3F",
                Kind::Cal => " 0x1ABC",
                Kind::Ptc => " 0x12, 0x3456",
                Kind::RelFwd => " $ + 1 + 0x80",
                Kind::RelBack => " $ + 1 - 0x80",
                Kind::Imm8 => " 0xA5",
                Kind::Imm16 => " 0x3456",
            };
            let b = bytes(&format!("{}{operand}", row.mnem));
            let want: Vec<u8> = match row.operand {
                Kind::None => vec![lookup(row.mnem).unwrap().code],
                Kind::Lp => vec![0xBF],
                Kind::Cal => vec![0xFA, 0xBC],
                Kind::Ptc => vec![0x7A, 0x12, 0x34, 0x56],
                Kind::RelFwd | Kind::RelBack => vec![row.code, 0x80],
                Kind::Imm8 => vec![lookup(row.mnem).unwrap().code, 0xA5],
                Kind::Imm16 => vec![row.code, 0x34, 0x56],
            };
            assert_eq!(b, want, "{op} {mn}");
        }
        assert_eq!(rows + UNKNOWN.len(), text.lines().filter(|l| !l.trim().is_empty()).count() - 1);
    }
}
