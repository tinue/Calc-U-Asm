//! CPU back-ends. Each one knows its mnemonics, operand shapes and encodings; the core does the rest.
//!
//! The contract: `size` sees only the operand *shapes* (registers, parentheses, `#`), never a value, so pass 1
//! fixes every address; `encode` runs in pass 2 with every value known and must write exactly `size` bytes.

use crate::diag::Span;
use crate::disasm::{Insn, Need};
use crate::expr::{Expr, Operand};

pub(crate) mod lh5801;
pub(crate) mod sc61860;
#[cfg(test)]
pub(crate) mod test8;
pub(crate) mod z80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endian {
    Little,
    Big,
}

impl Endian {
    pub fn bytes(self, w: u16) -> [u8; 2] {
        match self {
            Endian::Little => w.to_le_bytes(),
            Endian::Big => w.to_be_bytes(),
        }
    }
}

/// A byte field: −128..255. The error is the message, for the caller to place.
pub(crate) fn fit_byte(v: i64, what: &str) -> Result<u8, String> {
    if (-128..=255).contains(&v) {
        Ok(v as u8)
    } else {
        Err(format!("{v} ({}) does not fit in {what} (-128..255); write lo(x) or x & 0xFF to truncate", fmt_hex(v)))
    }
}

/// A word field: −32768..65535. The error is the message, for the caller to place.
pub(crate) fn fit_word(v: i64, what: &str) -> Result<u16, String> {
    if (-32768..=65535).contains(&v) {
        Ok(v as u16)
    } else {
        Err(format!("{v} ({}) does not fit in {what} (-32768..65535); write x & 0xFFFF to truncate", fmt_hex(v)))
    }
}

/// [`fit_byte`], with the error placed at `e`.
pub(crate) fn byte(v: i64, e: &Expr, what: &str) -> Result<u8, InsnError> {
    fit_byte(v, what).map_err(|m| InsnError::At(Some(e.span), m))
}

/// [`fit_word`] as bytes in `endian` order, with the error placed at `e`.
pub(crate) fn word(v: i64, e: &Expr, what: &str, endian: Endian) -> Result<[u8; 2], InsnError> {
    fit_word(v, what).map(|w| endian.bytes(w)).map_err(|m| InsnError::At(Some(e.span), m))
}

