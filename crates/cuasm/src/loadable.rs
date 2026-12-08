//! Loadable files: an output wrapped in the header the machine loads, built by sharpdx.
//!
//! - `.machine pc1403`: a `CSAVE M` tape image (`X.tap`), which carries a name (7 characters) and the start
//!   address, and no run address (`.entry` is metadata only there: `Assembly::entry`).
//! - `.machine pc1500`, and `pc1600` with `.cpu lh5803`: the CE-158 file (`X.ce158.bin`), a 27-byte header (name of
//!   16 characters, start, length, run address from `.entry` or `0xFFFF`) in front of the unchanged bytes.
//! - `.machine pc1600` with `.cpu z80`: the PC-1600 file (`X.pc1600.bin`), a 16-byte header (length, start and run
//!   address of 24 bits, the bank in the top byte; no name) in front of the unchanged bytes.

use crate::{Assembly, Diagnostic, Output, machine};

/// The loadable file of one output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loadable {
    pub bytes: Vec<u8>,
    /// The file name's extension, without the dot: `tap`, `ce158.bin`, `pc1600.bin` (the machine registry's).
    pub extension: &'static str,
    /// The format's name in the debug info: `pc1403-tap`, `ce158`, `pc1600`.
    pub format: &'static str,
    /// The length of a header in front of the unchanged payload, or None when the payload is not kept whole
    /// (the tape interleaves checksums).
    pub header_len: Option<usize>,
    /// The name written into the file (empty for the PC-1600 file, whose header has none).
    pub name: String,
    /// Set when the name had to be shortened or changed.
    pub name_warning: Option<Diagnostic>,
}

/// The run address (`.entry`) a builder writes, with `bank()` of the `.entry` symbol when it has a bank.
#[derive(Clone, Copy)]
pub(crate) struct Run {
    pub addr: u32,
    pub bank: Option<i64>,
}

impl Assembly {
    /// The loadable file of `output` for the source's `.machine`. `name` is the name for the header (default:
    /// the source's stem); it is written in upper case and cut to the format's length.
    /// The run address (`.entry`) goes into the only output, or else into the output that holds it (and, when the
    /// `.entry` symbol has a bank, whose `number=` is that bank).
    /// Errors and the name warning point at the output's `.org` (or `.bank`).
    pub fn loadable(&self, output: usize, name: Option<&str>) -> Result<Loadable, Diagnostic> {
        let o =
            self.outputs.get(output).ok_or_else(|| Diagnostic::error(None, format!("there is no output {output}")))?;
        let wanted = name.map(str::to_string).unwrap_or_else(|| self.stem());
        let Some(m) = self.machine.as_deref() else {
            return Err(Diagnostic::error(
                None,
                "no `.machine`: there is no loadable file to write; write the plain .bin",
            ));
        };
        let row = self.cpu.as_deref().and_then(|c| machine::find(m, c));
        match row.map(|r| (r.extension, r.build)) {
            Some((extension, build)) => {
                let holds = |a: u32| {
                    a >= o.start
                        && ((a - o.start) as usize) < o.bytes.len()
                        && self.entry_bank.is_none_or(|b| o.number == Some(b))
                };
                let run = self.entry.map(|(a, _)| a).filter(|&a| self.outputs.len() == 1 || holds(a));
                let run = run.map(|addr| Run { addr, bank: self.entry_bank });
                let l = build(o, &wanted, run).map_err(|e| Diagnostic::error(o.origin, e))?;
                Ok(Loadable { extension, ..l })
            }
            None => Err(Diagnostic::error(o.origin, format!("no loadable file for machine {m} with this cpu"))),
        }
    }
}

/// `.machine pc1403`: a `CSAVE M` tape image.
pub(crate) fn pc1403_tape(o: &Output, wanted: &str, _run: Option<Run>) -> Result<Loadable, String> {
    let header_name = sharpdx::pc1403::tape_name(Some(wanted));
    let bytes = sharpdx::pc1403::machine_tape(&o.bytes, Some(&header_name), o.start, None)
        .map_err(|e| format!("cannot write the PC-1403 tape: {e}"))?;
    let name_warning = (header_name != wanted.to_uppercase()).then(|| {
        let msg = format!("the tape name is `{header_name}`: a PC-1403 tape name has at most 7 characters");
        Diagnostic::warning(o.origin, msg)
    });
    // The extension comes from the machine registry, in `Assembly::loadable`.
    Ok(Loadable { bytes, extension: "", format: "pc1403-tap", header_len: None, name: header_name, name_warning })
}

