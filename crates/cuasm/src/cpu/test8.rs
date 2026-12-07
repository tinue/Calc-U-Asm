//! A small invented CPU for the core's tests: enough shapes to exercise sizes, relative jumps,
//! registers and indirect operands, without depending on a real table.
//!
//! | form           | bytes            |
//! |----------------|------------------|
//! | `nop`          | 00               |
//! | `ld a, imm`    | 01 imm8          |
//! | `ld a, (addr)` | 02 lo hi         |
//! | `jp addr`      | 03 lo hi         |
//! | `jr addr`      | 04 rel8 (from the next instruction) |

use super::{Cpu, Endian, Env, InsnError};
use crate::expr::Operand;

pub struct Test8;
pub static TEST8: Test8 = Test8;

fn is_a(op: &Operand) -> bool {
    matches!(op, Operand::Expr(e) if e.as_sym().is_some_and(|s| s.eq_ignore_ascii_case("a")))
}

impl Cpu for Test8 {
    fn name(&self) -> &'static str {
        "test8"
    }
    fn endian(&self) -> Endian {
        Endian::Little
    }
    fn is_register(&self, ident: &str) -> bool {
        ident.eq_ignore_ascii_case("a")
    }
    fn mnemonics(&self) -> Vec<&'static str> {
        vec!["jp", "jr", "ld", "nop"]
    }
    fn registers(&self) -> Vec<&'static str> {
        vec!["a"]
    }
    fn size(&self, mnem: &str, ops: &[Operand]) -> Result<u32, InsnError> {
        match (mnem, ops) {
            ("nop", []) => Ok(1),
            ("ld", [a, Operand::Expr(_)]) if is_a(a) => Ok(2),
            ("ld", [a, Operand::Indirect(..)]) if is_a(a) => Ok(3),
            ("jp", [Operand::Expr(_)]) => Ok(3),
            ("jr", [Operand::Expr(_)]) => Ok(2),
            ("nop" | "ld" | "jp" | "jr", _) => Err(InsnError::At(None, format!("bad operands for `{mnem}`"))),
            _ => Err(InsnError::Unknown),
        }
    }
    fn encode(&self, mnem: &str, ops: &[Operand], env: &mut dyn Env, out: &mut Vec<u8>) -> Result<(), InsnError> {
        let word = |v: i64, span| {
            if (-32768..=65535).contains(&v) {
                Ok([(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8])
            } else {
                Err(InsnError::At(Some(span), format!("{v} does not fit in a word")))
            }
        };
        match (mnem, ops) {
            ("nop", []) => out.push(0),
            ("ld", [_, Operand::Expr(e)]) => {
                let v = env.eval(e)?;
                if !(-128..=255).contains(&v) {
                    return Err(InsnError::At(Some(e.span), format!("{v} does not fit in a byte")));
                }
                out.extend([1, v as u8]);
            }
            ("ld", [_, Operand::Indirect(e, _)]) => {
                out.push(2);
                out.extend(word(env.eval(e)?, e.span)?);
            }
            ("jp", [Operand::Expr(e)]) => {
                out.push(3);
                out.extend(word(env.eval(e)?, e.span)?);
            }
            ("jr", [Operand::Expr(e)]) => {
                let d = env.eval(e)? - (env.pc() + 2);
                if !(-128..=127).contains(&d) {
                    return Err(InsnError::At(Some(e.span), format!("jump target out of range ({d:+})")));
                }
                out.extend([4, d as u8]);
            }
            _ => return Err(InsnError::Unknown),
        }
        Ok(())
    }
}
