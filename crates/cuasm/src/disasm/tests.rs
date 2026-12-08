//! The decoder's tests: every table row decodes to itself; every opcode of every prefix page decodes (or is `.db`);
//! and the invariant `assemble(render(decode(b))) == b[..len]` over every opcode with sampled operand bytes, at the
//! ends of the address space, and over random bytes.

use super::*;
use crate::cpu::{by_name, lh5801, sc61860, z80};

const CPUS: [&str; 5] = ["sc61860", "lh5801", "lh5803", "z80", "z80u"];

fn cpu(name: &str) -> &'static dyn Cpu {
    by_name(name).unwrap()
}

fn dec(name: &str, addr: u16, bytes: &[u8]) -> Insn {
    decode(cpu(name), addr, bytes).unwrap_or_else(|n| panic!("{name} {bytes:02X?}: {n:?}"))
}

fn text(name: &str, addr: u16, bytes: &[u8]) -> String {
    render(cpu(name), &dec(name, addr, bytes), &NoNames)
}

/// The prefix pages of a CPU: name, the bytes before the opcode, and whether a displacement byte comes between them
/// and the opcode (Z80 DD CB d op).
fn pages(name: &str) -> Vec<(&'static str, Vec<u8>, bool)> {
    match name {
        "sc61860" => vec![("", vec![], false)],
        "lh5801" | "lh5803" => vec![("", vec![], false), ("FD", vec![0xFD], false)],
        _ => vec![
            ("", vec![], false),
            ("CB", vec![0xCB], false),
            ("DD", vec![0xDD], false),
            ("ED", vec![0xED], false),
            ("FD", vec![0xFD], false),
            ("DDCB", vec![0xDD, 0xCB], true),
            ("FDCB", vec![0xFD, 0xCB], true),
        ],
    }
}

/// Opcode `code` of a page with `tail` as the bytes after it (or the displacement and then the rest).
fn insn_bytes(prefix: &[u8], disp_first: bool, code: u8, tail: &[u8; 4]) -> Vec<u8> {
    let mut b = prefix.to_vec();
    if disp_first {
        b.extend([tail[0], code]);
        b.extend(&tail[1..]);
    } else {
        b.push(code);
        b.extend(tail);
    }
    b
}

/// A small pseudo-random generator (no dependencies).
struct Lcg(u32);

impl Lcg {
    fn byte(&mut self) -> u8 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 24) as u8
    }
}

/// Operand bytes: the edges and some pseudo-random ones.
fn samples() -> Vec<[u8; 4]> {
    let mut v = vec![[0; 4], [0xFF; 4], [0x80, 0x7F, 0x01, 0xFE], [0x7F, 0x80, 0xFE, 0x01], [0x01, 0x00, 0x80, 0xFF]];
    let mut r = Lcg(0x1234_5678);
    for _ in 0..5 {
        v.push([r.byte(), r.byte(), r.byte(), r.byte()]);
    }
    v
}

/// The source `.cpu NAME`, `.org ORG` and `lines` assembled in memory: the bytes, or the diagnostics.
fn assemble(name: &str, org: u16, lines: &[String]) -> Result<Vec<u8>, String> {
    let src = format!(".cpu {name}\n.org 0x{org:04X}\n{}\n", lines.join("\n"));
    let a = crate::tests::asm(&src);
    if !a.ok() {
        return Err(a.render_diagnostics());
    }
    Ok(a.outputs.first().map(|o| o.bytes.clone()).unwrap_or_default())
}

/// The invariant over `insns`, laid out one after the other: rendered and assembled in one source, they give their
/// bytes back. On a mismatch the first instruction that does not reassemble alone is named. The count checked.
fn round_trip(name: &str, insns: &[Insn]) -> usize {
    let Some(first) = insns.first() else { return 0 };
    let lines: Vec<String> = insns.iter().map(|i| render(cpu(name), i, &NoNames)).collect();
    let want: Vec<u8> = insns.iter().flat_map(|i| i.bytes.iter().copied()).collect();
    if assemble(name, first.addr, &lines).as_ref() == Ok(&want) {
        return insns.len();
    }
    for (i, l) in insns.iter().zip(&lines) {
        let got = assemble(name, i.addr, std::slice::from_ref(l));
        assert_eq!(got, Ok(i.bytes.clone()), "{name} at {:04X}: `{l}` from {:02X?}", i.addr, i.bytes);
    }
    panic!("{name}: every line reassembles alone, but not all together");
}