/// The output's length, for a header's 16-bit fields. The assembler makes no empty output and refuses bytes past
/// FFFF; these guard the header (`file` names the format, `past` says why FFFF is the end).
fn payload_len(o: &Output, file: &str, past: &str) -> Result<usize, String> {
    let len = o.bytes.len();
    if len == 0 {
        return Err(format!("the output is empty: {file} needs at least one byte"));
    }
    if o.start as usize + len > 0x10000 {
        return Err(format!(
            "the output runs from {:04X} to {:X}, past FFFF: {past}",
            o.start,
            o.start as usize + len - 1
        ));
    }
    Ok(len)
}

/// `.machine pc1500` (and the PC-1600's LH5803): the CE-158 file, header and the bytes.
pub(crate) fn ce158(o: &Output, wanted: &str, run: Option<Run>) -> Result<Loadable, String> {
    use sharpdx::header::{BuildHeader, FileType, build_header};
    const HEADER_LEN: usize = 27;
    const NAME_LEN: usize = 16;
    let len = payload_len(o, "a CE-158 file", "a CE-158 file has 16-bit addresses")?;
    let upper = wanted.to_ascii_uppercase();
    if let Some(c) = upper.chars().find(|c| !(' '..='~').contains(c)) {
        return Err(format!(
            "cannot write the CE-158 header: name \"{upper}\" has `{c}`, which is not printable ASCII"
        ));
    }
    let header_name: String = upper.chars().take(NAME_LEN).collect();
    let mut bytes = build_header(BuildHeader {
        device: sharpdx::registry::Device::Pc1500,
        file_type: FileType::Machine,
        name: Some(&header_name),
        payload_len: len,
        start_addr: o.start,
        run_addr: run.map_or(0xFFFF, |r| r.addr),
    });
    debug_assert_eq!(bytes.len(), HEADER_LEN);
    bytes.extend_from_slice(&o.bytes);
    let name_warning = (header_name != upper).then(|| {
        let msg = format!("the file name is `{header_name}`: a CE-158 file name has at most {NAME_LEN} characters");
        Diagnostic::warning(o.origin, msg)
    });
    Ok(Loadable {
        bytes,
        extension: "",
        format: "ce158",
        header_len: Some(HEADER_LEN),
        name: header_name,
        name_warning,
    })
}

/// `.machine pc1600` with `.cpu z80`: the PC-1600 file, header and the bytes. Its addresses have 24 bits, the bank in
/// the top byte: the load bank is the output's `number=` (0 without one), the run bank `bank()` of the `.entry`
/// symbol, else the load bank. Without `.entry` the run address is the load bank's `FFFF`, no auto-start, as the
/// PC-1600's `BSAVE` writes it. The header has no name.
pub(crate) fn pc1600(o: &Output, _wanted: &str, run: Option<Run>) -> Result<Loadable, String> {
    use sharpdx::header::{BuildHeader, FileType, build_header};
    const HEADER_LEN: usize = 16;
    let len = payload_len(o, "a PC-1600 file", "a PC-1600 file's addresses are 16 bits in a bank")?;
    let bank = |b: i64, what: &str| {
        u8::try_from(b)
            .map(u32::from)
            .map_err(|_| format!("{what} {b} does not fit the PC-1600 file's bank byte (0..255)"))
    };
    let load_bank = bank(o.number.unwrap_or(0), "bank number")?;
    let run_addr = match run {
        Some(r) => (r.bank.map_or(Ok(load_bank), |b| bank(b, "the `.entry` bank"))? << 16) | r.addr,
        None => (load_bank << 16) | sharpdx::transfer::PC1600_NO_AUTORUN,
    };
    let mut bytes = build_header(BuildHeader {
        device: sharpdx::registry::Device::Pc1600,
        file_type: FileType::Machine,
        name: None,
        payload_len: len,
        start_addr: (load_bank << 16) | o.start,
        run_addr,
    });
    debug_assert_eq!(bytes.len(), HEADER_LEN);
    bytes.extend_from_slice(&o.bytes);
    Ok(Loadable {
        bytes,
        extension: "",
        format: "pc1600",
        header_len: Some(HEADER_LEN),
        name: String::new(),
        name_warning: None,
    })
}

