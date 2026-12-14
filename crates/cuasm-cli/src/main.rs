//! `cuasm`: the command line. A file-system resolver around the library, plus argument parsing.

use std::path::Path;
use std::process::ExitCode;

use cuasm::{FileOptions, FilesError, Options, Resolver, SourceText, normalize_path};

mod disasm;

/// Why a command failed, and so its exit code: an input it cannot read or use (1, as a source with errors), or the
/// command line and everything else (2). A plain message is the second.
enum Fail {
    Input(String),
    Usage(String),
}

impl From<String> for Fail {
    fn from(e: String) -> Fail {
        Fail::Usage(e)
    }
}

impl From<&str> for Fail {
    fn from(e: &str) -> Fail {
        Fail::Usage(e.to_string())
    }
}

const USAGE: &str = "\
usage: cuasm [options] SOURCE.asm
       cuasm convert --from sc61|sdas|tasm|zasm IN.asm [-o OUT.asm]   (default output: stdout)
       cuasm disasm --cpu CPU IN.bin [--org A] [--from A] [--to B] [--names FILE]… [--data A-B]…
                    [--json [--at A,B,…]] [-o OUT.asm]                  (default output: stdout)
       cuasm include [NAME | --export DIR]    the built-in includes: list them, write one to stdout, or
                                              write all as DIR/MACHINE/include/NAME

options:
  --cpu NAME          the CPU when the source has no .cpu (none)
  --machine LIST      the machines in place of the source's .machine (pc1500,pc1500a)
  --mem LIST          the module in place of .mem (ce161; none: no module); --mem1, --mem2 likewise
  -I DIR              look for includes in DIR as well (after the including file's directory, before
                      the built-in includes: `cuasm include` lists them)
  -D NAME=VALUE       set a `NAME ?= default` constant, and NAME for .if/.ifdef; -D NAME is NAME=1
  -o FILE             the main output's file (default: SOURCE.bin, beside the source)
  -o BANK=FILE        the file of bank BANK (default: SOURCE-BANK.bin)
  --list              also write SOURCE.lst
  --sym               also write SOURCE.sym (`.SYMBOLS:` table)
  --debug             also write SOURCE.dbg.json (calcu-asm-debug)
  -Wno-cross-bank     no warning for references between banks that share addresses
  --max-errors N      stop reporting after N errors (100)
  -h, --help          this text
  -V, --version       the version
  A long option's value may also be attached: --cpu=z80, --max-errors=5.

