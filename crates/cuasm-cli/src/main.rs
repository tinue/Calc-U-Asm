//! `cuasm`: the command line. A file-system resolver around the library, plus argument parsing.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cuasm::{Assembly, Options, Resolver, SourceText, normalize_path, relative_path};

const USAGE: &str = "\
usage: cuasm [options] SOURCE.asm
       cuasm convert --from sc61 IN.asm [-o OUT.asm]   (sdas: M2, zasm: M3; default output: stdout)

options:
  --cpu NAME          the CPU when the source has no .cpu (none)
  -I DIR              look for includes in DIR as well (after the including file's directory)
  -D NAME=VALUE       set a `NAME ?= default` constant, and NAME for .if/.ifdef; -D NAME is NAME=1
  -o FILE             the main output's file (default: SOURCE.bin, or SOURCE.tap, beside the source)
  -o BANK=FILE        the file of bank BANK (default: SOURCE-BANK.bin)
  -f bin|load|bin,load  what to write per output: the plain bytes, the loadable file of the .machine
                      (pc1403: .tap), or both. Default: load with .machine (outputs with size= stay bin), else bin
  --raw               the same as -f bin
  --name NAME         the name in the loadable file's header (default: the source's stem, upper case)
  --list              also write SOURCE.lst
  --sym               also write SOURCE.sym (`.SYMBOLS:` table)
  --debug             also write SOURCE.dbg.json (calcu-asm-debug)
  -W size             notes where a shorter instruction would do
  -Wno-cross-bank     no warning for references between banks that share addresses
  --max-errors N      stop reporting after N errors (100)
  -h, --help          this text
  -V, --version       the version

Diagnostics go to stderr as file:line:col: error|warning|note: message. Exit code 1 on any error.";

struct FsResolver {
    include_dirs: Vec<PathBuf>,
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

impl FsResolver {
    fn find(&self, from: Option<&str>, path: &str) -> Result<String, String> {
        let p = Path::new(path);
        let mut candidates = Vec::new();
        if p.is_absolute() {
            candidates.push(p.to_path_buf());
        } else {
            match from {
                Some(f) => {
                    let dir = Path::new(f).parent().unwrap_or(Path::new(""));
                    candidates.push(dir.join(p));
                    candidates.extend(self.include_dirs.iter().map(|d| d.join(p)));
                }
                None => candidates.push(p.to_path_buf()),
            }
        }
        for c in &candidates {
            if c.is_file() {
                return Ok(normalize_path(&slashes(c)));
            }
        }
        let tried: Vec<String> = candidates.iter().map(|c| slashes(c)).collect();
        Err(format!("not found (tried {})", tried.join(", ")))
    }
}

impl Resolver for FsResolver {
    fn load(&mut self, from: Option<&str>, path: &str) -> Result<SourceText, String> {
        let found = self.find(from, path)?;
        let bytes = std::fs::read(&found).map_err(|e| e.to_string())?;
        let text = String::from_utf8(bytes).map_err(|_| format!("{found} is not UTF-8 text"))?;
        Ok(SourceText { path: found, text })
    }