#[cfg(test)]
mod tests {
    use crate::Options;
    use crate::tests::asm_with;

    fn asm(src: &str, path: &str) -> crate::Assembly {
        let a = asm_with(&[(path, src)], &Options::default());
        assert!(a.ok(), "{}", a.render_diagnostics());
        a
    }

    /// The PC-1403 tape: sharpdx's tape reader gives back the name, the start and the payload.
    #[test]
    fn pc1403_tape_round_trip() {
        let a = asm(".cpu sc61860\n.machine pc1403\n.org 0x8030\nSTART: lia 0x41\njrnz START\nrtn", "count.asm");
        assert!(a.wants_loadable(0));
        let l = a.loadable(0, None).unwrap();
        assert_eq!(
            (l.extension, l.format, l.name.as_str(), l.name_warning.clone()),
            ("tap", "pc1403-tap", "COUNT", None)
        );
        let t = sharpdx::pc1403::tape::read(&l.bytes).unwrap();
        assert_eq!(t.problems, []);
        assert_eq!(t.kind, sharpdx::pc1403::tape::TapeType::Machine);
        assert_eq!(t.name, "COUNT");
        let h = t.machine.unwrap();
        assert_eq!((h.start, h.length), (0x8030, a.outputs[0].bytes.len()));
        assert_eq!(t.payload, a.outputs[0].bytes);
    }

    #[test]
    fn names_and_refusals() {
        let a = asm(".cpu sc61860\n.machine pc1403\n.org 0x8000\nrtn", "a_long_name.asm");
        let l = a.loadable(0, None).unwrap();
        assert_eq!(l.name, "A_LONG_");
        assert_eq!(
            l.name_warning.map(|d| d.message).as_deref(),
            Some("the tape name is `A_LONG_`: a PC-1403 tape name has at most 7 characters")
        );
        assert_eq!(a.loadable(0, Some("hi")).unwrap().name, "HI");
        // A refusal points at the output's `.org`.
        let e = a.loadable(0, Some("é")).unwrap_err();
        assert!(e.message.starts_with("cannot write the PC-1403 tape: name \"É\""), "{}", e.message);
        assert_eq!(e.span.map(|s| (s.line, s.col)), Some((3, 1)));
        // So does the name warning.
        let w = a.loadable(0, None).unwrap().name_warning.unwrap();
        assert_eq!(w.span.map(|s| (s.line, s.col)), Some((3, 1)));
        assert!(a.loadable(0, Some("hi")).unwrap().name_warning.is_none());

        // A `.org` from a macro: the refusal points at the call line in the file, which renders.
        let m = asm(".cpu sc61860\n.machine pc1403\n.macro START\n.org 0x8030\n.endm\nSTART\nrtn", "m.asm");
        let e = m.loadable(0, Some("é")).unwrap_err();
        let s = e.span.unwrap();
        assert_eq!((s.source, s.line), (0, 6));
        let text = e.render(&m.sources);
        assert!(text.starts_with("m.asm:6:"), "{text}");
        assert!(text.contains("START"), "{text}");

        let plain = asm(".cpu sc61860\n.org 0x8000\nrtn", "p.asm");
        assert!(!plain.wants_loadable(0));
        assert_eq!(
            plain.loadable(0, None).unwrap_err().message,
            "no `.machine`: there is no loadable file to write; write the plain .bin"
        );
        // A ROM image (size=) stays raw by default, but can still be wrapped.
        let rom = asm(".cpu sc61860\n.machine pc1403\n.bank R, base=0x4000, size=4\nrtn", "r.asm");
        assert!(!rom.wants_loadable(0));
        assert!(rom.loadable(0, None).is_ok());
    }