/// Collects instructions laid out from an origin, in chunks that fit below 0x10000, checking each full chunk.
struct Layout {
    name: &'static str,
    insns: Vec<Insn>,
    addr: u32,
    chunk: usize,
    checked: usize,
}

impl Layout {
    /// Origins of the chunks in turn: the bottom, the middle and near the top of the address space.
    const ORGS: [u32; 5] = [0x0000, 0x4000, 0xF7F0, 0x0010, 0x8000];
    const CHUNK: usize = 512; // at most 4 bytes each: 2 KiB

    fn new(name: &'static str) -> Layout {
        Layout { name, insns: Vec::new(), addr: Self::ORGS[0], chunk: 0, checked: 0 }
    }

    /// Decodes `bytes` at the next address; the instruction (or None when it was too short).
    fn push(&mut self, bytes: &[u8]) -> Option<Insn> {
        let insn = decode(cpu(self.name), self.addr as u16, bytes).ok()?;
        self.addr += insn.len as u32;
        self.insns.push(insn.clone());
        if self.insns.len() == Self::CHUNK {
            self.flush();
        }
        Some(insn)
    }

    fn flush(&mut self) {
        self.checked += round_trip(self.name, &self.insns);
        self.insns.clear();
        self.chunk += 1;
        self.addr = Self::ORGS[self.chunk % Self::ORGS.len()];
    }

    fn finish(mut self) -> usize {
        self.flush();
        self.checked
    }
}

// ---------------------------------------------------------------- every row decodes to itself

#[test]
fn sc61860_rows_decode_to_themselves() {
    let mut opcodes = 0;
    for o in sc61860::OPS {
        for c in o.code..=o.last {
            let i = dec("sc61860", 0x100, &[c, 0x12, 0x34, 0x56]);
            assert_eq!(i.mnem, o.mnem, "{c:02X}");
            assert_eq!((i.len, i.undoc, i.data), (o.operand.size() as usize, o.undoc, o.alt), "{c:02X}");
            opcodes += 1;
        }
    }
    assert_eq!((sc61860::OPS.len(), opcodes), (146, 240));
}

fn lh5801_shape(s: lh5801::Shape, o: Op) -> bool {
    use lh5801::Shape as S;
    match (s, o) {
        (S::Reg(a), Op::Reg(b)) | (S::Mem(a), Op::Mem(b)) | (S::Me1(a), Op::Me1(b)) => a == b,
        (S::Imm8, Op::Imm8(_)) | (S::Imm16, Op::Imm16(_)) | (S::Abs, Op::Abs(_)) | (S::Me1Abs, Op::Me1Abs(_)) => true,
        (S::Rel, Op::Target(_)) | (S::Vec | S::Vej, Op::Vector(_)) => true,
        _ => false,
    }
}

#[test]
fn lh5801_rows_decode_to_themselves() {
    let mut opcodes = 0;
    for name in ["lh5801", "lh5803"] {
        for o in lh5801::OPS {
            let codes: Vec<u8> = if o.mnem == "vej" {
                let last = if o.undoc { 0xFE } else { 0xF6 };
                (o.code..=last).step_by(2).collect()
            } else {
                vec![o.code]
            };
            for c in codes {
                let mut b = if o.fd { vec![0xFD] } else { vec![] };
                b.extend([c, 0x12, 0x34, 0x56]);
                let i = dec(name, 0x100, &b);
                assert_eq!(i.mnem, o.mnem, "{b:02X?}");
                assert_eq!((i.len, i.undoc, i.data), (o.size() as usize, o.undoc, false), "{b:02X?}");
                assert!(o.ops.len() == i.ops.len() && o.ops.iter().zip(&i.ops).all(|(&s, &d)| lh5801_shape(s, d)));
                opcodes += 1;
            }
        }
    }
    assert_eq!((lh5801::OPS.len(), opcodes / 2), (335, 365));
}

