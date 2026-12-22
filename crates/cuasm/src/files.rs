//! The files an assembly writes, as the CLI writes them: the plain binary per output, and the listing, symbols and
//! debug info beside them. The CLI writes them to disk; the WASM build returns them to the extension. Both take them
//! from here, so they cannot differ. There are no loadable files: sde adds the header the machine loads.
//!
//! Paths are strings with `/` separators. A relative path is relative to `cwd`; the debug info names every file
//! relative to its own directory, so the emulator finds them from it alone.

use crate::{Assembly, dir_of, join_path as join, normalize_path, relative_path};

/// What to write: the CLI's `-o`, `--list`, `--sym` and `--debug`.
#[derive(Clone, Debug, Default)]
pub struct FileOptions {
    /// `-o FILE`: the main output's file.
    pub main_out: Option<String>,
    /// `-o BANK=FILE`.
    pub bank_outs: Vec<(String, String)>,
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
}

/// Why no file is written.
#[derive(Clone, Debug)]
pub enum FilesError {
    /// The options do not fit the source (`-o BANK=…` for a bank it lacks).
    Usage(String),
}

/// `p` without its extension (the part after the file name's last dot, unless the name starts with it).
fn strip_extension(p: &str) -> &str {
    let name_at = p.rfind('/').map_or(0, |i| i + 1);
    match p[name_at..].rfind('.') {
        Some(i) if i > 0 => &p[..name_at + i],
        _ => p,
    }
}

impl Assembly {
    /// The files to write for the main source `source` (as given to [`crate::assemble`]), with relative paths
    /// taken from `cwd`. Call it only when [`Assembly::ok`].
    pub fn files(&self, source: &str, cwd: &str, opts: &FileOptions) -> Result<Files, FilesError> {
        let source = source.replace('\\', "/");
        let cwd = cwd.replace('\\', "/");
        for (bank, _) in &opts.bank_outs {
            if !self.outputs.iter().any(|o| o.bank.as_deref() == Some(bank)) {
                return Err(FilesError::Usage(format!("-o {bank}=…: the source has no bank {bank} with bytes")));
            }
        }
        let absolute = |p: &str| normalize_path(&join(&cwd, p));
        // Side files go beside the main binary when -o names it, else beside the source.
        let side_base = strip_extension(opts.main_out.as_deref().unwrap_or(&source)).to_string();
        let debug_dir = absolute(dir_of(&side_base));
        // A built-in include (`<cuasm>/NAME.inc`) is named as it is: it is in no directory.
        let debug_path = |p: &str| {
            if crate::is_builtin_path(p) { p.to_string() } else { relative_path(&absolute(p), &debug_dir) }
        };
        let source_dir = dir_of(&source);

        let mut out = Files::default();
        let mut plain = Vec::new(); // the file per output, for the debug info
        for (i, o) in self.outputs.iter().enumerate() {
            let given = match &o.bank {
                None => opts.main_out.as_deref(),
                Some(b) => opts.bank_outs.iter().find(|(n, _)| n == b).map(|(_, f)| f.as_str()),
            };
            let path = given.map_or_else(|| join(source_dir, &self.default_file_name(i)), str::to_string);
            plain.push(debug_path(&path));
            out.files.push(OutFile { path, bytes: o.bytes.clone() });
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
            let json = self.debug_json_files(&plain, &sources);
            out.files.push(OutFile { path: side(".dbg.json"), bytes: json.into_bytes() });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_helpers() {
        assert!(crate::is_absolute("/a") && crate::is_absolute("C:/a") && !crate::is_absolute("a/b"));
        assert_eq!((dir_of("/a/b.asm"), dir_of("b.asm"), dir_of("/b.asm")), ("/a", "", "/"));
        assert_eq!(join("/w", "src/a.asm"), "/w/src/a.asm");
        assert_eq!(join("/w", "/x/a.asm"), "/x/a.asm");
        assert_eq!(join("", "a.asm"), "a.asm");
        assert_eq!(strip_extension("dir.x/a.asm"), "dir.x/a");
        assert_eq!(strip_extension("dir.x/a"), "dir.x/a");
        assert_eq!(strip_extension(".hidden"), ".hidden");
    }

    #[test]
    fn files_as_the_cli_writes_them() {
        // `.machine` changes nothing: the plain bytes, no header.
        let src = ".cpu sc61860\n.machine pc1403\n.include \"inc/x.inc\"\n.org 0x8030\nrtn";
        let a = crate::tests::asm_with(&[("/w/p/main.asm", src), ("/w/p/inc/x.inc", "X = 1")], &Default::default());
        assert!(a.ok(), "{}", a.render_diagnostics());
        let names = |f: &Files| f.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>();

        let f = a.files("/w/p/main.asm", "/elsewhere", &FileOptions { debug: true, ..Default::default() }).unwrap();
        assert_eq!(names(&f), ["/w/p/main.bin", "/w/p/main.dbg.json"]);
        assert_eq!(f.files[0].bytes, [0x37]);
        let json = String::from_utf8(f.files[1].bytes.clone()).unwrap();
        assert!(json.contains(r#""path": "inc/x.inc""#) && json.contains(r#""file": "main.bin""#), "{json}");
        assert!(!json.contains("loadable"), "{json}");

        // A relative -o is taken from cwd; the debug info's paths are relative to its own directory.
        let opts = FileOptions { main_out: Some("out/x".into()), debug: true, ..Default::default() };
        let f = a.files("/w/p/main.asm", "/w", &opts).unwrap();
        // windows: ok, these paths have / everywhere
        assert_eq!(names(&f), ["out/x", "out/x.dbg.json"]);
        let json = String::from_utf8(f.files[1].bytes.clone()).unwrap();
        assert!(json.contains(r#""path": "../p/main.asm""#) && json.contains(r#""file": "x""#), "{json}");

        let opts = FileOptions { bank_outs: vec![("B".into(), "b.bin".into())], ..Default::default() };
        assert!(matches!(a.files("/w/p/main.asm", "/w", &opts), Err(FilesError::Usage(_))));
    }
}