    /// The CE-158 file: sharpdx's header reader gives back name, start, run and payload.
    #[test]
    fn ce158_round_trip() {
        let src = ".cpu lh5801\n.machine pc1500\n.entry GO\n.org 0x40C5\n.db 1, 2\nGO: lda (x)\nrtn";
        let a = asm(src, "depreciation_table.asm");
        assert!(a.wants_loadable(0));
        let l = a.loadable(0, None).unwrap();
        assert_eq!(
            (l.extension, l.format, l.header_len, l.name.as_str()),
            ("ce158.bin", "ce158", Some(27), "DEPRECIATION_TAB")
        );
        let w = l.name_warning.unwrap();
        assert_eq!(w.message, "the file name is `DEPRECIATION_TAB`: a CE-158 file name has at most 16 characters");
        assert_eq!(w.span.map(|s| s.line), Some(4));
        let h = sharpdx::header::find(&l.bytes).unwrap();
        assert_eq!(h.device, sharpdx::registry::Device::Pc1500);
        assert_eq!(h.file_type, sharpdx::header::FileType::Machine);
        assert_eq!(h.filename.as_deref(), Some("DEPRECIATION_TAB"));
        assert_eq!((h.start_addr, h.run_addr, h.length), (0x40C5, 0x40C7, a.outputs[0].bytes.len()));
        assert_eq!(&l.bytes[h.payload_start()..], a.outputs[0].bytes);

        // Without `.entry`: no auto-start. The PC-1600's LH5803 side gets the same file.
        let b = asm(".cpu lh5803\n.machine pc1600\n.org 0x7800\nrtn", "p.asm");
        let l = b.loadable(0, Some("go")).unwrap();
        assert_eq!((l.extension, l.name.as_str(), l.name_warning), ("ce158.bin", "GO", None));
        let h = sharpdx::header::find(&l.bytes).unwrap();
        assert_eq!((h.start_addr, h.run_addr, h.filename.as_deref()), (0x7800, 0xFFFF, Some("GO")));

        assert_eq!(
            b.loadable(0, Some("é")).unwrap_err().message,
            "cannot write the CE-158 header: name \"é\" has `é`, which is not printable ASCII"
        );
    }

    /// With banks, the run address goes into the output that holds it.
    #[test]
    fn entry_in_its_bank() {
        let src = ".cpu lh5801\n.machine pc1500\n.entry B1\n.org 0x4000\nrtn\n.bank X\n.org 0x7000\nB1: rtn";
        let a = asm(src, "b.asm");
        let run = |i| sharpdx::header::find(&a.loadable(i, None).unwrap().bytes).unwrap().run_addr;
        assert_eq!((run(0), run(1)), (0xFFFF, 0x7000));
    }

    /// The PC-1600 file: sharpdx's header reader gives back start, run (24 bits, the bank in the top byte) and the
    /// payload.
    #[test]
    fn pc1600_round_trip() {
        let find = |l: &super::Loadable| {
            let h = sharpdx::header::find(&l.bytes).unwrap();
            assert_eq!(
                (h.device, h.file_type),
                (sharpdx::registry::Device::Pc1600, sharpdx::header::FileType::Machine)
            );
            assert_eq!(h.filename, None);
            (h.start_addr, h.run_addr, h.length, l.bytes[h.payload_start()..].to_vec())
        };
        // No bank: bank 0, and the run address from `.entry`.
        let src = ".cpu z80\n.machine pc1600\n.entry GO\n.org 0xC000\n.db 1, 2\nGO: ld a, 0x41\nret";
        let a = asm(src, "hello.asm");
        assert!(a.wants_loadable(0));
        let l = a.loadable(0, Some("ignored")).unwrap();
        assert_eq!(
            (l.extension, l.format, l.header_len, l.name.as_str(), l.name_warning.clone()),
            ("pc1600.bin", "pc1600", Some(16), "", None)
        );
        assert_eq!(find(&l), (0xC000, 0xC002, 5, a.outputs[0].bytes.clone()));

        // A numbered bank is the top byte; without `.entry` the run address is that bank's FFFF (no auto-start).
        let b = asm(".cpu z80\n.machine pc1600\n.bank P, number=1\n.org 0xC000\nret", "b.asm");
        assert_eq!(find(&b.loadable(0, None).unwrap()), (0x01_C000, 0x01_FFFF, 1, vec![0xC9]));

        // `.entry` of a constant with a bank: that bank, even when the code loads into another.
        let c = asm(".cpu z80\n.machine pc1600\nGO = 0x8000 @ 6\n.entry GO\n.org 0xC000\nret", "c.asm");
        assert_eq!(find(&c.loadable(0, None).unwrap()).1, 0x06_8000);

        // Two banks at the same addresses: the run address goes into the one whose number is the label's bank.
        let src = ".cpu z80\n.machine pc1600\n.entry GO\n.bank A, number=1\n.org 0xC000\nret\n\
                   .bank B, number=2\n.org 0xC000\nGO: ret";
        let d = asm(src, "d.asm");
        let runs: Vec<u32> = (0..2).map(|i| find(&d.loadable(i, None).unwrap()).1).collect();
        assert_eq!(runs, [0x01_FFFF, 0x02_C000]);

        let e = asm(".cpu z80\n.machine pc1600\n.bank P, number=256\n.org 0xC000\nret", "e.asm");
        let err = e.loadable(0, None).unwrap_err();
        assert_eq!(err.message, "bank number 256 does not fit the PC-1600 file's bank byte (0..255)");
        assert_eq!(err.span.map(|s| s.line), Some(4));
    }