fn z80_shape(s: z80::Shape, o: Op) -> bool {
    use z80::Shape as S;
    match (s, o) {
        (S::Reg(a), Op::Reg(b)) | (S::Mem(a), Op::Mem(b)) | (S::Idx(a), Op::Idx(b, _)) => a == b,
        (S::Imm8 | S::Rst, Op::Imm8(_)) | (S::Imm16, Op::Imm16(_)) | (S::Abs, Op::Abs(_)) | (S::Port, Op::Port(_)) => {
            true
        }
        (S::Rel, Op::Target(_)) | (S::Bit | S::Im | S::Zero, Op::Num(_)) => true,
        _ => false,
    }
}

/// The bytes of Z80 opcode `code` behind `prefix` (0, one byte, or DD CB / FD CB with the displacement 5).
fn z80_bytes(prefix: u16, code: u8) -> Vec<u8> {
    match prefix {
        0 => vec![code, 0x12, 0x34, 0x56],
        0x01..=0xFF => vec![prefix as u8, code, 0x12, 0x34, 0x56],
        _ => vec![(prefix >> 8) as u8, 0xCB, 0x05, code],
    }
}

#[test]
fn z80_rows_decode_to_themselves() {
    let mut opcodes = 0;
    for o in z80::OPS {
        let codes: Vec<u8> =
            match o.ops.iter().find(|s| matches!(s, z80::Shape::Bit | z80::Shape::Rst | z80::Shape::Im)) {
                Some(z80::Shape::Bit | z80::Shape::Rst) => (0..8).map(|k| o.code + 8 * k).collect(),
                Some(_) => vec![0x46, 0x56, 0x5E],
                None => vec![o.code],
            };
        for (k, &c) in codes.iter().enumerate() {
            let b = z80_bytes(o.prefix, c);
            let i = dec("z80u", 0x100, &b);
            assert_eq!(i.mnem, o.mnem, "{b:02X?}");
            assert_eq!((i.len, i.undoc, i.data), (o.size() as usize, o.undoc, false), "{b:02X?}");
            assert!(o.ops.len() == i.ops.len() && o.ops.iter().zip(&i.ops).all(|(&s, &d)| z80_shape(s, d)), "{b:02X?}");
            // The folded field comes back: bit k, rst 8k, im k.
            let folded = i.ops.iter().find_map(|d| match d {
                Op::Num(n) if o.mnem != "out" => Some(*n as usize),
                Op::Imm8(t) if o.mnem == "rst" => Some(*t as usize / 8),
                _ => None,
            });
            if codes.len() > 1 {
                assert_eq!(folded, Some(k), "{b:02X?}");
            }
            // `.cpu z80` writes an undocumented row as `.db`.
            let i = dec("z80", 0x100, &b);
            assert_eq!((i.mnem, i.undoc, i.data), (o.mnem, o.undoc, o.undoc), "{b:02X?}");
            opcodes += 1;
        }
    }
    // A duplicate decodes as the instruction it runs as, written `.db`.
    for d in z80::DUPS {
        let i = dec("z80u", 0x100, &z80_bytes(d.prefix, d.code));
        let of = dec("z80u", 0x100, &z80_bytes(d.of_prefix, d.of_code));
        assert_eq!((i.mnem, &i.ops, i.flow, i.undoc, i.data), (of.mnem, &of.ops, of.flow, true, true), "{d:?}");
    }
    assert_eq!((z80::OPS.len(), opcodes, z80::DUPS.len()), (721, 1136, 132));
}

// ---------------------------------------------------------------- every opcode of every page, round trip

