//! cuasm: one assembler for the Calc-U-SDK.
//!
//! The library never touches the disk: sources come through a [`Resolver`], results come back as an
//! [`Assembly`] (bytes per output, symbols, a line map, diagnostics) that can be written as a binary, a
//! listing, a `.SYMBOLS:` file or `calcu-asm-debug` JSON. [`convert`] turns other assemblers' sources into this
//! syntax; [`disasm`] decodes machine code back into it, so that it reassembles to the same bytes. The syntax is in
//! `docs/syntax.md` (the disassembler's rules in its §12).

mod asm;
mod builtin;
pub mod convert;
pub mod cpu;
mod diag;
pub mod disasm;
mod expr;
mod files;
mod json;
mod lexer;
mod listing;
pub mod machine;
mod md5;
mod parser;
#[cfg(feature = "request")]
pub mod request;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

pub use builtin::{BUILTIN_DIR, BuiltinInclude, builtin_include, builtin_includes, is_builtin_path};
pub use diag::{Diagnostic, Note, Severity, SourceId, Span};
pub use disasm::{Flow, Insn, Names, Need, NoNames, decode, render};
pub use expr::{BinOp, Expr, ExprKind, Func, Operand, UnOp};
pub use files::{FileOptions, Files, FilesError, OutFile};
pub use json::str as json_str;
/// The MD5 of `data` as 32 lower-case hex digits (the debug info's and the ROM sources' form).
pub use md5::hex as md5_hex;
pub use parser::DIRECTIVES;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Highest address + 1 of every CPU so far (all are 16-bit).
pub const ADDRESS_LIMIT: u32 = 0x1_0000;

/// A source as the resolver delivers it. `path` names it in diagnostics, the listing and the debug info,
/// and identifies it: a file included twice by the same path is read once.
#[derive(Clone, Debug)]
pub struct SourceText {
    pub path: String,
    pub text: String,
}

/// The virtual file system: the library itself never touches the disk. An `.include` that the resolver cannot
/// load takes the built-in file of that name ([`builtin_include`]); a resolver need not offer them.
pub trait Resolver {
    /// `from` is the path of the including file (None for the main source).
    fn load(&mut self, from: Option<&str>, path: &str) -> Result<SourceText, String>;
    /// The path found (as [`SourceText::path`] names a source) and the bytes.
    fn load_binary(&mut self, from: Option<&str>, path: &str) -> Result<(String, Vec<u8>), String>;
}

/// Files held in memory, looked up relative to the including file's directory first, then as given, then among
/// the built-in includes ([`builtin_include`]).
#[derive(Default, Clone, Debug)]
pub struct MemResolver {
    pub files: HashMap<String, Vec<u8>>,
}

impl MemResolver {
    pub fn new() -> MemResolver {
        MemResolver::default()
    }

    pub fn add(&mut self, path: &str, content: impl Into<Vec<u8>>) -> &mut Self {
        self.files.insert(path.to_string(), content.into());
        self
    }

    fn find(&self, from: Option<&str>, path: &str) -> Result<(String, &Vec<u8>), String> {
        let mut candidates = Vec::new();
        if let Some(from) = from
            && let Some(dir) = from.rfind('/').map(|i| &from[..i])
        {
            candidates.push(normalize_path(&format!("{dir}/{path}")));
        }
        candidates.push(normalize_path(path));
        for c in candidates {
            if let Some(v) = self.files.get(&c) {
                return Ok((c, v));
            }
        }
        Err(format!("file not found: {path}"))
    }
}

impl Resolver for MemResolver {
    fn load(&mut self, from: Option<&str>, path: &str) -> Result<SourceText, String> {
        let (p, bytes) = self.find(from, path)?;
        let text = String::from_utf8(bytes.clone()).map_err(|_| format!("{path} is not UTF-8 text"))?;
        Ok(SourceText { path: p, text })
    }

    fn load_binary(&mut self, from: Option<&str>, path: &str) -> Result<(String, Vec<u8>), String> {
        let (p, bytes) = self.find(from, path)?;
        Ok((p, bytes.clone()))
    }
}

/// Whether the `/`-separated `p` is absolute: `/x`, or a Windows `C:/x`.
pub(crate) fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/') || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/')
}

/// `name` taken from the directory `dir` (`/` separators): `name` itself when absolute or when `dir` is empty.
pub fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() || is_absolute(name) { name.to_string() } else { format!("{}/{name}", dir.trim_end_matches('/')) }
}

/// The directory part of the `/`-separated `p` (empty for a bare name, `/` for a file at the root).
pub fn dir_of(p: &str) -> &str {
    p.rfind('/').map_or("", |i| if i == 0 { "/" } else { &p[..i] })
}