    fn load_binary(&mut self, from: Option<&str>, path: &str) -> Result<Vec<u8>, String> {
        let found = self.find(from, path)?;
        std::fs::read(&found).map_err(|e| e.to_string())
    }
}

struct Args {
    opts: Options,
    include_dirs: Vec<PathBuf>,
    main_out: Option<String>,
    bank_outs: Vec<(String, String)>,
    list: bool,
    sym: bool,
    debug: bool,
    /// `-f`: (bin, load), when given.
    formats: Option<(bool, bool)>,
    name: Option<String>,
    source: String,
}

fn parse_args(argv: &[String]) -> Result<Option<Args>, String> {
    let mut a = Args {
        opts: Options::default(),
        include_dirs: Vec::new(),
        main_out: None,
        bank_outs: Vec::new(),
        list: false,
        sym: false,
        debug: false,
        formats: None,
        name: None,
        source: String::new(),
    };
    let mut source = None;
    let mut i = 0;
    // `-Xvalue` or `-X value`
    let value = |i: &mut usize, flag: &str, attached: &str| -> Result<String, String> {
        if !attached.is_empty() {
            return Ok(attached.to_string());
        }
        *i += 1;
        argv.get(*i).cloned().ok_or_else(|| format!("{flag} needs a value"))
    };
    while i < argv.len() {
        let arg = argv[i].as_str();
        match arg {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("cuasm {}", cuasm::VERSION);
                return Ok(None);
            }
            "--list" => a.list = true,
            "--sym" => a.sym = true,
            "--debug" => a.debug = true,
            "--raw" => a.formats = Some((true, false)),
            "--name" => a.name = Some(value(&mut i, "--name", "")?),
            _ if arg.starts_with("--name=") => a.name = Some(arg["--name=".len()..].to_string()),
            _ if arg.starts_with("-f") => {
                let f = value(&mut i, "-f", &arg[2..])?;
                let (mut bin, mut load) = (false, false);
                for part in f.split(',') {
                    match part.trim() {
                        "bin" => bin = true,
                        "load" => load = true,
                        p => return Err(format!("-f {f}: unknown format `{p}`; known: bin, load")),
                    }
                }
                a.formats = Some((bin, load));
            }
            "--cpu" => a.opts.cpu = Some(value(&mut i, "--cpu", "")?),
            "--max-errors" => {
                let v = value(&mut i, "--max-errors", "")?;
                a.opts.max_errors = v.parse().map_err(|_| format!("--max-errors: `{v}` is not a number"))?;
            }
            _ if arg.starts_with("--cpu=") => a.opts.cpu = Some(arg["--cpu=".len()..].to_string()),
            _ if arg.starts_with("-I") => a.include_dirs.push(PathBuf::from(value(&mut i, "-I", &arg[2..])?)),
            _ if arg.starts_with("-D") => {
                let def = value(&mut i, "-D", &arg[2..])?;
                // `-D NAME` alone is `NAME=1` (syntax §10).
                let (name, v) = def.split_once('=').unwrap_or((def.as_str(), "1"));
                let n = cuasm::parse_value(v).map_err(|e| format!("-D {def}: {e}"))?;
                a.opts.defines.push((name.trim().to_string(), n));
            }
            _ if arg.starts_with("-o") => {
                let o = value(&mut i, "-o", &arg[2..])?;
                match o.split_once('=') {
                    Some((bank, file)) => a.bank_outs.push((bank.to_string(), file.to_string())),
                    None => a.main_out = Some(o),
                }
            }
            _ if arg.starts_with("-W") => {
                let w = value(&mut i, "-W", &arg[2..])?;
                match w.as_str() {
                    "size" => a.opts.warnings.size = true,
                    "no-size" => a.opts.warnings.size = false,
                    "cross-bank" => a.opts.warnings.cross_bank = true,
                    "no-cross-bank" => a.opts.warnings.cross_bank = false,
                    _ => return Err(format!("unknown warning -W{w}; known: size, cross-bank (and no-…)")),
                }
            }
            _ if arg.starts_with('-') && arg.len() > 1 => return Err(format!("unknown option {arg}")),
            _ => {
                if source.is_some() {
                    return Err("one source file only".into());
                }
                source = Some(arg.to_string());
            }
        }
        i += 1;
    }
    a.source = source.ok_or("no source file given")?;
    Ok(Some(a))
}

/// `dir/stem` of the source, the base of every default file name.
fn base_of(source: &str) -> (PathBuf, String) {
    let p = Path::new(source);
    let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "out".into());
    (dir, stem)
}