/// Per CPU and page: (opcodes decoded as instructions, opcodes written as `.db`, counted with the operand bytes
/// 01 00 80 FF; a prefix counts in its own page); every opcode with every operand sample checked against the
/// assembler; every shorter slice asks for more bytes.
#[test]
fn every_opcode_of_every_page_round_trips() {
    let mut report = Vec::new();
    for name in CPUS {
        let mut layout = Layout::new(name);
        for (page, prefix, disp_first) in pages(name) {
            let (mut insns, mut data) = (0, 0);
            for code in 0..=255u8 {
                let z80 = name.starts_with("z80");
                let prefix_byte = match page {
                    "" => name != "sc61860" && code == 0xFD || z80 && matches!(code, 0xCB | 0xDD | 0xED),
                    "DD" | "FD" => z80 && code == 0xCB,
                    _ => false,
                };
                for (k, tail) in samples().iter().enumerate() {
                    let b = insn_bytes(&prefix, disp_first, code, tail);
                    let i = layout.push(&b).unwrap_or_else(|| panic!("{name} {b:02X?}: too short"));
                    assert!(i.len >= 1 && i.bytes == b[..i.len]);
                    for short in 0..i.len {
                        match decode(cpu(name), 0, &b[..short]) {
                            Err(Need(n)) => assert!(n > short && n <= i.len, "{name} {b:02X?}[..{short}]: Need({n})"),
                            Ok(x) => panic!("{name} {b:02X?}[..{short}] decodes: {x:?}"),
                        }
                    }
                    if k == 4 && !prefix_byte {
                        if i.data { data += 1 } else { insns += 1 }
                    }
                }
            }
            report.push(format!("{name} {page:>4}: {insns} decoded, {data} .db"));
        }
        let checked = layout.finish();
        report.push(format!("{name}: {checked} round trips"));
    }
    let report = report.join("\n");
    eprintln!("{report}");
    assert_eq!(
        report,
        "sc61860     : 232 decoded, 24 .db\nsc61860: 2560 round trips\n\
         lh5801     : 248 decoded, 7 .db\nlh5801   FD: 117 decoded, 139 .db\nlh5801: 5120 round trips\n\
         lh5803     : 248 decoded, 7 .db\nlh5803   FD: 117 decoded, 139 .db\nlh5803: 5120 round trips\n\
         z80     : 252 decoded, 0 .db\nz80   CB: 248 decoded, 8 .db\nz80   DD: 39 decoded, 216 .db\n\
         z80   ED: 56 decoded, 200 .db\nz80   FD: 39 decoded, 216 .db\nz80 DDCB: 31 decoded, 225 .db\n\
         z80 FDCB: 31 decoded, 225 .db\nz80: 17920 round trips\n\
         z80u     : 252 decoded, 0 .db\nz80u   CB: 256 decoded, 0 .db\nz80u   DD: 85 decoded, 170 .db\n\
         z80u   ED: 58 decoded, 198 .db\nz80u   FD: 85 decoded, 170 .db\nz80u DDCB: 200 decoded, 56 .db\n\
         z80u FDCB: 200 decoded, 56 .db\nz80u: 17920 round trips"
    );
}

/// Relative jumps at both ends of the address space, whose targets wrap: printed unwrapped, they reassemble.
#[test]
fn wrapping_targets_round_trip() {
    let mut checked = 0;
    for name in CPUS {
        for (_, prefix, disp_first) in pages(name) {
            for code in 0..=255u8 {
                for tail in [[0xFF; 4], [0x80; 4], [0x00; 4], [0x7F; 4]] {
                    let b = insn_bytes(&prefix, disp_first, code, &tail);
                    let i = dec(name, 0, &b);
                    if !i.ops.iter().any(|o| matches!(o, Op::Target(_))) {
                        continue;
                    }
                    for addr in [0, (0x1_0000 - i.len) as u16] {
                        let i = dec(name, addr, &b);
                        let t = i.ops.iter().find_map(|o| if let Op::Target(t) = o { Some(*t) } else { None });
                        assert_eq!(i.target, t.map(|t| t as u16));
                        checked += round_trip(name, std::slice::from_ref(&i));
                    }
                }
            }
        }
    }
    assert_eq!(checked, 488);
}

