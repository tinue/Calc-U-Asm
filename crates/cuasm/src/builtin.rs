//! The machine includes built into cuasm: the ROM's names of each machine (`PC1600.inc`, `PC1500.inc`, …), so that
//! a program that includes them assembles where only cuasm is, without the SDK.
//!
//! They are generated in the ROM-Dev projects (PC-1403-ROM-Dev's `disasm/tools/export-inc.py`, PC-1600-ROM-Dev's
//! `tools/export-inc-*.py`), whose `--export` writes them into `crates/cuasm/include/<machine>/`; never edit them
//! here. Calc-U-SDK's `machines/<machine>/include/` is a copy of them, written by `cuasm include --export` when the
//! SDK pins a cuasm release (docs/development.md, *Update the built-in includes*).
//!
//! A resolver looks for them last: beside the including file and in each `-I` directory first, so a real file of
//! the same name wins. A built-in file is named `<cuasm>/NAME.inc` ([`BUILTIN_DIR`]): no file system holds that
//! path, and a host does not read it.

use crate::SourceText;

/// The directory a built-in include is named in: `<cuasm>/PC1600.inc`.
pub const BUILTIN_DIR: &str = "<cuasm>";

/// One built-in include: the machine whose include folder it belongs to, its file name, its text.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinInclude {
    pub machine: &'static str,
    pub name: &'static str,
    pub text: &'static str,
}

macro_rules! includes {
    ($($machine:literal: $($name:literal),+;)+) => {
        &[$($(BuiltinInclude {
            machine: $machine,
            name: $name,
            text: include_str!(concat!("../include/", $machine, "/", $name)),
        }),+),+]
    };
}

const INCLUDES: &[BuiltinInclude] = includes! {
    "pc1261": "PC1261.inc";
    "pc1350": "PC1350.inc", "PC1350-V0.inc";
    "pc1360": "PC1360.inc";
    "pc1401": "PC1401.inc";
    "pc1403": "PC1403.inc";
    "pc1421": "PC1421.inc";
    "pc1460": "PC1460.inc";
    "pc1475": "PC1475.inc";
    "pc1500": "CE150.inc", "CE158.inc", "PC1500.inc", "PC1500-A01.inc", "PC1500-A03.inc", "PC1500-A04.inc";
    "pc1600": "PC1600.inc", "PC1600-NEW.inc", "PC1600-OLD.inc", "PC1600-LH5803.inc", "PC1600-LH5803-NEW.inc",
              "PC1600-LH5803-OLD.inc";
    "sc61860": "SC61860.inc";
};

/// Every built-in include, by machine.
pub fn builtin_includes() -> &'static [BuiltinInclude] {
    INCLUDES
}

/// The built-in include an `.include` names: a bare file name (`PC1600.inc`, any case), or a path in
/// [`BUILTIN_DIR`] (`<cuasm>/PC1600.inc`: an include of a built-in file, or one read again).
pub fn builtin_include(path: &str) -> Option<SourceText> {
    let path = path.replace('\\', "/");
    let name = path.strip_prefix(BUILTIN_DIR).and_then(|r| r.strip_prefix('/')).unwrap_or(&path);
    if name.contains('/') {
        return None;
    }
    INCLUDES
        .iter()
        .find(|b| b.name.eq_ignore_ascii_case(name))
        .map(|b| SourceText { path: format!("{BUILTIN_DIR}/{}", b.name), text: b.text.to_string() })
}

/// Whether `path` names a built-in include (`<cuasm>/…`), which no host reads.
pub fn is_builtin_path(path: &str) -> bool {
    path.strip_prefix(BUILTIN_DIR).is_some_and(|r| r.starts_with('/'))
}
