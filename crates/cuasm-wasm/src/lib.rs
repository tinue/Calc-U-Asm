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
//! the main source first), "files": [{"path" (absolute), "base64"}]}`. Lines and columns are 1-based, columns in bytes; a diagnostic about the whole run has no file.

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

/// What this build assembles: `{"version", "cpus": [...], "machines": [...]}`, the `.cpu` and `.machine` names. The
/// extension checks only sources that name one of them, so a new CPU reaches it with no change there.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn capabilities() -> String {
    let machines: Vec<&str> = cuasm::machine::available().map(|m| m.name).collect();
    json!({"version": cuasm::VERSION, "cpus": cuasm::cpu::KNOWN, "machines": machines}).to_string()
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
    json!({"ok": false, "exit": 2, "error": msg, "diagnostics": [], "rendered": format!("cuasm: error: {msg}\n"), "files": []})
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

    fn load_binary(&mut self, from: Option<&str>, path: &str) -> Result<Vec<u8>, String> {
        Ok(self.find(from, path)?.1)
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
    Ok(json!({
        "ok": exit == 0,
        "exit": exit,
        "error": null,
        "diagnostics": diags.iter().map(to_json).collect::<Vec<_>>(),
        "sources": (0..asm.sources.len() as u32).filter_map(absolute).collect::<Vec<_>>(),
        "rendered": rendered,
        "files": files,
    }))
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