/// Random bytes, decoded one instruction after the other: the whole listing reassembles to them.
#[test]
fn random_bytes_round_trip() {
    for name in CPUS {
        for seed in 1..=4u32 {
            let mut r = Lcg(seed.wrapping_mul(0x9E37_79B9));
            let bytes: Vec<u8> = (0..4096).map(|_| r.byte()).collect();
            let mut layout = Layout::new(name);
            let mut at = 0;
            while let Some(i) = layout.push(&bytes[at..]) {
                at += i.len;
            }
            assert!(bytes.len() - at < 4, "{name}: stopped at {at}");
            layout.finish();
        }
    }
}

// ---------------------------------------------------------------- spellings, flows, names

#[test]
fn z80_spellings() {
    let t = |b: &[u8]| text("z80", 0x100, b);
    assert_eq!(t(&[0xDD, 0x7E, 0x12]), "ld a, (ix + 0x12)");
    assert_eq!(t(&[0xFD, 0x36, 0xFF, 0x80]), "ld (iy - 0x01), 0x80");
    assert_eq!(t(&[0xDD, 0x34, 0x00]), "inc (ix + 0x00)");
    assert_eq!(t(&[0xDD, 0xE9]), "jp (ix)");
    assert_eq!(t(&[0xFD, 0xCB, 0x80, 0x7E]), "bit 7, (iy - 0x80)");
    assert_eq!(t(&[0xED, 0x5E]), "im 2");
    assert_eq!(t(&[0xE7]), "rst 0x20");
    assert_eq!(t(&[0x08]), "ex af, af'");
    assert_eq!(t(&[0xDB, 0x40]), "in a, (0x40)");
    assert_eq!(t(&[0xED, 0x4B, 0x02, 0xC0]), "ld bc, (0xC002)");
    assert_eq!(t(&[0x20, 0xFE]), "jr nz, 0x0100");
    assert_eq!(t(&[0x18, 0x7F]), "jr 0x0181");
    // What `.cpu z80` cannot write, and what no row covers.
    assert_eq!(t(&[0xDD, 0x7C]), ".db 0xDD, 0x7C ; ld a, ixh");
    assert_eq!(t(&[0xCB, 0x30]), ".db 0xCB, 0x30 ; sll b");
    assert_eq!(t(&[0xED, 0x4C]), ".db 0xED, 0x4C ; neg");
    assert_eq!(t(&[0xED, 0x63, 0x34, 0x12]), ".db 0xED, 0x63, 0x34, 0x12 ; ld (0x1234), hl");
    assert_eq!(t(&[0xDD, 0xCB, 0x05, 0x41]), ".db 0xDD, 0xCB, 0x05, 0x41 ; bit 0, (ix + 0x05)");
    assert_eq!(t(&[0xDD, 0x00]), ".db 0xDD ; nop");
    assert_eq!(t(&[0xDD, 0xED, 0x44]), ".db 0xDD ; nop");
    assert_eq!(t(&[0xED, 0x77]), ".db 0xED, 0x77 ; nop");
    assert_eq!(t(&[0xED, 0x00]), ".db 0xED, 0x00 ; nop");
    let u = |b: &[u8]| text("z80u", 0x100, b);
    assert_eq!(u(&[0xDD, 0x7C]), "ld a, ixh");
    assert_eq!(u(&[0xED, 0x70]), "in (c)");
    assert_eq!(u(&[0xED, 0x71]), "out (c), 0");
    assert_eq!(u(&[0xFD, 0xCB, 0xFF, 0x98]), "res 3, (iy - 0x01), b");
    assert_eq!(u(&[0xED, 0x4C]), ".db 0xED, 0x4C ; neg");
}