    #[test]
    fn entry_checks() {
        let diags = |src: &str| {
            crate::tests::asm(src).diagnostics.into_iter().map(|d| (d.severity, d.message)).collect::<Vec<_>>()
        };
        let err = |m: &str| vec![(crate::Severity::Error, m.to_string())];
        assert_eq!(
            diags(".cpu lh5801\n.machine pc1500\n.entry 0x10000\n.org 0x8000\nrtn"),
            err("`.entry` 0x10000 is not a 16-bit address")
        );
        let twice = crate::tests::asm(".cpu lh5801\n.machine pc1500\n.entry 1\n.entry 2\n.org 0x8000\nrtn");
        assert_eq!(twice.diagnostics[0].message, "`.entry` is given twice");
        assert_eq!(twice.entry.map(|(a, s)| (a, s.line)), Some((1, 3)));
        assert_eq!(
            diags(".cpu lh5801\n.entry 0x8000\n.org 0x8000\nrtn"),
            [(crate::Severity::Warning, "`.entry` without `.machine`: there is no loadable file to hold it".into())]
        );
    }

    /// `.machine pc1403`: `.entry` is metadata only (`Assembly::entry`, for tools such as sde's CALL hint); the
    /// tape has no run address, so its bytes are the same as without.
    #[test]
    fn pc1403_entry_is_metadata_only() {
        let body = ".org 0x8030\nlia 1\nGO: rtn";
        let with = asm(&format!(".cpu sc61860\n.machine pc1403\n.entry GO\n{body}"), "t.asm");
        let without = asm(&format!(".cpu sc61860\n.machine pc1403\n{body}"), "t.asm");
        assert_eq!(with.diagnostics, []);
        assert_eq!(with.entry.map(|(a, s)| (a, s.line)), Some((0x8032, 3)));
        assert_eq!(without.entry, None);
        assert_eq!(with.loadable(0, None).unwrap().bytes, without.loadable(0, None).unwrap().bytes);
    }