disasm (a linear sweep; the text reassembles to the image's bytes under the same .cpu):
  --cpu CPU           sc61860, lh5801, lh5803, z80, z80u (or none: every byte .db)
  --org A             the address of the image's first byte (default 0)
  --from A, --to B    disassemble A..B only, both included (default: the whole image)
  --names FILE        names for addresses: a .sym, a .dbg.json, or a cuasm source such as an .inc (assembled
                      for its labels and constants). Repeatable. A word's name: a label first, then a
                      constant written as a word (0x0015), one without a width, one written as a byte
                      (0x15); a Z80 port's (source only): byte, no width, word, never a label. Else
                      the first one read (a .sym does not tell labels from constants).
  --data A-B          the bytes A..B (both included) are data: .db lines of 8 bytes. Repeatable.
  --json              a JSON array, one object per instruction: {addr, len, bytes, text, mnem, ops, flow,
                      target, undoc, data}
  --at A,B,…          with --json: decode only at these addresses (repeatable)
  Addresses are written as for -D: 0x4000, 16384. The text has `label:` lines, `insn ; AAAA  bytes` lines,
  and `NAME = 0x…` constants for names it uses outside the range or that fall inside an instruction.

Diagnostics go to stderr as file:line:col: error|warning|note: message.
Exit code 0: done; 1: the input has errors or cannot be read, nothing written; 2: the command line is wrong, or
a file cannot be written.";

struct FsResolver {
    include_dirs: Vec<String>,
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

impl FsResolver {
    fn find(&self, from: Option<&str>, path: &str) -> Result<String, String> {
        let candidates = cuasm::search_paths(from, path, &self.include_dirs);
        match candidates.iter().find(|c| Path::new(c).is_file()) {
            Some(c) => Ok(normalize_path(c)),
            None => Err(format!("not found (tried {})", candidates.join(", "))),
        }
    }
}

impl Resolver for FsResolver {
    fn load(&mut self, from: Option<&str>, path: &str) -> Result<SourceText, String> {
        let found = self.find(from, path)?;
        let bytes = std::fs::read(&found).map_err(|e| e.to_string())?;
        let text = String::from_utf8(bytes).map_err(|_| format!("{found} is not UTF-8 text"))?;
        Ok(SourceText { path: found, text })
    }

    fn load_binary(&mut self, from: Option<&str>, path: &str) -> Result<(String, Vec<u8>), String> {
        let found = self.find(from, path)?;
        let bytes = std::fs::read(&found).map_err(|e| e.to_string())?;
        Ok((found, bytes))
    }
}

#[derive(Default)]
struct Args {
    opts: Options,
    include_dirs: Vec<String>,
    files: FileOptions,
    source: String,
}

fn parse_args(argv: &[String]) -> Result<Option<Args>, String> {
    let mut a = Args::default();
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
        // A long option with a value takes `--flag=VALUE` as well as `--flag VALUE`.
        let (flag, attached) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (arg, None),
        };
        let long_value = |i: &mut usize| match attached {
            Some(v) => Ok(v.to_string()),
            None => value(i, flag, ""),
        };
        let slot = flag.strip_prefix("--").and_then(cuasm::machine::Slot::from_name);
        match arg {
            "-h" | "--help" => {
                println!("{}", USAGE);
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("cuasm {}", cuasm::VERSION);
                return Ok(None);
            }
            "--list" => a.files.list = true,
            "--sym" => a.files.sym = true,
            "--debug" => a.files.debug = true,
            // The plain bytes are all cuasm writes; `--raw` and `-f bin` are still accepted, as before.
            "--raw" => {}
            _ if arg.starts_with("-f") => cuasm::check_formats(&value(&mut i, "-f", &arg[2..])?)?,
            _ if arg == "--name" || arg.starts_with("--name=") => return Err(format!("{arg}: {}", cuasm::NO_LOADABLE)),
            _ if flag == "--cpu" => {
                let name = long_value(&mut i)?;
                if cuasm::cpu::by_name(&name).is_none() {
                    return Err(cuasm::cpu::unknown(&name));
                }
                a.opts.cpu = Some(name);
            }
            _ if flag == "--machine" || slot.is_some() => {
                let names = cuasm::machine::parse_names(&long_value(&mut i)?);
                let wrong = |n: &String| match slot {
                    Some(s) => cuasm::machine::check_module(s, n),
                    None => cuasm::machine::check_name(n),
                };
                if let Some(e) = names.iter().find_map(wrong) {
                    return Err(format!("{flag}: {e}"));
                }
                match slot {
                    Some(s) => a.opts.mems[s.index()] = Some(names),
                    None => a.opts.machines = Some(names),
                }
            }
            _ if flag == "--max-errors" => {
                let v = long_value(&mut i)?;
                a.opts.max_errors = v.parse().map_err(|_| format!("--max-errors: `{v}` is not a number"))?;
            }
            _ if arg.starts_with("-I") => a.include_dirs.push(value(&mut i, "-I", &arg[2..])?),
            _ if arg.starts_with("-D") => {
                let def = value(&mut i, "-D", &arg[2..])?;
                a.opts.defines.push(cuasm::parse_define(&def).map_err(|e| format!("-D {def}: {e}"))?);
            }
            _ if arg.starts_with("-o") => {
                let o = value(&mut i, "-o", &arg[2..])?;
                match o.split_once('=') {
                    Some((bank, file)) => a.files.bank_outs.push((bank.to_string(), file.to_string())),
                    None => a.files.main_out = Some(o),
                }
            }
            _ if arg.starts_with("-W") => {
                let w = value(&mut i, "-W", &arg[2..])?;
                match w.as_str() {
                    "cross-bank" => a.opts.warnings.cross_bank = true,
                    "no-cross-bank" => a.opts.warnings.cross_bank = false,
                    _ => return Err(format!("unknown warning -W{w}; known: cross-bank, no-cross-bank")),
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

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn run(argv: &[String]) -> Result<ExitCode, Fail> {
    match argv.first().map(String::as_str) {
        Some("convert") => return convert(&argv[1..]),
        Some("disasm") => return disasm::run(&argv[1..]),
        Some("include") => return include(&argv[1..]),
        _ => {}
    }
    let Some(a) = parse_args(argv)? else { return Ok(ExitCode::SUCCESS) };
    let mut resolver = FsResolver { include_dirs: a.include_dirs.clone() };
    let asm = cuasm::assemble(&a.source, &mut resolver, &a.opts);
    eprint!("{}", asm.render_diagnostics());
    if !asm.ok() {
        eprintln!("{}", cuasm::nothing_written(asm.error_count()));
        return Ok(ExitCode::FAILURE);
    }
    let cwd = std::env::current_dir().map_err(|e| format!("cannot read the working directory: {e}"))?;
    // The library decides every file (the WASM build gets the same), the CLI only writes them.
    let files = match asm.files(&a.source, &slashes(&cwd), &a.files) {
        Ok(f) => f,
        Err(FilesError::Usage(e)) => return Err(e.into()),
    };
    for f in &files.files {
        write(Path::new(&f.path), &f.bytes)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// `cuasm include [NAME | --export DIR]`: the built-in includes.
fn include(argv: &[String]) -> Result<ExitCode, Fail> {
    match argv {
        [] => {
            for b in cuasm::builtin_includes() {
                println!("{:<8} {:<22} {:>7} bytes", b.machine, b.name, b.text.len());
            }
        }
        [flag, dir] if flag == "--export" => {
            for b in cuasm::builtin_includes() {
                let folder = Path::new(dir).join(b.machine).join("include");
                std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
                write(&folder.join(b.name), b.text.as_bytes())?;
            }
        }
        [flag] if flag == "--export" => return Err("--export needs a value".into()),
        [name] if !name.starts_with('-') => match cuasm::builtin_include(name) {
            Some(s) => print!("{}", s.text),
            None => return Err(format!("{name} is no built-in include (`cuasm include` lists them)").into()),
        },
        _ => return Err("include: write `cuasm include`, `cuasm include NAME` or `cuasm include --export DIR`".into()),
    }
    Ok(ExitCode::SUCCESS)
}

/// `cuasm convert --from DIALECT IN.asm [-o OUT.asm]`
fn convert(argv: &[String]) -> Result<ExitCode, Fail> {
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
            _ if arg.starts_with('-') && arg.len() > 1 => return Err(format!("unknown option {arg}").into()),
            _ if input.is_some() => return Err("convert: one source file only".into()),
            _ => input = Some(arg.to_string()),
        }
        i += 1;
    }
    let from =
        from.ok_or_else(|| format!("convert: --from DIALECT is needed ({})", cuasm::convert::DIALECTS.join(", ")))?;
    if !cuasm::convert::DIALECTS.contains(&from.as_str()) {
        return Err(cuasm::convert::unknown(&from).into());
    }
    let input = input.ok_or("no source file given")?;
    let bytes = std::fs::read(&input).map_err(|e| Fail::Input(format!("cannot read {input}: {e}")))?;
    let text = String::from_utf8(bytes).map_err(|_| Fail::Input(format!("{input} is not UTF-8 text")))?;
    // Included files are looked up beside the source (TASM looks in the folder it runs in, the source's).
    let dir = Path::new(&input).parent().map(Path::to_path_buf).unwrap_or_default();
    let read = |name: &str| std::fs::read(dir.join(name)).ok().and_then(|b| String::from_utf8(b).ok());
    let result = cuasm::convert::convert_with(&from, &text, &read);
    // The messages' places are in source 0: the input.
    let sources = [cuasm::SourceFile::new(0, input, text)];
    match result {
        Ok(c) => {
            for w in &c.warnings {
                eprint!("{}", w.render(&sources));
            }
            match output {
                Some(o) => write(Path::new(&o), c.text.as_bytes())?,
                None => print!("{}", c.text),
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(errs) => {
            for e in &errs {
                eprint!("{}", e.render(&sources));
            }
            let n = errs.iter().filter(|e| e.span.is_some()).count();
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
        Err(Fail::Input(e)) => {
            eprintln!("cuasm: error: {e}\ncuasm: nothing written");
            ExitCode::FAILURE
        }
        Err(Fail::Usage(e)) => {
            eprintln!("cuasm: error: {e}");
            if e.contains("needs a value")
                || e.starts_with("unknown option")
                || e.starts_with("no source")
                || e.starts_with("no image")
            {
                eprintln!("{}", USAGE);
            }
            ExitCode::from(2)
        }
    }
}
