//! Assembling by request: one function, JSON in and JSON out, for the bindings that cannot hold the library's
//! types: the WASM build (`cuasm-wasm`, the VS Code extension's) and sharpdx's C ABI (`cuasm_assemble`). Feature
//! `request`.
//!
//! The request mirrors the command line; the answer holds the diagnostics and the files the CLI would write, taken
//! from the same library code ([`Assembly::files`]), so both give the same bytes and debug info. Nothing is
//! written: the caller writes the files it wants.
//!
//! Sources come through a callback `read(path)` with an absolute path. It returns the file's bytes, or nothing when
//! there is no such file; the extension answers from an open editor first, then from the disk. The search order is
//! the CLI's ([`crate::search_paths`]). An `.include` that no file answers takes cuasm's built-in file of that name
//! (`PC1600.inc` …, [`crate::builtin_include`]): its path is `<cuasm>/NAME.inc` wherever a path is answered
//! (`file`, `sources`, `includes[].path`, the debug info), not absolute, and not for the host to read.
//!
//! Request: `{"source": "/abs/main.asm", "cwd": "/abs", "cpu": null, "defines": ["NAME=1"], "include_dirs": [],
//! "max_errors": 100, "warn_size": false, "warn_cross_bank": true, "out": null, "bank_outs": [["B", "b.bin"]],
//! "list": false, "sym": false, "debug": true, "files": true}`; only `source` is required, `cwd` takes relative paths
//! (default: the source's directory). `"machine"`, `"mem"`, `"mem1"`, `"mem2"` (comma lists, `"none"` for no
//! module) stand in for the source's `.machine` and slot directives, as `--machine` and `--mem…` do.
//! `"files": false` only assembles, for diagnostics while typing. `"formats"` is
//! still accepted with `"bin"`, the one format (cuasm writes no loadable files); `"load"` and a `"name"` are a bad
//! request that says sde adds the header.
//!
//! Answer: `{"ok", "exit" (the CLI's exit code: 0, 1 errors, 2 a bad request), "error" (a bad request's message),
//! "diagnostics": [{"severity", "file" (absolute), "line", "col", "len", "message", "notes": [{"file", "line",
//! "col", "len", "message"}]}], "rendered" (what the CLI prints to stderr), "sources" (every file read, absolute,
//! the main source first), "files": [{"path" (absolute), "base64"}], "program", "symbols", "references",
//! "includes"}`. Lines and columns are 1-based, columns in bytes; a diagnostic about the whole run has no file.
//!
//! `program` is what a tool needs to make the file a machine loads from the plain outputs (sde adds the header;
//! cuasm writes none), null when no file is returned: `{"machines" (the `.machine` names in source order, `[]` without
//! one), "mem" (`{"mem": [...], "mem1": [...], "mem2": [...]}`, the modules of the slot directives the source gives),
//! "cpu", "stem" (the main source's name without
//! directory and extension), "entry" and "entry_bank" (`.entry` and `bank()` of its symbol, or null), "usage" (the
//! `.usage` lines), "breakpoints" (`[{"value", "bank"}]`, the `.breakpoint` addresses), "outputs": [{"path" (absolute, one of `files`), "start", "number" (the bank's `number=`, or
//! null), "sized" (it has a `size=`: a ROM image)}]}`, the outputs in the order of `files`.
//!
//! `symbols`, `references` and `includes` are for the editor, also after errors, from what was read. Their places name
//! the file by `"source"`, an index into `sources` (a large ROM source has thousands of references). `"symbols":
//! [{"name", "kind" (label, local, const, macro, param, macro-local), "value" and "bank" (null for the last three),
//! "macro" (a param's or macro-local's macro), "params" (a macro's), "source", "line", "col", "len" (where it is
//! defined)}]`; an expansion's own labels are defined at the call. `"references": [{"source", "line", "col", "len",
//! "symbol" (index into symbols)}]`, every use of a name where it is written, in a statement, a macro call's arguments
//! or a macro body. `"includes": [{"source", "line", "col", "len" (the file name in the source, quotes included),
//! "path" (absolute, the file read), "binary" (an `.incbin`)}]`.

