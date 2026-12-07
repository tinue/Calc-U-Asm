//! cuasm in WebAssembly (PLAN §7, §11 M1c): the VS Code extension assembles in memory with it.
//!
//! One function, JSON in and JSON out. The request mirrors the command line; the answer holds the diagnostics and
//! the files the CLI would write, taken from the same library code ([`cuasm::Assembly::files`]), so both give the
//! same bytes and debug info. Nothing is written: the caller writes the files it wants.
//!
//! Sources come through a callback `read(path)` with an absolute path. It returns the file's text (a string), its
//! bytes (a `Uint8Array`), or `null`/`undefined` when there is no such file; the extension answers from an open
//! editor first, then from the disk. The search order is the CLI's ([`cuasm::search_paths`]).
//!
//! Request: `{"source": "/abs/main.asm", "cwd": "/abs", "cpu": null, "defines": ["NAME=1"], "include_dirs": [],
//! "max_errors": 100, "warn_size": false, "warn_cross_bank": true, "out": null, "bank_outs": [["B", "b.bin"]],
//! "formats": "bin,load", "name": null, "list": false, "sym": false, "debug": true, "files": true}`; only `source`
//! is required, `cwd` takes relative paths (default: the source's directory). `"files": false` only assembles,
//! for diagnostics while typing.
//!
//! Answer: `{"ok", "exit" (the CLI's exit code: 0, 1 errors, 2 a bad request), "error" (a bad request's message),
//! "diagnostics": [{"severity", "file" (absolute), "line", "col", "len", "message", "notes": [{"file", "line",
//! "col", "len", "message"}]}], "rendered" (what the CLI prints to stderr), "sources" (every file read, absolute,
//! the main source first), "files": [{"path" (absolute), "base64"}], "symbols", "references", "includes"}`. Lines
//! and columns are 1-based, columns in bytes; a diagnostic about the whole run has no file.
//!
//! For the editor (PLAN §11 M1e), also after errors, from what was read. Their places name the file by `"source"`, an
//! index into `sources` (a large ROM source has thousands of references). `"symbols": [{"name", "kind" (label,
//! local, const, macro, param, macro-local), "value" and "bank" (null for the last three), "macro" (a param's or
//! macro-local's macro), "params" (a macro's), "source", "line", "col", "len" (where it is defined)}]`; an
//! expansion's own labels are defined at the call. `"references": [{"source", "line", "col", "len", "symbol" (index
//! into symbols)}]`, every use of a name where it is written, in a statement, a macro call's arguments or a macro
//! body. `"includes": [{"source", "line", "col", "len" (the file name in the source, quotes included), "path"
//! (absolute, the file read), "binary" (an `.incbin`)}]`.

use cuasm::{Diagnostic, FileOptions, FilesError, Options, Resolver, SourceText, join_path, normalize_path};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Request {
    source: String,
    cwd: Option<String>,
    cpu: Option<String>,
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

/// The version of the cuasm library inside.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn version() -> String {
    cuasm::VERSION.to_string()
}

/// What this build assembles: `{"version", "cpus": [...], "machines": [...], "syntax"}`, the `.cpu` and `.machine`
/// names. The extension checks only sources that name one of them, so a new CPU reaches it with no change there.
/// `"syntax": {"directives": [...], "functions": [...], "cpus": {"<cpu>": {"mnemonics": [...], "registers": [...]}}}`,
/// all lower case, for the editor's highlighting grammar.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn capabilities() -> String {
    let machines: Vec<&str> = cuasm::machine::available().map(|m| m.name).collect();
    let cpus: serde_json::Map<String, Value> = cuasm::cpu::KNOWN
        .iter()
        .filter_map(|n| cuasm::cpu::by_name(n))
        .map(|c| (c.name().to_string(), json!({"mnemonics": c.mnemonics(), "registers": c.registers()})))
        .collect();
    let syntax = json!({"directives": cuasm::DIRECTIVES, "functions": cuasm::FUNCTIONS, "cpus": cpus});
    json!({"version": cuasm::VERSION, "cpus": cuasm::cpu::KNOWN, "machines": machines, "syntax": syntax}).to_string()
}

/// Assembles as `cuasm` would; see the crate's documentation for the request and the answer.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn assemble(request: &str, read: &js_sys::Function) -> String {
    run(request, &mut |path| {
        let v = read.call1(&wasm_bindgen::JsValue::NULL, &wasm_bindgen::JsValue::from_str(path)).ok()?;
        if v.is_null() || v.is_undefined() {
            None
        } else if let Some(s) = v.as_string() {
            Some(s.into_bytes())
        } else {
            Some(js_sys::Uint8Array::new(&v).to_vec())
        }
    })
}

/// [`assemble`] with a Rust callback, for the tests.
pub fn run(request: &str, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> String {
    match answer(request, read) {
        Ok(v) | Err(v) => v.to_string(),
    }
}

fn bad_request(msg: String) -> Value {
    json!({"ok": false, "exit": 2, "error": msg, "diagnostics": [], "rendered": format!("cuasm: error: {msg}\n"), "files": [],
        "symbols": [], "references": [], "includes": []})
}

struct CallbackResolver<'a> {
    cwd: String,
    include_dirs: Vec<String>,
    read: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
}