/// Per output: its file, and whether -o named it.
fn output_files(a: &Args, asm: &Assembly) -> Result<Vec<(PathBuf, bool)>, String> {
    let (dir, _) = base_of(&a.source);
    for (bank, _) in &a.bank_outs {
        if !asm.outputs.iter().any(|o| o.bank.as_deref() == Some(bank)) {
            return Err(format!("-o {bank}=…: the source has no bank {bank} with bytes"));
        }
    }
    Ok(asm
        .outputs
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let given = match &o.bank {
                None => a.main_out.clone(),
                Some(b) => a.bank_outs.iter().find(|(n, _)| n == b).map(|(_, f)| f.clone()),
            };
            match given {
                Some(g) => (PathBuf::from(g), true),
                None => (dir.join(asm.default_file_name(i)), false),
            }
        })
        .collect())
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn run(argv: &[String]) -> Result<ExitCode, String> {
    if argv.first().map(String::as_str) == Some("convert") {
        return convert(&argv[1..]);
    }
    let Some(a) = parse_args(argv)? else { return Ok(ExitCode::SUCCESS) };
    let mut resolver = FsResolver { include_dirs: a.include_dirs.clone() };
    let asm = cuasm::assemble(&a.source, &mut resolver, &a.opts);
    eprint!("{}", asm.render_diagnostics());
    if !asm.ok() {
        let n = asm.error_count();
        eprintln!("cuasm: {n} error{}; nothing written", if n == 1 { "" } else { "s" });
        return Ok(ExitCode::FAILURE);
    }
    let paths = output_files(&a, &asm)?;
    if paths.is_empty() {
        eprintln!("cuasm: warning: the source produced no bytes; no binary written");
    }
    if a.formats.is_some_and(|(_, load)| load) && asm.machine.is_none() {
        return Err("-f load: the source has no `.machine`, so there is no loadable file to write".into());
    }
    // Everything is built before anything is written, so a refused loadable file leaves no files behind.
    let mut writes: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    // Every path in the debug info is relative to its own directory, so the emulator finds the files from it
    // alone, wherever cuasm ran.
    let side_base = match &a.main_out {
        Some(m) => {
            let (d, s) = base_of(m);
            d.join(s)
        }
        None => {
            let (d, s) = base_of(&a.source);
            d.join(s)
        }
    };
    let cwd = std::env::current_dir().map_err(|e| format!("cannot read the working directory: {e}"))?;
    let absolute = |p: &Path| normalize_path(&slashes(&cwd.join(p)));
    let debug_dir = absolute(side_base.parent().unwrap_or(Path::new("")));
    let debug_path = |p: &Path| relative_path(&absolute(p), &debug_dir);
    let mut files = Vec::new(); // the plain file per output, for the debug info
    let mut loadables = Vec::new();
    for (i, (path, given)) in paths.iter().enumerate() {
        let (mut bin, load) = a.formats.unwrap_or_else(|| {
            let load = asm.wants_loadable(i);
            (!load, load)
        });
        // The debug info names the plain file, which the emulator loads (PLAN §6.1).
        bin |= a.debug;
        let mut lf = None;
        let mut bin_path = path.clone();
        if load {
            let l = match asm.loadable(i, a.name.as_deref()) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("cuasm: error: {e}");
                    eprintln!("cuasm: 1 error; nothing written");
                    return Ok(ExitCode::FAILURE);
                }
            };
            if let Some(note) = &l.name_note {
                eprintln!("cuasm: warning: {note}");
            }
            // The loadable file always has its own extension; -o chooses the name in front of it. An -o that
            // already has that extension names the loadable file, and the plain one gets `.bin`.
            let lpath = path.with_extension(l.extension);
            if *given && lpath == *path {
                bin_path = path.with_extension("bin");
            }
            lf = Some(cuasm::LoadableFile {
                file: debug_path(&lpath),
                format: l.format.to_string(),
                header_len: l.header_len,
            });
            writes.push((lpath, l.bytes));
        }
        if bin {
            writes.push((bin_path.clone(), asm.outputs[i].bytes.clone()));
        }
        files.push(debug_path(&bin_path));
        loadables.push(lf);
    }
    for (p, data) in &writes {
        write(p, data)?;
    }
    // Side files go beside the main binary when -o names it, else beside the source.
    let side = |ext: &str| PathBuf::from(format!("{}{ext}", side_base.display()));
    if a.list {
        write(&side(".lst"), asm.listing().as_bytes())?;
    }
    if a.sym {
        write(&side(".sym"), asm.sym_file().as_bytes())?;
    }
    if a.debug {
        let sources: Vec<String> = asm.sources.iter().map(|s| debug_path(Path::new(&s.path))).collect();
        write(&side(".dbg.json"), asm.debug_json_files(&files, &loadables, &sources).as_bytes())?;
    }
    Ok(ExitCode::SUCCESS)
}

/// `cuasm convert --from DIALECT IN.asm [-o OUT.asm]`
fn convert(argv: &[String]) -> Result<ExitCode, String> {
    let (mut from, mut input, mut output) = (None, None, None);
    let mut i = 0;
    while i < argv.len() {
        let arg = argv[i].as_str();
        let mut next = |flag: &str| {
            i += 1;
            argv.get(i).cloned().ok_or_else(|| format!("{flag} needs a value"))
        };
        match arg {
            "--from" => from = Some(next("--from")?),
            "-o" => output = Some(next("-o")?),
            _ if arg.starts_with("--from=") => from = Some(arg["--from=".len()..].to_string()),
            _ if arg.starts_with('-') && arg.len() > 1 => return Err(format!("unknown option {arg}")),
            _ if input.is_some() => return Err("convert: one source file only".into()),
            _ => input = Some(arg.to_string()),
        }
        i += 1;
    }
    let from = from.ok_or("convert: --from DIALECT is needed (sc61)")?;
    let input = input.ok_or("no source file given")?;
    let bytes = std::fs::read(&input).map_err(|e| format!("cannot read {input}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{input} is not UTF-8 text"))?;
    match cuasm::convert::convert(&from, &text) {
        Ok(c) => {
            for w in &c.warnings {
                eprintln!("{input}:{}:{}: warning: {}", w.line, w.col, w.message);
            }
            match output {
                Some(o) => write(Path::new(&o), c.text.as_bytes())?,
                None => print!("{}", c.text),
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(errs) => {
            for e in &errs {
                if e.line == 0 {
                    eprintln!("cuasm: error: {}", e.message);
                } else {
                    eprintln!("{input}:{}:{}: error: {}", e.line, e.col, e.message);
                }
            }
            let n = errs.iter().filter(|e| e.line > 0).count();
            if n > 0 {
                eprintln!("cuasm: {n} line{} refused; nothing written", if n == 1 { "" } else { "s" });
            }
            Ok(ExitCode::FAILURE)
        }
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run(&argv) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("cuasm: error: {e}");
            if e.contains("needs a value") || e.starts_with("unknown option") || e.starts_with("no source") {
                eprintln!("{USAGE}");
            }
            ExitCode::from(2)
        }
    }
}