/// Where a file-system resolver looks for `path`, in order (the CLI's and the WASM build's search): as given when
/// absolute or for the main source (`from` None), else beside the including file, then in each `-I` directory.
/// When none holds it, an `.include` takes the built-in file of that name ([`builtin_include`]).
/// Paths use `/`; a relative one is relative to the working directory.
pub fn search_paths(from: Option<&str>, path: &str, include_dirs: &[String]) -> Vec<String> {
    let path = path.replace('\\', "/");
    match from {
        Some(f) if !is_absolute(&path) => std::iter::once(join_path(dir_of(&f.replace('\\', "/")), &path))
            .chain(include_dirs.iter().map(|d| join_path(&d.replace('\\', "/"), &path)))
            .collect(),
        _ => vec![path],
    }
}

/// Removes `.` segments and folds `dir/..` with `/` separators; keeps leading `..`.
pub fn normalize_path(p: &str) -> String {
    let absolute = p.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            _ => parts.push(seg),
        }
    }
    let joined = parts.join("/");
    if absolute { format!("/{joined}") } else { joined }
}

/// `path` written relative to the directory `dir`. Both are `/`-separated and absolute, or both relative to the
/// same directory with no leading `..` in `dir`; `path` is returned as it is when they share no root.
pub fn relative_path(path: &str, dir: &str) -> String {
    let (path, dir) = (normalize_path(path), normalize_path(dir));
    if path.starts_with('/') != dir.starts_with('/') {
        return path;
    }
    let p: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let d: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let common = p.iter().zip(&d).take_while(|(a, b)| a == b).count();
    let mut out: Vec<&str> = vec![".."; d.len() - common];
    out.extend(&p[common..]);
    out.join("/")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Warnings {
    /// "`call X` could be `cal`" and the like (`-W size`). Off by default.
    pub size: bool,
    /// Code in one bank naming a label of another bank with an overlapping range (`-Wno-cross-bank`). On by default.
    pub cross_bank: bool,
}

impl Default for Warnings {
    fn default() -> Warnings {
        Warnings { size: false, cross_bank: true }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// The CPU when the source has no `.cpu`; when it has one, both must agree.
    pub cpu: Option<String>,
    /// `-D NAME=value`, for `NAME ?= default` constants and for conditions.
    pub defines: Vec<(String, i64)>,
    pub max_errors: usize,
    pub warnings: Warnings,
    /// `--machine`: the machines in place of every `.machine` of the source (a preset or a build naming the
    /// setting); lower case.
    pub machines: Option<Vec<String>>,
    /// `--mem`, `--mem1`, `--mem2` (by [`machine::Slot::index`]): the modules in place of that slot's directives;
    /// empty: no module.
    pub mems: [Option<Vec<String>>; 3],
}

impl Default for Options {
    fn default() -> Options {
        Options {
            cpu: None,
            defines: Vec::new(),
            max_errors: 100,
            warnings: Warnings::default(),
            machines: None,
            mems: Default::default(),
        }
    }
}

/// One binary image: an output of its own address space (the main one, or a `.bank`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// None for the main output, else the `.bank` name.
    pub bank: Option<String>,
    /// The `number=` of the bank, which `bank(label)` gives.
    pub number: Option<i64>,
    /// Address of the first byte.
    pub start: u32,
    pub bytes: Vec<u8>,
    pub fill: u8,
    /// The output has a `size=` (a ROM image).
    pub sized: bool,
    /// The statement that places the output: its first `.org`, else its `.bank`.
    pub origin: Option<Span>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Label,
    Local,
    Const,
}

impl SymbolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SymbolKind::Label => "label",
            SymbolKind::Local => "local",
            SymbolKind::Const => "const",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// The full name (`COPY.loop` for a local).
    pub name: String,
    pub value: i64,
    /// The bank number: a constant's `@ n`, or a label's `.bank …, number=n`.
    pub bank: Option<i64>,
    /// For labels: the output it was placed in (index into [`Assembly::outputs`]).
    pub output: Option<usize>,
    pub kind: SymbolKind,
    pub defined_at: Span,
}

/// A macro (syntax §11), for the editor: its parameters and the local labels of its body, each where it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroInfo {
    pub name: String,
    /// The name on the `.macro` line.
    pub defined_at: Span,
    pub params: Vec<(String, Span)>,
    /// The body's `.x:` labels: every expansion has its own (`NAME#N.x`), defined here.
    pub locals: Vec<(String, Span)>,
}

/// What a name in the source stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Index into [`Assembly::symbols`].
    Symbol(usize),
    /// Index into [`Assembly::macros`].
    Macro(usize),
    /// A parameter, used in its macro's body: the macro and the parameter's index.
    Param(usize, usize),
    /// A local label of a macro body, used in that body: the macro and the index into its `locals`.
    MacroLocal(usize, usize),
}