#[test]
fn z80_flows() {
    let f = |b: &[u8]| {
        let i = dec("z80", 0x100, b);
        (i.flow, i.target)
    };
    assert_eq!(f(&[0xC3, 0x34, 0x12]), (Flow::Jump, Some(0x1234)));
    assert_eq!(f(&[0xCA, 0x34, 0x12]), (Flow::CondJump, Some(0x1234)));
    assert_eq!(f(&[0x18, 0xFE]), (Flow::Jump, Some(0x100)));
    assert_eq!(f(&[0x10, 0x00]), (Flow::CondJump, Some(0x102)));
    assert_eq!(f(&[0xCD, 0x00, 0x80]), (Flow::Call, Some(0x8000)));
    assert_eq!(f(&[0xDC, 0x00, 0x80]), (Flow::CondCall, Some(0x8000)));
    assert_eq!(f(&[0xFF]), (Flow::Call, Some(0x38)));
    assert_eq!(f(&[0xC9]), (Flow::Return, None));
    assert_eq!(f(&[0xC0]), (Flow::CondReturn, None));
    assert_eq!(f(&[0xED, 0x4D]), (Flow::Return, None));
    assert_eq!(f(&[0xED, 0x55]), (Flow::Return, None)); // a retn duplicate: `.db`, but it returns
    assert_eq!(f(&[0x76]), (Flow::Halt, None));
    assert_eq!(f(&[0xE9]), (Flow::Indirect, None));
    assert_eq!(f(&[0xFD, 0xE9]), (Flow::Indirect, None));
    assert_eq!(f(&[0x3E, 0x00]), (Flow::None, None));
    // Wraps: a backward jump at 0 targets 0xFF82.
    let i = dec("z80", 0, &[0x18, 0x80]);
    assert_eq!((i.target, i.ops[0]), (Some(0xFF82), Op::Target(-126)));
    assert_eq!(render(cpu("z80"), &i, &NoNames), "jr -0x7E");
}

#[test]
fn lh5801_spellings_and_flows() {
    let t = |b: &[u8]| text("lh5801", 0x100, b);
    assert_eq!(t(&[0xFD, 0xE9, 0xF0, 0x0B, 0xFD]), "ani #(0xF00B), 0xFD");
    assert_eq!(t(&[0xED, 0x76, 0x4F, 0x40]), "bii (0x764F), 0x40");
    assert_eq!(t(&[0xAA, 0x78, 0x4F]), "ldi s, 0x784F");
    assert_eq!(t(&[0xFD, 0x25]), "lda #(u)");
    assert_eq!(t(&[0x8E, 0x00]), "bch 0x0102");
    assert_eq!(t(&[0x9E, 0x02]), "bch 0x0100");
    assert_eq!(t(&[0x88, 0x00]), "lop ul, 0x0102");
    assert_eq!(t(&[0x35]), "lda (v)"); // undocumented, assembled by `.cpu lh5801`
    // A backward branch over 0 bytes would assemble forward.
    assert_eq!(t(&[0x9E, 0x00]), ".db 0x9E, 0x00 ; bch 0x0102");
    assert_eq!(t(&[0x99, 0x00]), ".db 0x99, 0x00 ; bzr 0x0102");
    assert_eq!(t(&[0xF8]), "vej 0xF8"); // undocumented
    assert_eq!(t(&[0xFE]), "vej 0xFE");
    assert_eq!(t(&[0xFD, 0x00]), ".db 0xFD, 0x00 ; unknown opcode");
    let f = |b: &[u8]| {
        let i = dec("lh5803", 0x100, b);
        (i.flow, i.target)
    };
    assert_eq!(f(&[0xC0]), (Flow::Vector, Some(0xFFC0)));
    assert_eq!(f(&[0xF8]), (Flow::Vector, Some(0xFFF8)));
    assert_eq!(f(&[0xFE]), (Flow::Vector, Some(0xFFFE)));
    assert_eq!((dec("lh5801", 0x100, &[0xF8]).undoc, dec("lh5801", 0x100, &[0xF6]).undoc), (true, false));
    assert_eq!(f(&[0xCD, 0x04]), (Flow::Vector, Some(0xFF04)));
    assert_eq!(f(&[0xC9, 0x00]), (Flow::CondCall, Some(0xFF00)));
    assert_eq!(f(&[0xBE, 0xE2, 0x2B]), (Flow::Call, Some(0xE22B)));
    assert_eq!(f(&[0xBA, 0x12, 0x34]), (Flow::Jump, Some(0x1234)));
    assert_eq!(f(&[0x9E, 0x02]), (Flow::Jump, Some(0x100)));
    assert_eq!(f(&[0x81, 0x0B]), (Flow::CondJump, Some(0x10D)));
    assert_eq!(f(&[0x88, 0x04]), (Flow::CondJump, Some(0xFE)));
    assert_eq!(f(&[0x9A]), (Flow::Return, None));
    assert_eq!(f(&[0x8A]), (Flow::Return, None));
    assert_eq!(f(&[0xFD, 0xB1]), (Flow::Halt, None));
    assert_eq!(f(&[0xFD, 0x4C]), (Flow::Halt, None));
    assert_eq!(f(&[0xFD, 0x5E]), (Flow::Indirect, None));
    assert_eq!(f(&[0xFD, 0x4E]), (Flow::None, None));
}

