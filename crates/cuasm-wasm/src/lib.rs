//! cuasm in WebAssembly (PLAN §7, §11 M1c): the VS Code extension assembles in memory with it.
//!
//! A thin wasm-bindgen wrapper around the library's [`cuasm::request`], whose documentation is the spec of the
//! request and the answer (JSON in and JSON out). Here the callback `read(path)` is a JS function: it returns the
//! file's text (a string), its bytes (a `Uint8Array`), or `null`/`undefined` when there is no such file.

use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

/// The version of the cuasm library inside.
#[wasm_bindgen]
pub fn version() -> String {
    cuasm::VERSION.to_string()
}

/// What this build assembles; see [`cuasm::request::capabilities`].
#[wasm_bindgen]
pub fn capabilities() -> String {
    cuasm::request::capabilities()
}

/// Assembles as `cuasm` would; see [`cuasm::request`] for the request and the answer.
#[wasm_bindgen]
pub fn assemble(request: &str, read: &js_sys::Function) -> String {
    cuasm::request::run(request, &mut |path| {
        let v = read.call1(&JsValue::NULL, &JsValue::from_str(path)).ok()?;
        if v.is_null() || v.is_undefined() {
            None
        } else if let Some(s) = v.as_string() {
            Some(s.into_bytes())
        } else {
            Some(js_sys::Uint8Array::new(&v).to_vec())
        }
    })
}
