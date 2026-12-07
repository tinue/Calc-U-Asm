//! The files an assembly writes, as the CLI writes them: the plain binary or the loadable file per output, and the
//! listing, symbols and debug info beside them. The CLI writes them to disk; the WASM build returns them to the
//! extension. Both take them from here, so they cannot differ (PLAN §11, M1c).
//!
//! Paths are strings with `/` separators. A relative path is relative to `cwd`; the debug info names every file
//! relative to its own directory, so the emulator finds them from it alone.

use crate::{Assembly, Diagnostic, LoadableFile, normalize_path, relative_path};

/// What to write: the CLI's `-o`, `-f`, `--name`, `--list`, `--sym` and `--debug`.
#[derive(Clone, Debug, Default)]
pub struct FileOptions {
    /// `-o FILE`: the main output's file.
    pub main_out: Option<String>,
    /// `-o BANK=FILE`.
    pub bank_outs: Vec<(String, String)>,
    /// `-f`: (bin, load). None: load with a `.machine` (outputs with `size=` stay bin), else bin.
    pub formats: Option<(bool, bool)>,
    /// `--name`: the name in the loadable file's header.
    pub name: Option<String>,
    pub list: bool,
    pub sym: bool,
    pub debug: bool,
}

/// One file to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutFile {
    /// Absolute when `cwd` is, else relative to the working directory.
    pub path: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct Files {
    pub files: Vec<OutFile>,
    /// Warnings about the files (a shortened tape name).
    pub warnings: Vec<Diagnostic>,
}

/// Why no file is written.
#[derive(Clone, Debug)]
pub enum FilesError {
    /// The options do not fit the source (`-o BANK=…` for a bank it lacks, `-f load` without `.machine`).
    Usage(String),
    /// A loadable file cannot be built; the diagnostic points into the source.
    Diagnostic(Diagnostic),
}

/// A loadable file, built.
struct Built {
    bytes: Vec<u8>,
    extension: &'static str,
    format: &'static str,
    header_len: Option<usize>,
}

/// Whether `p` is absolute: `/x`, or a Windows `C:/x`.
fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/') || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/')
}

/// The directory part of `p` (empty for a bare name).
fn dir_of(p: &str) -> &str {
    p.rfind('/').map_or("", |i| if i == 0 { "/" } else { &p[..i] })
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || is_absolute(name) { name.to_string() } else { format!("{}/{name}", dir.trim_end_matches('/')) }
}

/// `p` without its extension (the part after the file name's last dot, unless the name starts with it).
fn strip_extension(p: &str) -> &str {
    let name_at = p.rfind('/').map_or(0, |i| i + 1);
    match p[name_at..].rfind('.') {
        Some(i) if i > 0 => &p[..name_at + i],
        _ => p,
    }
}

fn with_extension(p: &str, ext: &str) -> String {
    format!("{}.{ext}", strip_extension(p))
}

impl Assembly {
    /// The files to write for the main source `source` (as given to [`crate::assemble`]), with relative paths
    /// taken from `cwd`. Everything is built before anything is returned, so a refused loadable file means no
    /// file at all. Call it only when [`Assembly::ok`].
    pub fn files(&self, source: &str, cwd: &str, opts: &FileOptions) -> Result<Files, FilesError> {
        let source = source.replace('\\', "/");
        let cwd = cwd.replace('\\', "/");
        for (bank, _) in &opts.bank_outs {
            if !self.outputs.iter().any(|o| o.bank.as_deref() == Some(bank)) {
                return Err(FilesError::Usage(format!("-o {bank}=…: the source has no bank {bank} with bytes")));
            }
        }
        if opts.formats.is_some_and(|(_, load)| load) && self.machine.is_none() {
            return Err(FilesError::Usage(
                "-f load: the source has no `.machine`, so there is no loadable file to write".into(),
            ));
        }
        let absolute = |p: &str| normalize_path(&join(&cwd, p));
        // Side files go beside the main binary when -o names it, else beside the source.
        let side_base = strip_extension(opts.main_out.as_deref().unwrap_or(&source)).to_string();
        let debug_dir = absolute(dir_of(&side_base));
        let debug_path = |p: &str| relative_path(&absolute(p), &debug_dir);
        let source_dir = dir_of(&source);

        let mut out = Files::default();
        let mut plain = Vec::new(); // the plain file per output, for the debug info
        let mut loadables = Vec::new();
        for (i, o) in self.outputs.iter().enumerate() {
            let given = match &o.bank {
                None => opts.main_out.clone(),
                Some(b) => opts.bank_outs.iter().find(|(n, _)| n == b).map(|(_, f)| f.clone()),
            };
            let path = given.clone().unwrap_or_else(|| join(source_dir, &self.default_file_name(i)));
            let (mut bin, load) = opts.formats.unwrap_or_else(|| {
                let load = self.wants_loadable(i);
                (!load, load)
            });
            // The debug info names the plain file, which the emulator loads (PLAN §6.1).
            bin |= opts.debug;
            let mut lf = None;
            let mut bin_path = path.clone();
            if load {
                let l = self.loadable_file(i, opts.name.as_deref(), &mut out.warnings)?;
                // The loadable file always has its own extension; -o chooses the name in front of it. An -o that
                // already has that extension names the loadable file, and the plain one gets `.bin`.
                let lpath = with_extension(&path, l.extension);
                if given.is_some() && lpath == path {
                    bin_path = with_extension(&path, "bin");
                }
                let format = l.format.to_string();
                lf = Some(LoadableFile { file: debug_path(&lpath), format, header_len: l.header_len });
                out.files.push(OutFile { path: lpath, bytes: l.bytes });
            }
            if bin {
                out.files.push(OutFile { path: bin_path.clone(), bytes: o.bytes.clone() });
            }
            plain.push(debug_path(&bin_path));
            loadables.push(lf);
        }
        let side = |ext: &str| format!("{side_base}{ext}");
        if opts.list {
            out.files.push(OutFile { path: side(".lst"), bytes: self.listing().into_bytes() });
        }
        if opts.sym {
            out.files.push(OutFile { path: side(".sym"), bytes: self.sym_file().into_bytes() });
        }
        if opts.debug {
            let sources: Vec<String> = self.sources.iter().map(|s| debug_path(&s.path)).collect();
            let json = self.debug_json_files(&plain, &loadables, &sources);
            out.files.push(OutFile { path: side(".dbg.json"), bytes: json.into_bytes() });
        }
        Ok(out)
    }