#[test]
fn sc61860_spellings_and_flows() {
    let t = |b: &[u8]| text("sc61860", 0x100, b);
    assert_eq!(t(&[0x10, 0x30, 0x00]), "lidp 0x3000");
    assert_eq!(t(&[0x88]), "lp 0x08");
    assert_eq!(t(&[0xE4, 0xBA]), "cal 0x04BA");
    assert_eq!(t(&[0x7A, 0x02, 0x49, 0x1A]), "ptc 2, 0x491A");
    assert_eq!(t(&[0x29, 0x04]), "jrnzm 0x00FD");
    assert_eq!(t(&[0x38, 0x00]), "jrzp 0x0101");
    assert_eq!(t(&[0x2F, 0x00]), "loop 0x0101");
    assert_eq!(t(&[0x72, 0x05]), "liih 0x05");
    assert_eq!(t(&[0x73, 0x05]), ".db 0x73, 0x05 ; liih 0x05");
    assert_eq!(t(&[0xCD]), ".db 0xCD ; nopw");
    assert_eq!(t(&[0x16]), ".db 0x16 ; unknown opcode");
    let c = decode_case(0x4912, &[0xA7, 0x51, 0x41]).unwrap();
    assert_eq!((c.len, c.flow), (3, Flow::None));
    assert_eq!(render(cpu("sc61860"), &c, &NoNames), ".case 0xA7, 0x5141");
    assert_eq!(decode_case(0, &[0xA7, 0x51]), Err(Need(3)));
    let f = |b: &[u8]| {
        let i = dec("sc61860", 0x100, b);
        (i.flow, i.target)
    };
    assert_eq!(f(&[0x79, 0x12, 0x34]), (Flow::Jump, Some(0x1234)));
    assert_eq!(f(&[0x7E, 0x12, 0x34]), (Flow::CondJump, Some(0x1234)));
    assert_eq!(f(&[0x2C, 0x01]), (Flow::Jump, Some(0x102)));
    assert_eq!(f(&[0x2D, 0x01]), (Flow::Jump, Some(0x100)));
    assert_eq!(f(&[0x3B, 0x10]), (Flow::CondJump, Some(0xF1)));
    assert_eq!(f(&[0x2F, 0x01]), (Flow::CondJump, Some(0x100)));
    assert_eq!(f(&[0x78, 0x40, 0x4E]), (Flow::Call, Some(0x404E)));
    assert_eq!(f(&[0xFF, 0xFF]), (Flow::Call, Some(0x1FFF)));
    assert_eq!(f(&[0x37]), (Flow::Return, None));
    assert_eq!(f(&[0x7B]), (Flow::Halt, None));
    assert_eq!(f(&[0x69]), (Flow::Indirect, None));
    assert_eq!(f(&[0x7A, 0x02, 0x49, 0x1A]), (Flow::None, None));
}