/// The name in `names` that `name` (any case) is.
pub(crate) fn find_name(names: &[&'static str], name: &str) -> Option<&'static str> {
    names.iter().copied().find(|r| r.eq_ignore_ascii_case(name))
}

/// Mnemonics once each, sorted (for [`Cpu::mnemonics`]).
pub(crate) fn sorted(mnems: impl IntoIterator<Item = &'static str>) -> Vec<&'static str> {
    let mut m: Vec<&'static str> = mnems.into_iter().collect();
    m.sort_unstable();
    m.dedup();
    m
}

/// Every value, so that each bad operand is reported: the values in order, or [`InsnError::Reported`].
pub(crate) fn eval_all<'e>(env: &mut dyn Env, exprs: impl Iterator<Item = &'e Expr>) -> Result<Vec<i64>, InsnError> {
    let mut got = Vec::new();
    let mut failed = false;
    for e in exprs {
        match env.eval(e) {
            Ok(v) => got.push(v),
            Err(_) => failed = true,
        }
    }
    if failed { Err(InsnError::Reported) } else { Ok(got) }
}

/// The most forms [`no_form`] lists; the rest it counts.
const FORMS_LISTED: usize = 12;

/// The error for operands that no row of `mnem` takes, at the first operand. `forms` gives each row's operand forms
/// (in table order, `, `-joined) and whether the row takes the first operand as written. When some rows do, only
/// they are listed; each form once, at most [`FORMS_LISTED`], then how many more there are.
pub(crate) fn no_form(mnem: &str, ops: &[Operand], forms: impl Iterator<Item = (String, bool)>) -> InsnError {
    let forms: Vec<(String, bool)> = forms.collect();
    let narrowed = !ops.is_empty() && forms.iter().any(|(_, first)| *first);
    let mut listed = Vec::new();
    for (form, first) in forms {
        if narrowed && !first {
            continue;
        }
        let form = if form.is_empty() { format!("`{mnem}`") } else { format!("`{mnem} {form}`") };
        if !listed.contains(&form) {
            listed.push(form);
        }
    }
    let more = listed.len().saturating_sub(FORMS_LISTED);
    listed.truncate(FORMS_LISTED);
    let mut text = listed.join(", ");
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    let which = if narrowed { "the forms with this first operand" } else { "its forms" };
    let span = ops.first().map(Operand::span);
    InsnError::At(span, format!("no form of `{mnem}` takes these operands; {which}: {text}"))
}

/// `0x12C`, `-0x81`.
pub(crate) fn fmt_hex(v: i64) -> String {
    if v < 0 { format!("-0x{:X}", v.unsigned_abs()) } else { format!("0x{v:X}") }
}

/// Why an instruction could not be sized or encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InsnError {
    /// The CPU has no such mnemonic.
    Unknown,
    /// An error at `span` (or at the mnemonic when None).
    At(Option<Span>, String),
    /// Already reported through [`Env::eval`].
    Reported,
}

/// What `encode` may ask of the core.
pub trait Env {
    /// The value of an expression; on failure the diagnostic is already recorded.
    fn eval(&mut self, e: &Expr) -> Result<i64, InsnError>;
    /// The run address of the instruction's first byte.
    fn pc(&self) -> i64;
}

pub trait Cpu: Sync {
    fn name(&self) -> &'static str;
    /// Byte order of `.dw` and of word operands.
    fn endian(&self) -> Endian;
    /// Whether `ident` (any case) is a register or condition name, which cannot be a symbol.
    fn is_register(&self, ident: &str) -> bool;
    /// Size in bytes, from the mnemonic (lower case) and the operand shapes only.
    fn size(&self, mnem: &str, ops: &[Operand]) -> Result<u32, InsnError>;
    /// Writes the instruction's bytes to `out`.
    fn encode(&self, mnem: &str, ops: &[Operand], env: &mut dyn Env, out: &mut Vec<u8>) -> Result<(), InsnError>;
    /// Whether `word` (any case) is a mnemonic of this CPU (a macro cannot take its name).
    fn is_mnemonic(&self, word: &str) -> bool {
        !matches!(self.size(&word.to_ascii_lowercase(), &[]), Err(InsnError::Unknown))
    }
    /// Whether the CPU's ROM reads `.case` tables (a key byte and a big-endian address).
    fn has_case_tables(&self) -> bool {
        false
    }
    /// Every mnemonic (lower case, sorted), for an editor's highlighting. No default, so that no CPU goes without.
    fn mnemonics(&self) -> Vec<&'static str>;
    /// Every register and condition name (lower case), for an editor's highlighting. No default, as above.
    fn registers(&self) -> Vec<&'static str>;
    /// Decodes the instruction at `addr` from `bytes` (which start there), for [`crate::disasm::decode`]. The
    /// default knows no instruction: one `.db` byte.
    fn decode(&self, addr: u16, bytes: &[u8]) -> Result<Insn, Need> {
        crate::disasm::unknown(addr, bytes, 1)
    }
}

/// `none`: data directives only. Words are little-endian.
pub struct NoCpu;

impl Cpu for NoCpu {
    fn name(&self) -> &'static str {
        "none"
    }
    fn endian(&self) -> Endian {
        Endian::Little
    }
    fn is_register(&self, _: &str) -> bool {
        false
    }
    fn size(&self, mnem: &str, _: &[Operand]) -> Result<u32, InsnError> {
        Err(InsnError::At(None, format!("`{mnem}`: cpu none has no instructions, only data directives")))
    }
    fn encode(&self, mnem: &str, ops: &[Operand], _: &mut dyn Env, _: &mut Vec<u8>) -> Result<(), InsnError> {
        self.size(mnem, ops).map(drop)
    }
    fn is_mnemonic(&self, _: &str) -> bool {
        false
    }
    fn mnemonics(&self) -> Vec<&'static str> {
        Vec::new()
    }
    fn registers(&self) -> Vec<&'static str> {
        Vec::new()
    }
}

static NONE: NoCpu = NoCpu;

/// The `.cpu` names this build knows (besides the test CPU).
pub const KNOWN: &[&str] = &["none", "sc61860", "lh5801", "lh5803", "z80", "z80u"];

/// The message for a name that is no CPU.
pub fn unknown(name: &str) -> String {
    format!("unknown cpu `{name}`; known: {}", KNOWN.join(", "))
}

/// The CPUs this build knows, by `.cpu` name.
pub fn by_name(name: &str) -> Option<&'static dyn Cpu> {
    match name.to_ascii_lowercase().as_str() {
        "none" => Some(&NONE),
        "sc61860" => Some(&sc61860::SC61860),
        "lh5801" => Some(&lh5801::LH5801),
        "lh5803" => Some(&lh5801::LH5803),
        "z80" => Some(&z80::Z80),
        "z80u" => Some(&z80::Z80U),
        #[cfg(test)]
        "test8" => Some(&test8::TEST8),
        _ => None,
    }
}