/// A use of a name, where it is written in a source file: in a statement, in a macro call's arguments, or in a
/// macro body (for every expansion at once). Definitions are not uses; names on lines not assembled have none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
    pub span: Span,
    pub target: Target,
}

/// An `.include` or `.incbin`: its file name in the source, and the file the resolver found for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Include {
    pub span: Span,
    pub path: String,
    pub binary: bool,
}

/// One source line that produced bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRecord {
    pub output: usize,
    /// Where the bytes are in the output's address space.
    pub load: u32,
    /// The address the code was assembled for (differs from `load` inside `.phase`).
    pub run: u32,
    pub len: u32,
    /// The statement: its line and the column of its mnemonic or directive.
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phase {
    pub output: usize,
    pub load: u32,
    pub run: u32,
    pub size: u32,
}

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub id: SourceId,
    pub path: String,
    pub text: String,
    pub md5: String,
}

impl SourceFile {
    pub fn new(id: SourceId, path: String, text: String) -> SourceFile {
        SourceFile { id, md5: md5::hex(text.as_bytes()), path, text }
    }
}

/// The listing's view of one source line.
#[derive(Clone, Debug, Default)]
pub(crate) struct Row {
    pub src: SourceId,
    pub line: u32,
    /// A line printed before this one (`; ---- X.inc (included at line 3)`).
    pub marker: Option<String>,
    /// Output, load and run address, when the line has an address worth showing.
    pub addr: Option<(usize, u32, u32)>,
    /// The address only marks the output (a `.bank` line); the listing does not print it.
    pub hide_addr: bool,
    pub bytes: Vec<u8>,
    /// A `.ds` line, in place of `bytes`: its fill byte and count.
    pub fill: Option<(u8, u32)>,
    /// A constant's value.
    pub value: Option<i64>,
    /// A condition's value, when it was evaluated.
    pub cond: Option<bool>,
    /// A line of a branch not taken (syntax §10).
    pub skipped: bool,
    /// A line of a macro expansion: its text after substitution and its nesting level (1 for a call in the source).
    /// `src` and `line` are then those of the call in the source.
    pub expansion: Option<(String, u32)>,
}

/// A `.breakpoint` address: its value, `bank()` of its symbol when it names one with a bank, and where it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    pub addr: u32,
    pub bank: Option<i64>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Assembly {
    pub cpu: Option<String>,
    /// The `.machine` names, in source order: metadata for the tools that load the program (sde chooses the form
    /// the machine loads by them; an emulator can check its model against them).
    pub machines: Vec<String>,
    /// The `.mem`, `.mem1` and `.mem2` modules (by [`machine::Slot::index`]), in source order: metadata only.
    pub mems: [Vec<String>; 3],
    /// `.entry`: the run address, and the directive. Metadata only, for tools such as sde (the run address of the
    /// header it adds; with `.machine pc1403`, whose tape has none, the address of its CALL hint).
    pub entry: Option<(u32, Span)>,
    /// `bank()` of the `.entry` symbol, when `.entry` names a symbol with a bank (the PC-1600 file's run bank).
    pub entry_bank: Option<i64>,
    /// `.usage`: how to start the program, one line per directive in source order, its values filled in; and each
    /// directive. Metadata only: no output holds it (for tools such as sde, which show it after loading).
    pub usage: Vec<(String, Span)>,
    /// `.breakpoint`: where a debugger stops once, in source order. Metadata only: no output holds it.
    pub breakpoints: Vec<Breakpoint>,
    pub outputs: Vec<Output>,
    pub symbols: Vec<Symbol>,
    pub lines: Vec<LineRecord>,
    pub phases: Vec<Phase>,
    pub sources: Vec<SourceFile>,
    pub diagnostics: Vec<Diagnostic>,
    /// For the editor (go to definition, references, hover): the macros, every use of a name in source order, and
    /// every include's file.
    pub macros: Vec<MacroInfo>,
    pub references: Vec<Reference>,
    pub includes: Vec<Include>,
    pub(crate) rows: Vec<Row>,
}

/// Assembles the source `main`, read through `resolver`.
pub fn assemble(main: &str, resolver: &mut dyn Resolver, opts: &Options) -> Assembly {
    asm::assemble(main, resolver, opts)
}

/// Parses a `-D` value: any constant expression (`0x7C01`, `-3`, `1 << 4`).
pub fn parse_value(text: &str) -> Result<i64, String> {
    let e = parser::parse_expr_text(text)?;
    asm::eval_constant(&e)
}