use crate::{
    Assembly, Diagnostic, FileOptions, FilesError, NO_LOADABLE, Options, Resolver, SourceText, Span, Target, join_path,
    normalize_path,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Request {
    source: String,
    cwd: Option<String>,
    cpu: Option<String>,
    machine: Option<String>,
    mem: Option<String>,
    mem1: Option<String>,
    mem2: Option<String>,
    defines: Vec<String>,
    include_dirs: Vec<String>,
    max_errors: Option<usize>,
    warn_size: Option<bool>,
    warn_cross_bank: Option<bool>,
    out: Option<String>,
    bank_outs: Vec<(String, String)>,
    formats: Option<String>,
    name: Option<String>,
    list: bool,
    sym: bool,
    debug: bool,
    files: Option<bool>,
}

/// What this build assembles: `{"version", "cpus": [...], "machines": [...], "modules", "syntax"}`, the `.cpu` and
/// `.machine` names, and `"modules": {"mem": [...], "mem1": [...], "mem2": [...]}` the module names of each slot. The extension checks only sources that name one of them, so a new CPU reaches it with no change there.
/// `"syntax": {"directives": [...], "functions": [...], "cpus": {"<cpu>": {"mnemonics": [...], "registers": [...]}}}`,
/// all lower case, for the editor's highlighting grammar.
pub fn capabilities() -> String {
    let machines = crate::machine::available_names();
    let cpus: serde_json::Map<String, Value> = crate::cpu::KNOWN
        .iter()
        .filter_map(|n| crate::cpu::by_name(n))
        .map(|c| (c.name().to_string(), json!({"mnemonics": c.mnemonics(), "registers": c.registers()})))
        .collect();
    let syntax =
        json!({"directives": crate::DIRECTIVES, "functions": crate::Func::ALL.map(crate::Func::name), "cpus": cpus});
    let modules: serde_json::Map<String, Value> =
        crate::machine::Slot::ALL.into_iter().map(|s| (s.name().to_string(), json!(s.modules()))).collect();
    json!({"version": crate::VERSION, "cpus": crate::cpu::KNOWN, "machines": machines, "modules": modules,
           "syntax": syntax})
    .to_string()
}

/// Assembles as `cuasm` would: `request` and the answer are JSON, as the module documentation describes. `read`
/// gets an absolute path and returns the file's bytes, or `None` when there is no such file.
pub fn run(request: &str, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> String {
    match answer(request, read) {
        Ok(v) | Err(v) => v.to_string(),
    }
}

fn bad_request(msg: String) -> Value {
    let rendered = format!("cuasm: error: {msg}\n");
    json!({"ok": false, "exit": 2, "error": msg, "diagnostics": [], "rendered": rendered, "sources": [], "files": [],
        "program": null, "symbols": [], "references": [], "includes": []})
}

struct CallbackResolver<'a> {
    cwd: String,
    include_dirs: Vec<String>,
    read: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
}

impl CallbackResolver<'_> {
    fn find(&mut self, from: Option<&str>, path: &str) -> Result<(String, Vec<u8>), String> {
        let candidates = crate::search_paths(from, path, &self.include_dirs);
        for c in &candidates {
            if let Some(bytes) = (self.read)(&normalize_path(&join_path(&self.cwd, c))) {
                return Ok((normalize_path(c), bytes));
            }
        }
        Err(format!("not found (tried {})", candidates.join(", ")))
    }
}

impl Resolver for CallbackResolver<'_> {
    fn load(&mut self, from: Option<&str>, path: &str) -> Result<SourceText, String> {
        let (found, bytes) = self.find(from, path)?;
        let text = String::from_utf8(bytes).map_err(|_| format!("{found} is not UTF-8 text"))?;
        Ok(SourceText { path: found, text })
    }

    fn load_binary(&mut self, from: Option<&str>, path: &str) -> Result<(String, Vec<u8>), String> {
        self.find(from, path)
    }
}

