//! Loadable files (PLAN §6.1): an output wrapped in the header the machine loads, built by sharpdx.
//!
//! Only `.machine pc1403` so far: a `CSAVE M` tape image (`X.tap`), which carries a name (7 characters) and the
//! start address, and no run address. `pc1500` and `pc1600` follow with their CPUs (M2, M3).

use crate::Assembly;

/// The loadable file of one output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loadable {
    pub bytes: Vec<u8>,
    /// The file name's extension, without the dot: `tap`.
    pub extension: &'static str,
    /// The format's name in the debug info: `pc1403-tap`.
    pub format: &'static str,
    /// The length of a header in front of the unchanged payload, or None when the payload is not kept whole
    /// (the tape interleaves checksums).
    pub header_len: Option<usize>,
    /// The name written into the file.
    pub name: String,
    /// Set when the name had to be shortened or changed, for a warning.
    pub name_note: Option<String>,
}

impl Assembly {
    /// Whether `output` gets a loadable file by default: there is a `.machine`, and the output is not a ROM
    /// image (`size=`), which stays a raw `.bin` unless asked otherwise.
    pub fn wants_loadable(&self, output: usize) -> bool {
        self.machine.is_some() && !self.outputs[output].sized
    }

    /// The loadable file of `output` for the source's `.machine`. `name` is the name for the header (default:
    /// the source's stem); it is written in upper case and cut to the format's length.
    pub fn loadable(&self, output: usize, name: Option<&str>) -> Result<Loadable, String> {
        let o = self.outputs.get(output).ok_or_else(|| format!("there is no output {output}"))?;
        let wanted = name.map(str::to_string).unwrap_or_else(|| self.stem());
        match self.machine.as_deref() {
            Some("pc1403") => {
                let header_name = sharpdx::pc1403::tape_name(Some(&wanted));
                let bytes = sharpdx::pc1403::machine_tape(&o.bytes, Some(&header_name), o.start, None)
                    .map_err(|e| format!("cannot write the PC-1403 tape: {e}"))?;
                let name_note = (header_name != wanted.to_uppercase())
                    .then(|| format!("the tape name is `{header_name}`: a PC-1403 tape name has at most 7 characters"));
                Ok(Loadable {
                    bytes,
                    extension: "tap",
                    format: "pc1403-tap",
                    header_len: None,
                    name: header_name,
                    name_note,
                })
            }
            Some(m) => Err(format!("no loadable file for machine {m} yet")),
            None => Err("no `.machine`: there is no loadable file to write; write the plain .bin".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{MemResolver, Options, assemble};

    fn asm(src: &str, path: &str) -> crate::Assembly {
        let mut r = MemResolver::new();
        r.add(path, src.as_bytes());
        let a = assemble(path, &mut r, &Options::default());
        assert!(a.ok(), "{}", a.render_diagnostics());
        a
    }

    /// The proof of PLAN §6.1: sharpdx's tape reader gives back the name, the start and the payload.
    #[test]
    fn pc1403_tape_round_trip() {
        let a = asm(".cpu sc61860\n.machine pc1403\n.org 0x8030\nSTART: lia 0x41\njrnz START\nrtn", "count.asm");
        assert!(a.wants_loadable(0));
        let l = a.loadable(0, None).unwrap();
        assert_eq!((l.extension, l.format, l.name.as_str(), l.name_note.clone()), ("tap", "pc1403-tap", "COUNT", None));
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
            l.name_note.as_deref(),
            Some("the tape name is `A_LONG_`: a PC-1403 tape name has at most 7 characters")
        );
        assert_eq!(a.loadable(0, Some("hi")).unwrap().name, "HI");
        assert!(a.loadable(0, Some("é")).unwrap_err().starts_with("cannot write the PC-1403 tape: name \"É\""));

        let plain = asm(".cpu sc61860\n.org 0x8000\nrtn", "p.asm");
        assert!(!plain.wants_loadable(0));
        assert_eq!(
            plain.loadable(0, None).unwrap_err(),
            "no `.machine`: there is no loadable file to write; write the plain .bin"
        );
        // A ROM image (size=) stays raw by default, but can still be wrapped.
        let rom = asm(".cpu sc61860\n.machine pc1403\n.bank R, base=0x4000, size=4\nrtn", "r.asm");
        assert!(!rom.wants_loadable(0));
        assert!(rom.loadable(0, None).is_ok());
    }

    #[test]
    fn machine_checks() {
        let errs = |src: &str| {
            let mut r = MemResolver::new();
            r.add("m.asm", src.as_bytes());
            let a = assemble("m.asm", &mut r, &Options::default());
            a.diagnostics.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        };
        assert_eq!(errs(".cpu none\n.machine pc1403"), ["`.machine pc1403` needs cpu sc61860"]);
        assert_eq!(errs(".machine pc1500"), ["`.machine pc1500` is not available yet (milestone M2)"]);
        assert_eq!(errs(".machine pdp"), ["unknown machine `pdp`; known: pc1403"]);
        assert_eq!(errs(".cpu sc61860\n.machine pc1403\n.machine pc1403"), ["`.machine` is given twice"]);
    }
}