#[test]
fn names_print_words_and_targets() {
    let names: BTreeMap<u16, String> =
        [(0x1234, "SUB"), (0x0102, "NEXT"), (0x00, "ZERO"), (0x4008, "WORK")].map(|(a, n)| (a, n.into())).into();
    let r = |name: &str, b: &[u8]| render(cpu(name), &dec(name, 0x100, b), &names);
    assert_eq!(r("z80", &[0xCD, 0x34, 0x12]), "call SUB");
    assert_eq!(r("z80", &[0x21, 0x08, 0x40]), "ld hl, WORK");
    assert_eq!(r("z80", &[0x3A, 0x08, 0x40]), "ld a, (WORK)");
    assert_eq!(r("z80", &[0x18, 0x00]), "jr NEXT");
    assert_eq!(r("z80", &[0x3E, 0x00]), "ld a, 0x00"); // bytes never
    assert_eq!(r("z80", &[0xDB, 0x00]), "in a, (0x00)"); // ports neither
    assert_eq!(r("lh5801", &[0x8E, 0x00]), "bch NEXT");
    assert_eq!(r("lh5801", &[0xFD, 0xAE, 0x40, 0x08]), "sta #(0x4008)"); // ME1 neither
    assert_eq!(r("lh5801", &[0xAE, 0x40, 0x08]), "sta (WORK)");
    assert_eq!(r("sc61860", &[0x10, 0x12, 0x34]), "lidp SUB");
    assert_eq!(r("sc61860", &[0xE0, 0x00]), "cal ZERO");
    assert_eq!(render(cpu("sc61860"), &decode_case(0, &[1, 0x12, 0x34]).unwrap(), &names), ".case 0x01, SUB");
    // A closure does as well, and the named text reassembles.
    let lookup = |a: u16| (a == 0x1234).then(|| "SUB".to_string());
    let i = dec("z80", 0x100, &[0xC3, 0x34, 0x12]);
    let line = render(cpu("z80"), &i, &lookup);
    assert_eq!(assemble("z80", 0x100, &["SUB = 0x1234".into(), line]), Ok(vec![0xC3, 0x34, 0x12]));
}

/// Z80 ports by name, through `Names::port` (the others leave it at its default, `None`); a port's name is not a
/// word's: `ld hl, 0x0015` stays a number.
#[test]
fn names_print_ports_where_given() {
    struct Ports;
    impl Names for Ports {
        fn name(&self, _: u16) -> Option<String> {
            None
        }
        fn port(&self, port: u8) -> Option<String> {
            (port == 0x15).then(|| "P_SERU".to_string())
        }
    }
    let r = |b: &[u8]| render(cpu("z80"), &dec("z80", 0x100, b), &Ports);
    assert_eq!(r(&[0xD3, 0x15]), "out (P_SERU), a");
    assert_eq!(r(&[0xDB, 0x15]), "in a, (P_SERU)");
    assert_eq!(r(&[0xDB, 0x16]), "in a, (0x16)");
    assert_eq!(r(&[0x21, 0x15, 0x00]), "ld hl, 0x0015");
    assert_eq!(r(&[0x3E, 0x15]), "ld a, 0x15");
    let lines = vec!["P_SERU = 0x15".to_string(), r(&[0xD3, 0x15]), r(&[0xDB, 0x15])];
    assert_eq!(assemble("z80", 0x100, &lines), Ok(vec![0xD3, 0x15, 0xDB, 0x15]));
}

#[test]
fn no_cpu_and_short_input() {
    let none = cpu("none");
    let i = decode(none, 0, &[0x12, 0x34]).unwrap();
    assert_eq!((i.len, i.data, render(none, &i, &NoNames).as_str()), (1, true, ".db 0x12 ; unknown opcode"));
    for name in CPUS {
        assert_eq!(decode(cpu(name), 0, &[]), Err(Need(1)));
    }
    assert_eq!(decode(cpu("z80"), 0, &[0xDD, 0xCB, 0x05]), Err(Need(4)));
    assert_eq!(decode(cpu("z80"), 0, &[0xC3, 0x00]), Err(Need(3)));
    assert_eq!(decode(cpu("lh5801"), 0, &[0xFD]), Err(Need(2)));
    assert_eq!(decode(cpu("sc61860"), 0, &[0x7A, 0x02]), Err(Need(4)));
}