/// Parses a `-D` definition: `NAME=VALUE`, or `NAME` alone for `NAME=1` (syntax §10).
pub fn parse_define(text: &str) -> Result<(String, i64), String> {
    let (name, v) = text.split_once('=').unwrap_or((text, "1"));
    Ok((name.trim().to_string(), parse_value(v)?))
}

/// Checks a `-f` value. cuasm writes the plain bytes only, so `bin` is the one format; it is still accepted, as
/// it was before cuasm stopped writing loadable files. `load` names who writes those now.
pub fn check_formats(text: &str) -> Result<(), String> {
    for p in text.split(',').map(str::trim) {
        match p {
            "bin" => {}
            "load" => return Err(format!("-f {text}: {NO_LOADABLE}")),
            _ => return Err(format!("-f {text}: unknown format `{p}`; known: bin")),
        }
    }
    Ok(())
}

/// Why `-f load` and `--name` are refused.
pub const NO_LOADABLE: &str = "cuasm writes no loadable files (no header, no tape); sde adds the header \
     the machine loads: `sde put X.asm`, or `sde convert -d MACHINE --start-address A X.bin`";

/// The line that ends a run with errors (without the newline).
pub fn nothing_written(errors: usize) -> String {
    format!("cuasm: {errors} error{}; nothing written", if errors == 1 { "" } else { "s" })
}

impl Assembly {
    /// No errors.
    pub fn ok(&self) -> bool {
        !self.diagnostics.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics.iter().filter(|d| d.severity == Severity::Error).count()
    }

    /// Every diagnostic, rendered GCC style.
    pub fn render_diagnostics(&self) -> String {
        self.diagnostics.iter().map(|d| d.render(&self.sources)).collect()
    }

    /// The `.mem`, `.mem1`, `.mem2` slots the source names modules for, with them.
    pub fn named_mems(&self) -> impl Iterator<Item = (machine::Slot, &[String])> {
        machine::Slot::ALL.into_iter().map(|s| (s, self.mems[s.index()].as_slice())).filter(|(_, l)| !l.is_empty())
    }

    /// The main source's file name without directory and extension: `COUNT` for `src/COUNT.asm`.
    pub fn stem(&self) -> String {
        let path = self.sources.first().map(|s| s.path.as_str()).unwrap_or("out");
        let name = path.rsplit('/').next().unwrap_or(path);
        let name = name.rsplit('\\').next().unwrap_or(name);
        match name.rfind('.') {
            Some(i) if i > 0 => name[..i].to_string(),
            _ => name.to_string(),
        }
    }

    /// The default file name of an output: `X.bin`, or `X-BANK.bin` for a bank.
    pub fn default_file_name(&self, output: usize) -> String {
        match &self.outputs[output].bank {
            None => format!("{}.bin", self.stem()),
            Some(b) => format!("{}-{}.bin", self.stem(), b),
        }
    }

    /// The readable listing.
    pub fn listing(&self) -> String {
        listing::listing(self)
    }

    /// `calcu-asm-debug` JSON, naming the outputs by their default file names.
    pub fn debug_json(&self) -> String {
        let files: Vec<String> = (0..self.outputs.len()).map(|i| self.default_file_name(i)).collect();
        self.debug_json_with(&files)
    }

    /// `calcu-asm-debug` JSON with the given file name per output.
    pub fn debug_json_with(&self, files: &[String]) -> String {
        json::debug_json(self, files, None)
    }

    /// `calcu-asm-debug` JSON with the file name per output and the path to write for each source (the CLI's:
    /// relative to the debug info's directory).
    pub fn debug_json_files(&self, files: &[String], source_paths: &[String]) -> String {
        json::debug_json(self, files, Some(source_paths))
    }

    /// The `.SYMBOLS:` table Calc-U reads: `HHHH name` per line, sorted by address. Constants outside
    /// 0..FFFF are left out.
    pub fn sym_file(&self) -> String {
        let mut syms: Vec<&Symbol> = self.symbols.iter().filter(|s| (0..=0xFFFF).contains(&s.value)).collect();
        syms.sort_by(|a, b| a.value.cmp(&b.value).then(a.name.cmp(&b.name)));
        let mut out = String::from(".SYMBOLS:\n");
        for s in syms {
            out.push_str(&format!("{:04X} {}\n", s.value, s.name));
        }
        out
    }
}

/// `value` as the listing and messages show it: `7C01`, `-5`, `12345`.
pub(crate) fn fmt_value(v: i64) -> String {
    if (0..=0xFFFF).contains(&v) {
        format!("{v:04X}")
    } else if v >= 0 {
        format!("{v:X}")
    } else {
        format!("-{:X}", v.unsigned_abs())
    }
}
