//! Splits one source line into tokens. Columns are 1-based byte offsets.
//!
//! One literal form per base (syntax §2.3): decimal, `0x…`, `0b…`, `'c'` and `"…"`. Other assemblers'
//! forms (`$7C01`, `7C01H`, `%1010`, `&7C`, sdas `.`) are errors that name cuasm's.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum P {
    Colon,
    Comma,
    LParen,
    RParen,
    Hash,
    Assign,
    QAssign,
    At,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Shl,
    Shr,
    Lt,
    Le,
    Gt,
    Ge,
    EqEq,
    Ne,
    Amp,
    Caret,
    Pipe,
    AndAnd,
    OrOr,
    Question,
    Tilde,
    Bang,
}

impl P {
    pub fn text(self) -> &'static str {
        match self {
            P::Colon => ":",
            P::Comma => ",",
            P::LParen => "(",
            P::RParen => ")",
            P::Hash => "#",
            P::Assign => "=",
            P::QAssign => "?=",
            P::At => "@",
            P::Plus => "+",
            P::Minus => "-",
            P::Star => "*",
            P::Slash => "/",
            P::Percent => "%",
            P::Shl => "<<",
            P::Shr => ">>",
            P::Lt => "<",
            P::Le => "<=",
            P::Gt => ">",
            P::Ge => ">=",
            P::EqEq => "==",
            P::Ne => "!=",
            P::Amp => "&",
            P::Caret => "^",
            P::Pipe => "|",
            P::AndAnd => "&&",
            P::OrOr => "||",
            P::Question => "?",
            P::Tilde => "~",
            P::Bang => "!",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tok {
    /// A name: symbol, mnemonic, register, `.directive`, `.local`, `Global.local`.
    Ident(String),
    Num(i64),
    Char(i64),
    Str(Vec<u8>),
    /// `$`, the current address.
    Dollar,
    Punct(P),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    pub col: u32,
    pub len: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    pub col: u32,
    pub len: u32,
    pub msg: String,
}

fn err<T>(start: usize, end: usize, msg: impl Into<String>) -> Result<T, LexError> {
    Err(LexError { col: start as u32 + 1, len: (end.max(start + 1) - start) as u32, msg: msg.into() })
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Tokens of one line, up to its comment.
pub fn lex_line(line: &str) -> Result<Vec<Token>, LexError> {
    lex_line_ext(line, false)
}

/// `internal`: a line of a macro expansion, where names may hold an expansion's scope (`delay#3.loop`).
pub fn lex_line_ext(line: &str, internal: bool) -> Result<Vec<Token>, LexError> {
    let s = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b' ' || c == b'\t' || c == b'\r' || c == b'\x0c' {
            i += 1;
            continue;
        }
        if c == b';' {
            break;
        }
        let start = i;
        let tok = if is_ident_start(c) || (c == b'.' && s.get(i + 1).is_some_and(|&n| is_ident_start(n))) {
            i = lex_ident(s, i, internal)?;
            let mut name = line[start..i].to_string();
            // Z80 `af'`: the shadow register pair, not a character literal.
            if name.eq_ignore_ascii_case("af") && s.get(i) == Some(&b'\'') {
                i += 1;
                name.push('\'');
            }
            Tok::Ident(name)
        } else if c.is_ascii_digit() {
            if let Some(e) = amp_hex(line, i) {
                return Err(e);
            }
            let (v, end) = lex_number(line, i)?;
            i = end;
            Tok::Num(v)
        } else if c == b'\'' {
            let (v, end) = lex_char(s, i)?;
            i = end;
            Tok::Char(v)
        } else if c == b'"' {
            let (v, end) = lex_string(s, i)?;
            i = end;
            Tok::Str(v)
        } else if c == b'$' {
            if let Some(&n) = s.get(i + 1)
                && n.is_ascii_hexdigit()
            {
                let mut j = i + 1;
                while j < s.len() && (s[j].is_ascii_hexdigit() || s[j] == b'_') {
                    j += 1;
                }
                if j >= s.len() || !is_ident_char(s[j]) {
                    return err(i, j, format!("hex is written 0x{} here; `$` is the current address", &line[i + 1..j]));
                }
            }
            i += 1;
            Tok::Dollar
        } else if c == b'.' {
            return err(i, i + 1, "the current address is `$` here (sdas `.`)");
        } else {
            let two = if i + 1 < s.len() { &s[i..i + 2] } else { &s[i..i + 1] };
            let (p, n) = match two {
                b"<<" => (P::Shl, 2),
                b">>" => (P::Shr, 2),
                b"<=" => (P::Le, 2),
                b">=" => (P::Ge, 2),
                b"==" => (P::EqEq, 2),
                b"!=" => (P::Ne, 2),
                b"&&" => (P::AndAnd, 2),
                b"||" => (P::OrOr, 2),
                b"?=" => (P::QAssign, 2),
                _ => (
                    match c {
                        b':' => P::Colon,
                        b',' => P::Comma,
                        b'(' => P::LParen,
                        b')' => P::RParen,
                        b'#' => P::Hash,
                        b'=' => P::Assign,
                        b'@' => P::At,
                        b'+' => P::Plus,
                        b'-' => P::Minus,
                        b'*' => P::Star,
                        b'/' => P::Slash,
                        b'%' => P::Percent,
                        b'<' => P::Lt,
                        b'>' => P::Gt,
                        b'&' => P::Amp,
                        b'^' => P::Caret,
                        b'|' => P::Pipe,
                        b'?' => P::Question,
                        b'~' => P::Tilde,
                        b'!' => P::Bang,
                        _ => {
                            let ch = line[i..].chars().next().unwrap_or('?');
                            return err(i, i + ch.len_utf8(), format!("unexpected character `{ch}`"));
                        }
                    },
                    1,
                ),
            };
            i += n;
            Tok::Punct(p)
        };
        out.push(Token { tok, col: start as u32 + 1, len: (i - start) as u32 });
    }
    Ok(out)
}

/// `name`, `.local`, `Global.local`: at most one dot after the first character.
fn lex_ident(s: &[u8], start: usize, internal: bool) -> Result<usize, LexError> {
    let mut i = start;
    if s[i] == b'.' {
        i += 1;
    }
    while i < s.len() && is_ident_char(s[i]) {
        i += 1;
    }
    if internal && s[start] != b'.' && s.get(i) == Some(&b'#') && s.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
    }
    if s[start] != b'.' && i < s.len() && s[i] == b'.' {
        if s.get(i + 1).is_some_and(|&n| is_ident_start(n)) {
            i += 1;
            while i < s.len() && is_ident_char(s[i]) {
                i += 1;
            }
        } else {
            return err(start, i + 1, "a name cannot end in `.`");
        }
    }
    if i < s.len() && s[i] == b'.' {
        return err(start, i + 1, "a name has at most one `.`: `Global.local`");
    }
    Ok(i)
}

/// `&7C`: another assembler's hex whose digits are no decimal number, so the parser never sees its `&`. In
/// `MASK&7C` the `&` joins two operands, and `7C` alone is wrong.
fn amp_hex(line: &str, digits: usize) -> Option<LexError> {
    let s = line.as_bytes();
    let amp = digits.checked_sub(1).filter(|&a| s[a] == b'&')?;
    if amp > 0 && (is_ident_char(s[amp - 1]) || matches!(s[amp - 1], b')' | b'\'' | b'"' | b'$' | b'&')) {
        return None;
    }
    let word = &line[digits..digits + s[digits..].iter().take_while(|&&c| is_ident_char(c)).count()];
    if !word.bytes().all(|c| c.is_ascii_hexdigit())
        || word.bytes().all(|c| c.is_ascii_digit())
        || lex_number(line, digits).is_ok()
    {
        return None;
    }
    err::<()>(amp, digits + word.len(), format!("hex is written 0x{word} here (not `&{word}`)")).err()
}

fn lex_number(line: &str, start: usize) -> Result<(i64, usize), LexError> {
    let s = line.as_bytes();
    let mut end = start;
    while end < s.len() && is_ident_char(s[end]) {
        end += 1;
    }
    let word = &line[start..end];
    let lower = word.to_ascii_lowercase();
    let (digits, radix) = if let Some(rest) = lower.strip_prefix("0x") {
        (rest.to_string(), 16)
    } else if let Some(rest) = lower.strip_prefix("0b") {
        (rest.to_string(), 2)
    } else {
        (lower.clone(), 10)
    };
    let clean: String = digits.chars().filter(|&c| c != '_').collect();
    let valid = !clean.is_empty() && clean.chars().all(|c| c.is_digit(radix));
    // `_` only between two digits (syntax §3).
    if valid && (digits.starts_with('_') || digits.ends_with('_') || digits.contains("__")) {
        return err(start, end, format!("`_` goes between two digits: `1_000` (not `{word}`)"));
    }
    if !valid {
        if radix == 10
            && let Some(h) = lower.strip_suffix('h')
            && !h.is_empty()
            && h.chars().all(|c| c.is_ascii_hexdigit())
        {
            let h = h.trim_start_matches('0');
            return err(
                start,
                end,
                format!("hex is written 0x{} here (not `{word}`)", if h.is_empty() { "0" } else { h }.to_uppercase()),
            );
        }
        return err(start, end, format!("invalid number `{word}`"));
    }
    match u64::from_str_radix(&clean, radix) {
        Ok(v) if v <= i64::MAX as u64 => Ok((v as i64, end)),
        _ => err(start, end, format!("number `{word}` is too large")),
    }
}

/// One character of a char or string literal: (byte, next index).
fn lex_escape(s: &[u8], i: usize, quote: u8) -> Result<(u8, usize), LexError> {
    let c = s[i];
    if c == b'\\' {
        let Some(&e) = s.get(i + 1) else {
            return err(i, i + 1, "unfinished escape");
        };
        let v = match e {
            b'\\' => b'\\',
            b'"' => b'"',
            b'\'' => b'\'',
            b'0' => 0,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'x' => {
                let hex = s.get(i + 2..i + 4).filter(|h| h.iter().all(|c| c.is_ascii_hexdigit()));
                let Some(hex) = hex else {
                    return err(i, (i + 4).min(s.len()), "`\\x` needs two hex digits");
                };
                let v = u8::from_str_radix(std::str::from_utf8(hex).unwrap_or("00"), 16).unwrap_or(0);
                return Ok((v, i + 4));
            }
            _ => return err(i, i + 2, format!("unknown escape `\\{}`", e as char)),
        };
        return Ok((v, i + 2));
    }
    if c == quote {
        return err(i, i + 1, "empty character literal");
    }
    if !(0x20..0x7f).contains(&c) {
        return err(i, i + 1, "only printable ASCII here; write other bytes as \\xNN");
    }
    Ok((c, i + 1))
}

fn lex_char(s: &[u8], start: usize) -> Result<(i64, usize), LexError> {
    if start + 1 >= s.len() {
        return err(start, start + 1, "unfinished character literal");
    }
    let (v, i) = lex_escape(s, start + 1, b'\'')?;
    if s.get(i) != Some(&b'\'') {
        return err(start, i, "a character literal holds one character: `'A'`; strings are `\"…\"`");
    }
    Ok((v as i64, i + 1))
}

fn lex_string(s: &[u8], start: usize) -> Result<(Vec<u8>, usize), LexError> {
    let mut i = start + 1;
    let mut out = Vec::new();
    loop {
        match s.get(i) {
            None => return err(start, s.len(), "unfinished string"),
            Some(b'"') => return Ok((out, i + 1)),
            Some(_) => {
                let (v, n) = lex_escape(s, i, 0)?;
                out.push(v);
                i = n;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        lex_line(s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    fn lex_err(s: &str) -> String {
        lex_line(s).unwrap_err().msg
    }

    #[test]
    fn numbers() {
        assert_eq!(
            toks("23 1_000 0x7C01 0b1010_0101"),
            vec![Tok::Num(23), Tok::Num(1000), Tok::Num(0x7C01), Tok::Num(0xA5)]
        );
        assert_eq!(lex_err("7C01H"), "hex is written 0x7C01 here (not `7C01H`)");
        assert_eq!(lex_err("0FFH"), "hex is written 0xFF here (not `0FFH`)");
        assert_eq!(lex_err("$7C01"), "hex is written 0x7C01 here; `$` is the current address");
        assert_eq!(lex_err(".db &7C"), "hex is written 0x7C here (not `&7C`)");
        assert_eq!(lex_err("lda (&7C01)"), "hex is written 0x7C01 here (not `&7C01`)");
        let e = lex_line(".db 1, &7C01").unwrap_err();
        assert_eq!((e.col, e.len), (8, 5));
        // A binary `&`, and digits that are no hex either.
        for (s, word) in [("MASK&7C", "7C"), ("(A)&7C", "7C"), ("1 && 7C", "7C"), ("1 &&7C", "7C"), ("&7G", "7G")] {
            assert_eq!(lex_err(s), format!("invalid number `{word}`"), "{s}");
        }
        assert_eq!(toks("&70"), vec![Tok::Punct(P::Amp), Tok::Num(70)]);
        assert_eq!(lex_err("12AB"), "invalid number `12AB`");
        assert_eq!(lex_err("0x"), "invalid number `0x`");
        // `_` only between two digits.
        assert_eq!(toks("0xFF_FF 0b1_0 1_0_0"), vec![Tok::Num(0xFFFF), Tok::Num(2), Tok::Num(100)]);
        for bad in ["0x_FF", "1__0", "100_", "0b1_", "0xF__F"] {
            assert_eq!(lex_err(bad), format!("`_` goes between two digits: `1_000` (not `{bad}`)"));
        }
        assert_eq!(lex_err("99999999999999999999"), "number `99999999999999999999` is too large");
    }

    #[test]
    fn dollar_and_dot() {
        assert_eq!(toks("$-TEXT"), vec![Tok::Dollar, Tok::Punct(P::Minus), Tok::Ident("TEXT".into())]);
        assert_eq!(toks("$+3"), vec![Tok::Dollar, Tok::Punct(P::Plus), Tok::Num(3)]);
        assert_eq!(lex_err("X = . - 3"), "the current address is `$` here (sdas `.`)");
    }

    #[test]
    fn names() {
        assert_eq!(
            toks(".loop: COPY.loop .org"),
            vec![
                Tok::Ident(".loop".into()),
                Tok::Punct(P::Colon),
                Tok::Ident("COPY.loop".into()),
                Tok::Ident(".org".into())
            ]
        );
        assert_eq!(
            toks("ex af, af'"),
            vec![Tok::Ident("ex".into()), Tok::Ident("af".into()), Tok::Punct(P::Comma), Tok::Ident("af'".into())]
        );
        assert_eq!(lex_err("A.b.c"), "a name has at most one `.`: `Global.local`");
    }

    #[test]
    fn strings_and_chars() {
        assert_eq!(
            toks(r#"'A' '\n' '\x1B' "COUNT\0""#),
            vec![Tok::Char(65), Tok::Char(10), Tok::Char(27), Tok::Str(b"COUNT\0".to_vec())]
        );
        assert_eq!(toks("';'"), vec![Tok::Char(59)]);
        assert_eq!(toks(r#""a;b" ; comment"#), vec![Tok::Str(b"a;b".to_vec())]);
        assert!(lex_err("'AB'").starts_with("a character literal holds one"));
        assert_eq!(lex_err(r#""abc"#), "unfinished string");
        assert_eq!(lex_err(r#""\q""#), "unknown escape `\\q`");
    }

    #[test]
    fn operators() {
        assert_eq!(
            toks("<< >> <= >= == != && || ?= ?"),
            vec![
                Tok::Punct(P::Shl),
                Tok::Punct(P::Shr),
                Tok::Punct(P::Le),
                Tok::Punct(P::Ge),
                Tok::Punct(P::EqEq),
                Tok::Punct(P::Ne),
                Tok::Punct(P::AndAnd),
                Tok::Punct(P::OrOr),
                Tok::Punct(P::QAssign),
                Tok::Punct(P::Question)
            ]
        );
    }

    #[test]
    fn columns() {
        let t = lex_line("START:  lp  XREG").unwrap();
        assert_eq!((t[0].col, t[0].len), (1, 5));
        assert_eq!((t[2].col, t[2].len), (9, 2));
        assert_eq!(lex_line("  é").unwrap_err().col, 3);
    }
}