    #[cfg(feature = "loadable")]
    fn loadable_file(
        &self,
        output: usize,
        name: Option<&str>,
        warnings: &mut Vec<Diagnostic>,
    ) -> Result<Built, FilesError> {
        let l = self.loadable(output, name).map_err(FilesError::Diagnostic)?;
        warnings.extend(l.name_warning);
        Ok(Built { bytes: l.bytes, extension: l.extension, format: l.format, header_len: l.header_len })
    }

    #[cfg(not(feature = "loadable"))]
    fn loadable_file(
        &self,
        output: usize,
        _name: Option<&str>,
        _warnings: &mut Vec<Diagnostic>,
    ) -> Result<Built, FilesError> {
        let msg = "this cuasm is built without loadable files; write the plain .bin (-f bin)";
        Err(FilesError::Diagnostic(Diagnostic::error(self.outputs[output].origin, msg)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_helpers() {
        assert!(is_absolute("/a") && is_absolute("C:/a") && !is_absolute("a/b") && !is_absolute("C:a"));
        assert_eq!((dir_of("/a/b.asm"), dir_of("b.asm"), dir_of("/b.asm")), ("/a", "", "/"));
        assert_eq!(join("/w", "src/a.asm"), "/w/src/a.asm");
        assert_eq!(join("/w", "/x/a.asm"), "/x/a.asm");
        assert_eq!(join("", "a.asm"), "a.asm");
        assert_eq!(with_extension("dir.x/a.asm", "tap"), "dir.x/a.tap");
        assert_eq!(with_extension("dir.x/a", "bin"), "dir.x/a.bin");
        assert_eq!(with_extension(".hidden", "bin"), ".hidden.bin");
    }

    #[cfg(feature = "loadable")]
    #[test]
    fn files_as_the_cli_writes_them() {
        let src = ".cpu sc61860\n.machine pc1403\n.include \"inc/x.inc\"\n.org 0x8030\nrtn";
        let a = crate::tests::asm_with(&[("/w/p/main.asm", src), ("/w/p/inc/x.inc", "X = 1")], &Default::default());
        assert!(a.ok(), "{}", a.render_diagnostics());
        let names = |f: &Files| f.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>();

        let f = a.files("/w/p/main.asm", "/elsewhere", &FileOptions { debug: true, ..Default::default() }).unwrap();
        assert_eq!(names(&f), ["/w/p/main.tap", "/w/p/main.bin", "/w/p/main.dbg.json"]);
        let json = String::from_utf8(f.files[2].bytes.clone()).unwrap();
        assert!(json.contains(r#""path": "inc/x.inc""#) && json.contains(r#""file": "main.tap""#), "{json}");

        // A relative -o is taken from cwd; the debug info's paths are relative to its own directory.
        let opts = FileOptions {
            main_out: Some("out/x".into()),
            formats: Some((true, false)),
            debug: true,
            ..Default::default()
        };
        let f = a.files("/w/p/main.asm", "/w", &opts).unwrap();
        assert_eq!(names(&f), ["out/x", "out/x.dbg.json"]);
        let json = String::from_utf8(f.files[1].bytes.clone()).unwrap();
        assert!(json.contains(r#""path": "../p/main.asm""#) && json.contains(r#""file": "x""#), "{json}");

        let opts = FileOptions { bank_outs: vec![("B".into(), "b.bin".into())], ..Default::default() };
        assert!(matches!(a.files("/w/p/main.asm", "/w", &opts), Err(FilesError::Usage(_))));
        let opts = FileOptions { name: Some("é".into()), ..Default::default() };
        assert!(matches!(a.files("/w/p/main.asm", "/w", &opts), Err(FilesError::Diagnostic(_))));
    }
}