impl CallbackResolver<'_> {
    fn find(&mut self, from: Option<&str>, path: &str) -> Result<(String, Vec<u8>), String> {
        let candidates = cuasm::search_paths(from, path, &self.include_dirs);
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
        None => source.rfind('/').map_or(String::new(), |i| source[..i].to_string()),
    };
    let mut opts = Options { cpu: req.cpu.clone(), ..Options::default() };
    for d in &req.defines {
        opts.defines.push(cuasm::parse_define(d).map_err(|e| bad_request(format!("-D {d}: {e}")))?);
    }
    if let Some(m) = req.max_errors {
        opts.max_errors = m;
    }
    opts.warnings.size = req.warn_size.unwrap_or(opts.warnings.size);
    opts.warnings.cross_bank = req.warn_cross_bank.unwrap_or(opts.warnings.cross_bank);
    let formats = match req.formats.as_deref() {
        None => None,
        Some(f) => {
            let (mut bin, mut load) = (false, false);
            for part in f.split(',') {
                match part.trim() {
                    "bin" => bin = true,
                    "load" => load = true,
                    p => return Err(bad_request(format!("-f {f}: unknown format `{p}`; known: bin, load"))),
                }
            }
            Some((bin, load))
        }
    };
    let file_opts = FileOptions {
        main_out: req.out.clone(),
        bank_outs: req.bank_outs.clone(),
        formats,
        name: req.name.clone(),
        list: req.list,
        sym: req.sym,
        debug: req.debug,
    };

    let mut resolver = CallbackResolver { cwd: cwd.clone(), include_dirs: req.include_dirs.clone(), read };
    let asm = cuasm::assemble(&source, &mut resolver, &opts);
    let mut diags: Vec<Diagnostic> = asm.diagnostics.clone();
    let mut rendered = asm.render_diagnostics();
    let absolute = |id: u32| asm.sources.get(id as usize).map(|s| normalize_path(&join_path(&cwd, &s.path)));
    let place = |s: Option<cuasm::Span>| match s {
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
    let nothing_written = |n: usize| format!("cuasm: {n} error{}; nothing written\n", if n == 1 { "" } else { "s" });
    let mut files = Vec::new();
    let mut exit = 0;
    if !asm.ok() {
        rendered.push_str(&nothing_written(asm.error_count()));
        exit = 1;
    } else if req.files.unwrap_or(true) {
        match asm.files(&source, &cwd, &file_opts) {
            Ok(f) => {
                for w in &f.warnings {
                    rendered.push_str(&w.render(&asm.sources));
                }
                diags.extend(f.warnings);
                files = f
                    .files
                    .iter()
                    .map(|o| json!({"path": normalize_path(&join_path(&cwd, &o.path)), "base64": base64(&o.bytes)}))
                    .collect();
            }
            Err(FilesError::Usage(e)) => return Err(bad_request(e)),
            Err(FilesError::Diagnostic(d)) => {
                rendered.push_str(&d.render(&asm.sources));
                rendered.push_str(&nothing_written(1));
                diags.push(d);
                exit = 1;
            }
        }
    }
    let (symbols, references) = editor_symbols(&asm);
    let includes: Vec<Value> = asm
        .includes
        .iter()
        .map(|i| {
            let mut v = editor_place(i.span);
            v["path"] = json!(normalize_path(&join_path(&cwd, &i.path)));
            v["binary"] = json!(i.binary);
            v
        })
        .collect();
    Ok(json!({
        "ok": exit == 0,
        "exit": exit,
        "error": null,
        "diagnostics": diags.iter().map(to_json).collect::<Vec<_>>(),
        "sources": (0..asm.sources.len() as u32).filter_map(absolute).collect::<Vec<_>>(),
        "rendered": rendered,
        "files": files,
        "symbols": symbols,
        "references": references,
        "includes": includes,
    }))
}

/// A place in the editor fields: the file as an index into `sources`.
fn editor_place(s: cuasm::Span) -> Value {
    json!({"source": s.source, "line": s.line, "col": s.col, "len": s.len})
}

/// The answer's `symbols` (the assembly's, then the macros, their parameters and their bodies' locals) and
/// `references` pointing into them.
fn editor_symbols(asm: &cuasm::Assembly) -> (Vec<Value>, Vec<Value>) {
    let entry = |name: &str, kind: &str, at: cuasm::Span| {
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
                cuasm::Target::Symbol(i) => i,
                cuasm::Target::Macro(m) => macro_base + m,
                cuasm::Target::Param(m, k) => inner[m] + k,
                cuasm::Target::MacroLocal(m, k) => inner[m] + asm.macros[m].params.len() + k,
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
        assert_eq!((c["cpus"][1].as_str(), c["machines"][0].as_str()), (Some("sc61860"), Some("pc1403")));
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

    #[test]
    fn base64_encodes() {
        assert_eq!(
            [base64(b""), base64(b"f"), base64(b"fo"), base64(b"foo"), base64(b"foob")],
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }

    #[test]
    fn files_and_diagnostics() {
        let src = ".cpu sc61860\n.machine pc1403\n.include \"x.inc\"\n.org 0x8030\nlia X\nrtn\n";
        let a =
            call(json!({"source": "/w/main.asm", "debug": true}), &[("/w/main.asm", src), ("/w/x.inc", "X = 0x41\n")]);
        assert_eq!(a["exit"], 0, "{a}");
        let paths: Vec<&str> = a["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["/w/main.tap", "/w/main.bin", "/w/main.dbg.json"]);
        assert_eq!(a["files"][1]["base64"], "AkE3"); // 02 41 37: lia 0x41, rtn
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
            (Some(2), Some("-f elf: unknown format `elf`; known: bin, load"))
        );
        let a = call(json!({"source": "/w/main.asm", "nonsense": 1}), &[]);
        assert_eq!(a["exit"], 2);
        let a = call(json!({"source": "/w/missing.asm"}), &[]);
        assert_eq!(a["exit"], 1);
    }
}
