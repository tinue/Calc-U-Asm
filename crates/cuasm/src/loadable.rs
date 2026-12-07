//! Loadable files (PLAN §6.1): an output wrapped in the header the machine loads, built by sharpdx.
//!
//! - `.machine pc1403`: a `CSAVE M` tape image (`X.tap`), which carries a name (7 characters) and the start
//!   address, and no run address.
//! - `.machine pc1500`, and `pc1600` with `.cpu lh5803`: the CE-158 file (`X.ce158.bin`), a 27-byte header (name of
//!   16 characters, start, length, run address from `.entry` or `0xFFFF`) in front of the unchanged bytes.
//! - `pc1600` with `.cpu z80` follows in M3.

use crate::{Assembly, Diagnostic, Output, machine};

/// The loadable file of one output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loadable {
    pub bytes: Vec<u8>,
    /// The file name's extension, without the dot: `tap`, `ce158.bin` (the machine registry's).
    pub extension: &'static str,
    /// The format's name in the debug info: `pc1403-tap`, `ce158`.
    pub format: &'static str,
    /// The length of a header in front of the unchanged payload, or None when the payload is not kept whole
    /// (the tape interleaves checksums).
    pub header_len: Option<usize>,
    /// The name written into the file.
    pub name: String,
    /// Set when the name had to be shortened or changed.
    pub name_warning: Option<Diagnostic>,
}

impl Assembly {
    /// The loadable file of `output` for the source's `.machine`. `name` is the name for the header (default:
    /// the source's stem); it is written in upper case and cut to the format's length.
    /// The run address (`.entry`) goes into the only output, or else into the output that holds it.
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
        match row.and_then(|r| Some((r.extension, r.build?))) {
            Some((extension, build)) => {
                let holds = |a: u32| a >= o.start && ((a - o.start) as usize) < o.bytes.len();
                let run = self.entry.map(|(a, _)| a).filter(|&a| self.outputs.len() == 1 || holds(a));
                let l = build(o, &wanted, run).map_err(|e| Diagnostic::error(o.origin, e))?;
                Ok(Loadable { extension, ..l })
            }
            None => Err(Diagnostic::error(o.origin, format!("no loadable file for machine {m} yet"))),
        }
    }
}

/// `.machine pc1403`: a `CSAVE M` tape image.
pub(crate) fn pc1403_tape(o: &Output, wanted: &str, _run: Option<u32>) -> Result<Loadable, String> {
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

/// `.machine pc1500` (and the PC-1600's LH5803): the CE-158 file, header and the bytes.
pub(crate) fn ce158(o: &Output, wanted: &str, run: Option<u32>) -> Result<Loadable, String> {
    use sharpdx::header::{BuildHeader, FileType, build_header};
    const HEADER_LEN: usize = 27;
    const NAME_LEN: usize = 16;
    let len = o.bytes.len();
    // The assembler makes no empty output and refuses bytes past FFFF; these guard the header's 16-bit fields.
    if len == 0 {
        return Err("the output is empty: a CE-158 file needs at least one byte".into());
    }
    if o.start as usize + len > 0x10000 {
        return Err(format!(
            "the output runs from {:04X} to {:X}, past FFFF: a CE-158 file has 16-bit addresses",
            o.start,
            o.start as usize + len - 1
        ));
    }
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
        run_addr: run.unwrap_or(0xFFFF),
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

#[cfg(test)]
mod tests {
    use crate::Options;
    use crate::tests::asm_with;

    fn asm(src: &str, path: &str) -> crate::Assembly {
        let a = asm_with(&[(path, src)], &Options::default());
        assert!(a.ok(), "{}", a.render_diagnostics());
        a
    }

    /// The proof of PLAN §6.1: sharpdx's tape reader gives back the name, the start and the payload.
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

    /// The proof of PLAN §6.1 for the CE-158 file: sharpdx's header reader gives back name, start, run and payload.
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

    #[test]
    fn entry_checks() {
        let diags = |src: &str| {
            crate::tests::asm(src).diagnostics.into_iter().map(|d| (d.severity, d.message)).collect::<Vec<_>>()
        };
        let err = |m: &str| vec![(crate::Severity::Error, m.to_string())];
        assert_eq!(
            diags(".cpu sc61860\n.machine pc1403\n.entry 0x8000\n.org 0x8000\nrtn"),
            err("`.entry`: a .machine pc1403 file has no run address")
        );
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

    #[test]
    fn machine_checks() {
        let errs = |src: &str| crate::tests::asm(src).diagnostics.into_iter().map(|d| d.message).collect::<Vec<_>>();
        assert_eq!(errs(".cpu none\n.machine pc1403"), ["`.machine pc1403` needs cpu sc61860"]);
        assert_eq!(errs(".machine pc1500"), ["`.machine pc1500` needs cpu lh5801"]);
        assert_eq!(errs(".cpu lh5801\n.machine pc1600"), ["`.machine pc1600` needs cpu lh5803 or z80 (milestone M3)"]);
        assert_eq!(errs(".machine pdp"), ["unknown machine `pdp`; known: pc1403, pc1500, pc1600"]);
        assert_eq!(errs(".cpu sc61860\n.machine pc1403\n.machine pc1403"), ["`.machine` is given twice"]);
    }
}