    /// `.usage`: lines of how to start the program, values filled in; no byte of any output changes.
    #[test]
    fn usage_is_metadata_only() {
        let lines = |a: &crate::Assembly| a.usage.iter().map(|(t, s)| (t.clone(), s.line)).collect::<Vec<_>>();
        for (cpu, machine, ret) in [("sc61860", "pc1403", "rtn"), ("lh5801", "pc1500", "rtn"), ("z80", "pc1600", "ret")]
        {
            let body = format!(".org 0x8030\n.db 1\nGO: {ret}\nN = 12");
            let head = format!(".cpu {cpu}\n.machine {machine}\n");
            let with = asm(
                &format!(
                    "{head}.usage \"X=[passes]: CALL &{{GO}},X\"\n.usage \"{{N:d}} {{N}} {{{{x}}}} {{0x12345}}\"\n{body}"
                ),
                "u.asm",
            );
            let without = asm(&format!("{head}{body}"), "u.asm");
            assert_eq!(with.diagnostics, [], "{machine}");
            assert_eq!(
                lines(&with),
                [("X=[passes]: CALL &8031,X".to_string(), 3), ("12 000C {x} 12345".to_string(), 4)],
                "{machine}"
            );
            assert_eq!(without.usage, []);
            assert_eq!(with.loadable(0, None).unwrap().bytes, without.loadable(0, None).unwrap().bytes, "{machine}");
        }
        // `{c ? a : b}` keeps its colon; `:x` is hex spelled out.
        let a = crate::tests::asm(".cpu lh5801\n.machine pc1500\n.usage \"{1 ? 2 : 3} {255:x} {-1:d}\"");
        assert_eq!(lines(&a), [("0002 00FF -1".to_string(), 3)]);
    }

    #[test]
    fn usage_in_a_macro() {
        let src = ".cpu lh5801\n.machine pc1500\n.macro START at, d\n.usage \"CALL &{at},{d:d} d\"\n.endm\n\
                   .org 0x40C5\nGO: rtn\nSTART GO, 7";
        let a = crate::tests::asm(src);
        assert_eq!(a.diagnostics, []);
        assert_eq!(a.usage.iter().map(|(t, s)| (t.as_str(), s.line)).collect::<Vec<_>>(), [("CALL &40C5,7 d", 8)]);
    }

    #[test]
    fn usage_checks() {
        let diags = |text: &str| {
            let src = format!(".cpu lh5801\n.machine pc1500\n.usage \"{text}\"\nGO: rtn");
            crate::tests::asm(&src)
                .diagnostics
                .into_iter()
                .map(|d| (d.message, d.span.map(|s| s.col)))
                .collect::<Vec<_>>()
        };
        let one = |m: &str, col: u32| vec![(m.to_string(), Some(col))];
        assert_eq!(diags("a {GO"), one("unclosed `{` in the `.usage` text (write `{{` for a brace)", 8));
        assert_eq!(diags("a } b"), one("`}` without `{` in the `.usage` text (write `}}` for a brace)", 8));
        assert_eq!(diags("{ }"), one("`{ }` has no value in the `.usage` text", 8));
        assert_eq!(diags("{GO:q}"), one("unknown format `:q` in `{GO:q}`: `:d` (decimal) or none (hex)", 8));
        // The value's place is inside the string: `NOPE` at column 12.
        assert_eq!(diags("ab{NOPE}")[0].1, Some(12));
        assert_eq!(diags("{GO +}")[0].1, Some(14));
        assert_eq!(diags("{-1}"), one("`.usage` value -1 is negative: write it with `:d`", 10));
        let plain = crate::tests::asm(".cpu lh5801\n.usage \"a\"\n.usage \"b\"\nrtn");
        let msgs: Vec<_> = plain.diagnostics.iter().map(|d| (d.severity, d.message.as_str())).collect();
        assert_eq!(
            msgs,
            [(crate::Severity::Warning, "`.usage` without `.machine`: there is no loadable file to start")]
        );
        assert_eq!(plain.usage.len(), 2);
    }

    #[test]
    fn machine_checks() {
        let errs = |src: &str| crate::tests::asm(src).diagnostics.into_iter().map(|d| d.message).collect::<Vec<_>>();
        assert_eq!(errs(".cpu none\n.machine pc1403"), ["`.machine pc1403` needs cpu sc61860"]);
        assert_eq!(errs(".machine pc1500"), ["`.machine pc1500` needs cpu lh5801"]);
        assert_eq!(errs(".cpu lh5801\n.machine pc1600"), ["`.machine pc1600` needs cpu lh5803 or z80 or z80u"]);
        assert_eq!(errs(".machine pdp"), ["unknown machine `pdp`; known: pc1403, pc1500, pc1600"]);
        assert_eq!(errs(".cpu sc61860\n.machine pc1403\n.machine pc1403"), ["`.machine` is given twice"]);
    }
}