fn answer(request: &str, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Result<Value, Value> {
    let req: Request = serde_json::from_str(request).map_err(|e| bad_request(format!("request: {e}")))?;
    if req.source.is_empty() {
        return Err(bad_request("request: no source".into()));
    }
    let source = req.source.replace('\\', "/");
    let cwd = match &req.cwd {
        Some(c) => c.replace('\\', "/"),
        None => crate::dir_of(&source).to_string(),
    };
    let names = |l: &Option<String>| l.as_deref().map(crate::machine::parse_names);
    let mut opts = Options {
        cpu: req.cpu.clone(),
        machines: names(&req.machine),
        mems: [names(&req.mem), names(&req.mem1), names(&req.mem2)],
        ..Options::default()
    };
    for d in &req.defines {
        opts.defines.push(crate::parse_define(d).map_err(|e| bad_request(format!("-D {d}: {e}")))?);
    }
    if let Some(m) = req.max_errors {
        opts.max_errors = m;
    }
    opts.warnings.size = req.warn_size.unwrap_or(opts.warnings.size);
    opts.warnings.cross_bank = req.warn_cross_bank.unwrap_or(opts.warnings.cross_bank);
    let want_files = req.files.unwrap_or(true);
    if let Some(f) = &req.formats {
        crate::check_formats(f).map_err(bad_request)?;
    }
    if req.name.is_some() {
        return Err(bad_request(format!("name: {NO_LOADABLE}")));
    }
    let file_opts =
        FileOptions { main_out: req.out, bank_outs: req.bank_outs, list: req.list, sym: req.sym, debug: req.debug };

    let mut resolver = CallbackResolver { cwd: cwd.clone(), include_dirs: req.include_dirs, read };
    let asm = crate::assemble(&source, &mut resolver, &opts);
    let mut rendered = asm.render_diagnostics();
    // A path from cwd; a built-in include's (`<cuasm>/…`) as it is.
    let host_path =
        |p: &str| if crate::is_builtin_path(p) { p.to_string() } else { normalize_path(&join_path(&cwd, p)) };
    let absolute = |id: u32| asm.sources.get(id as usize).map(|s| host_path(&s.path));
    let place = |s: Option<Span>| match s {
        Some(s) => json!({"file": absolute(s.source), "line": s.line, "col": s.col, "len": s.len}),
        None => json!({"file": null, "line": null, "col": null, "len": null}),
    };
    let to_json = |d: &Diagnostic| {
        let mut v = place(d.span);
        v["severity"] = json!(d.severity.as_str());
        v["message"] = json!(d.message);
        v["notes"] = d
            .notes
            .iter()
            .map(|n| {
                let mut nv = place(n.span);
                nv["message"] = json!(n.message);
                nv
            })
            .collect();
        v
    };
    let mut files = Vec::new();
    let mut program = Value::Null;
    let exit = if asm.ok() { 0 } else { 1 };
    if !asm.ok() {
        rendered.push_str(&(crate::nothing_written(asm.error_count()) + "\n"));
    } else if want_files {
        match asm.files(&source, &cwd, &file_opts) {
            Ok(f) => {
                let paths: Vec<String> = f.files.iter().map(|o| normalize_path(&join_path(&cwd, &o.path))).collect();
                // The files start with one per output, in order (Assembly::files).
                let outputs: Vec<Value> = asm
                    .outputs
                    .iter()
                    .zip(&paths)
                    .map(|(o, path)| json!({"path": path, "start": o.start, "number": o.number, "sized": o.sized}))
                    .collect();
                program = json!({
                    "machines": asm.machines,
                    "mem": crate::machine::Slot::ALL
                        .into_iter()
                        .filter(|s| !asm.mems[s.index()].is_empty())
                        .map(|s| (s.name().to_string(), json!(asm.mems[s.index()])))
                        .collect::<serde_json::Map<_, _>>(),
                    "cpu": asm.cpu,
                    "stem": asm.stem(),
                    "entry": asm.entry.map(|(a, _)| a),
                    "entry_bank": asm.entry_bank,
                    "usage": asm.usage.iter().map(|(l, _)| l).collect::<Vec<_>>(),
                    "breakpoints": asm.breakpoints.iter().map(|b| json!({"value": b.addr, "bank": b.bank})).collect::<Vec<_>>(),
                    "outputs": outputs,
                });
                files = f
                    .files
                    .iter()
                    .zip(paths)
                    .map(|(o, path)| json!({"path": path, "base64": base64(&o.bytes)}))
                    .collect();
            }
            Err(FilesError::Usage(e)) => return Err(bad_request(e)),
        }
    }
    let (symbols, references) = editor_symbols(&asm);
    let includes: Vec<Value> = asm
        .includes
        .iter()
        .map(|i| {
            let mut v = editor_place(i.span);
            v["path"] = json!(host_path(&i.path));
            v["binary"] = json!(i.binary);
            v
        })
        .collect();
    Ok(json!({
        "ok": exit == 0,
        "exit": exit,
        "error": null,
        "diagnostics": asm.diagnostics.iter().map(to_json).collect::<Vec<_>>(),
        "sources": (0..asm.sources.len() as u32).filter_map(absolute).collect::<Vec<_>>(),
        "rendered": rendered,
        "files": files,
        "program": program,
        "symbols": symbols,
        "references": references,
        "includes": includes,
    }))
}

/// A place in the editor fields: the file as an index into `sources`.
fn editor_place(s: Span) -> Value {
    json!({"source": s.source, "line": s.line, "col": s.col, "len": s.len})
}

/// The answer's `symbols` (the assembly's, then the macros, their parameters and their bodies' locals) and
/// `references` pointing into them.
fn editor_symbols(asm: &Assembly) -> (Vec<Value>, Vec<Value>) {
    let entry = |name: &str, kind: &str, at: Span| {
        let mut v = editor_place(at);
        v["name"] = json!(name);
        v["kind"] = json!(kind);
        v["value"] = Value::Null;
        v["bank"] = Value::Null;
        v
    };
    let mut symbols: Vec<Value> = asm
        .symbols
        .iter()
        .map(|s| {
            let mut v = entry(&s.name, s.kind.as_str(), s.defined_at);
            v["value"] = json!(s.value);
            v["bank"] = json!(s.bank);
            v
        })
        .collect();
    let macro_base = symbols.len();
    for m in &asm.macros {
        let mut v = entry(&m.name, "macro", m.defined_at);
        v["params"] = m.params.iter().map(|(p, _)| p.as_str()).collect();
        symbols.push(v);
    }
    // Where each macro's parameters, then its locals, start.
    let mut inner = Vec::with_capacity(asm.macros.len());
    for m in &asm.macros {
        inner.push(symbols.len());
        for (kind, names) in [("param", &m.params), ("macro-local", &m.locals)] {
            for (n, at) in names {
                let mut v = entry(n, kind, *at);
                v["macro"] = json!(m.name);
                symbols.push(v);
            }
        }
    }
    let references = asm
        .references
        .iter()
        .map(|r| {
            let index = match r.target {
                Target::Symbol(i) => i,
                Target::Macro(m) => macro_base + m,
                Target::Param(m, k) => inner[m] + k,
                Target::MacroLocal(m, k) => inner[m] + asm.macros[m].params.len() + k,
            };
            let mut v = editor_place(r.span);
            v["symbol"] = json!(index);
            v
        })
        .collect();
    (symbols, references)
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= c.len() { A[(n >> shift & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn call(request: Value, files: &[(&str, &str)]) -> Value {
        let files: HashMap<String, Vec<u8>> =
            files.iter().map(|(p, t)| (p.to_string(), t.as_bytes().to_vec())).collect();
        let mut read = |p: &str| files.get(p).cloned();
        serde_json::from_str(&run(&request.to_string(), &mut read)).unwrap()
    }

    #[test]
    fn capabilities_name_the_cpus_and_machines() {
        let c: Value = serde_json::from_str(&capabilities()).unwrap();
        assert_eq!((c["cpus"][1].as_str(), c["machines"][0].as_str()), (Some("sc61860"), Some("pc1401")));
        assert_eq!(c["modules"]["mem2"][5].as_str(), Some("superramr4"));
        let m = c["syntax"]["cpus"]["sc61860"]["mnemonics"].as_array().unwrap();
        assert!(m.iter().any(|x| x == "lia") && m.iter().any(|x| x == "jrnz"), "{m:?}");
        assert!(c["syntax"]["directives"].as_array().unwrap().iter().any(|d| d == ".macro"));
    }

    #[test]
    fn symbols_references_and_includes() {
        let inc = "X = 0x41\n.macro put v\nlia v\n.endm\n";
        let src = ".cpu sc61860\n.include \"x.inc\"\n.org 0x8030\nput X\nlia Y ; undefined\n";
        let a = call(json!({"source": "/w/main.asm", "files": false}), &[("/w/main.asm", src), ("/w/x.inc", inc)]);
        assert_eq!(a["exit"], 1, "{a}"); // the editor still gets what was found
        let sym = |i: &Value| &a["symbols"][i.as_u64().unwrap() as usize];
        let file = |v: &Value| a["sources"][v["source"].as_u64().unwrap() as usize].as_str().unwrap().to_string();
        let refs: Vec<(String, i64, i64, String, String)> = a["references"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let s = sym(&r["symbol"]);
                let at = format!("{}:{}", file(s), s["line"]);
                (
                    file(r),
                    r["line"].as_i64().unwrap(),
                    r["col"].as_i64().unwrap(),
                    format!("{} {}", s["kind"].as_str().unwrap(), s["name"].as_str().unwrap()),
                    at,
                )
            })
            .collect();
        let r = |f: &str, l, c, what: &str, at: &str| (f.to_string(), l, c, what.to_string(), at.to_string());
        assert_eq!(
            refs,
            [
                r("/w/main.asm", 4, 1, "macro put", "/w/x.inc:2"),
                r("/w/main.asm", 4, 5, "const X", "/w/x.inc:1"),
                r("/w/x.inc", 3, 5, "param v", "/w/x.inc:2"),
            ]
        );
        let x = a["symbols"].as_array().unwrap().iter().find(|s| s["name"] == "X").unwrap();
        assert_eq!((x["value"].as_i64(), &x["bank"]), (Some(0x41), &Value::Null));
        let put = a["symbols"].as_array().unwrap().iter().find(|s| s["name"] == "put").unwrap();
        assert_eq!(put["params"], json!(["v"]));
        let i = &a["includes"][0];
        assert_eq!(
            (file(i), i["line"].as_i64(), i["col"].as_i64(), i["len"].as_i64(), i["path"].as_str()),
            ("/w/main.asm".to_string(), Some(2), Some(10), Some(7), Some("/w/x.inc"))
        );
    }

    fn decode64(s: &str) -> Vec<u8> {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bits: Vec<u8> =
            s.bytes().filter(|&c| c != b'=').map(|c| A.iter().position(|&a| a == c).unwrap() as u8).collect();
        bits.chunks(4)
            .flat_map(|c| {
                let n = c.iter().enumerate().fold(0u32, |n, (i, &v)| n | (v as u32) << (18 - 6 * i));
                n.to_be_bytes()[1..c.len()].to_vec()
            })
            .collect()
    }

    #[test]
    fn builtin_include_through_the_callback() {
        let src = ".cpu z80\n.machine pc1600\n.include \"PC1600.inc\"\n.org 0xC0C5\ncall CLS\n";
        let a = call(json!({"source": "/w/p.asm", "debug": true}), &[("/w/p.asm", src)]);
        assert_eq!(a["exit"], 0, "{a}");
        assert_eq!(a["sources"][1], "<cuasm>/PC1600.inc");
        assert_eq!(a["includes"][0]["path"], "<cuasm>/PC1600.inc");
        let dbg = a["files"].as_array().unwrap().iter().find(|f| f["path"].as_str().unwrap().ends_with(".dbg.json"));
        let dbg = String::from_utf8(decode64(dbg.unwrap()["base64"].as_str().unwrap())).unwrap();
        assert!(dbg.contains("\"path\": \"<cuasm>/PC1600.inc\""), "{dbg}");
    }

    #[test]
    fn base64_encodes() {
        assert_eq!(
            [base64(b""), base64(b"f"), base64(b"fo"), base64(b"foo"), base64(b"foob")],
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }

    #[test]
    fn program_names_banks_and_entry() {
        let src = ".cpu z80\n.machine pc1600\n.org 0x8000\nnop\n.bank B, base=0xC000, number=2\nGO: ret\n.entry GO\n\
                   .usage \"CALL {GO}\"\n.breakpoint GO, 0x8000\n";
        let a = call(json!({"source": "/w/p.asm"}), &[("/w/p.asm", src)]);
        assert_eq!(a["exit"], 0, "{a}");
        assert_eq!(
            a["program"],
            json!({"machines": ["pc1600"], "mem": {}, "cpu": "z80", "stem": "p", "entry": 0xC000, "entry_bank": 2,
                   "usage": ["CALL C000"], "breakpoints": [{"value": 0xC000, "bank": 2}, {"value": 0x8000, "bank": null}],
                   "outputs": [
                       {"path": "/w/p.bin", "start": 0x8000, "number": null, "sized": false},
                       {"path": "/w/p-B.bin", "start": 0xC000, "number": 2, "sized": false}]})
        );
        // No files, no program.
        let a = call(json!({"source": "/w/p.asm", "files": false}), &[("/w/p.asm", src)]);
        assert_eq!(a["program"], Value::Null);
    }

    #[test]
    fn machine_and_mem_stand_in_for_the_directives() {
        let src =
            ".cpu lh5801\n.machine pc1500\n.mem ce161\n.if mem(ce155)\n.org 0x38C5\n.else\n.org 0x40C5\n.endif\nrtn\n";
        let a = call(json!({"source": "/w/p.asm", "machine": "pc1500, pc1500a", "mem": "ce155"}), &[("/w/p.asm", src)]);
        assert_eq!(a["exit"], 0, "{a}");
        assert_eq!(
            (&a["program"]["machines"], &a["program"]["mem"]),
            (&json!(["pc1500", "pc1500a"]), &json!({"mem": ["ce155"]}))
        );
        assert_eq!(a["program"]["outputs"][0]["start"], 0x38C5);
        let a = call(json!({"source": "/w/p.asm", "mem": "none"}), &[("/w/p.asm", src)]);
        assert_eq!((&a["program"]["mem"], &a["program"]["outputs"][0]["start"]), (&json!({}), &json!(0x40C5)));
    }

    #[test]
    fn files_and_diagnostics() {
        let src = ".cpu sc61860\n.machine pc1403\n.include \"x.inc\"\n.org 0x8030\nlia X\nrtn\n";
        let a =
            call(json!({"source": "/w/main.asm", "debug": true}), &[("/w/main.asm", src), ("/w/x.inc", "X = 0x41\n")]);
        assert_eq!(a["exit"], 0, "{a}");
        let paths: Vec<&str> = a["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["/w/main.bin", "/w/main.dbg.json"]); // `.machine` writes no loadable file
        assert_eq!(a["files"][0]["base64"], "AkE3"); // 02 41 37: lia 0x41, rtn
        // What sde needs for the header.
        assert_eq!(
            a["program"],
            json!({"machines": ["pc1403"], "mem": {}, "cpu": "sc61860", "stem": "main", "entry": null, "entry_bank": null,
                   "usage": [], "breakpoints": [], "outputs": [{"path": "/w/main.bin", "start": 0x8030, "number": null, "sized": false}]})
        );
        assert_eq!(a["sources"], json!(["/w/main.asm", "/w/x.inc"]));

        // An error in the include names the include by its absolute path; nothing is returned.
        let a = call(json!({"source": "main.asm", "cwd": "/w"}), &[("/w/main.asm", src), ("/w/x.inc", "X = \n")]);
        assert_eq!((a["exit"].as_i64(), a["files"].as_array().unwrap().len()), (Some(1), 0));
        let d = &a["diagnostics"][0];
        assert_eq!(
            (d["severity"].as_str(), d["file"].as_str(), d["line"].as_i64()),
            (Some("error"), Some("/w/x.inc"), Some(1))
        );
        assert!(a["rendered"].as_str().unwrap().starts_with("x.inc:1:"), "{a}");

        // Assembly only, for diagnostics while typing.
        let a =
            call(json!({"source": "/w/main.asm", "files": false}), &[("/w/main.asm", src), ("/w/x.inc", "X = 1\n")]);
        assert_eq!((a["ok"].as_bool(), a["files"].as_array().unwrap().len()), (Some(true), 0));

        let a = call(json!({"source": "/w/main.asm", "formats": "elf"}), &[("/w/main.asm", src)]);
        assert_eq!(
            (a["exit"].as_i64(), a["error"].as_str()),
            (Some(2), Some("-f elf: unknown format `elf`; known: bin"))
        );
        // `bin` is still accepted; loadable files are sde's.
        let a =
            call(json!({"source": "/w/main.asm", "formats": "bin"}), &[("/w/main.asm", src), ("/w/x.inc", "X = 1\n")]);
        assert_eq!(a["exit"], 0, "{a}");
        for r in
            [json!({"source": "/w/main.asm", "formats": "bin,load"}), json!({"source": "/w/main.asm", "name": "X"})]
        {
            let a = call(r, &[("/w/main.asm", src)]);
            assert_eq!(a["exit"], 2, "{a}");
            assert!(a["error"].as_str().unwrap().contains("sde adds the header"), "{a}");
        }
        let a = call(json!({"source": "/w/main.asm", "nonsense": 1}), &[]);
        assert_eq!(a["exit"], 2);
        let a = call(json!({"source": "/w/missing.asm"}), &[]);
        assert_eq!(a["exit"], 1);
    }
}
