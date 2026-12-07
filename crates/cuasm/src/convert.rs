//! `cuasm convert`: rewrites a source in an old assembler's dialect into cuasm syntax (PLAN §8.2).
//!
//! A converter covers the subset of its dialect that the corpora and user programs use, and refuses the rest
//! with a line and column, so nothing is converted by guess. Comments are kept verbatim, and so is the column of
//! each comment wherever the converted code still fits in front of it. One line in gives one line out, so line
//! numbers do not move.
//!
//! sc61: a file with an `ORG` is a program and gets `.cpu sc61860`; one without is an include (sc61 assembles no
//! byte before an `ORG`), whose program gives the CPU, since cuasm takes `.cpu` once.

/// A refusal or a remark, at a 1-based line and column of the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvertMessage {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

impl std::fmt::Display for ConvertMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.col, self.message)
    }
}

/// The converted text and the remarks worth reading (nothing was refused).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub text: String,
    pub warnings: Vec<ConvertMessage>,
}

/// The dialects `convert` knows, by `--from` name.
pub const DIALECTS: [&str; 1] = ["sc61"];

/// Converts `text` from the dialect `from`. On refusal, every refused line is reported.
pub fn convert(from: &str, text: &str) -> Result<Conversion, Vec<ConvertMessage>> {
    match from {
        "sc61" => sc61(text),
        "sdas" | "zasm" => Err(vec![ConvertMessage {
            line: 0,
            col: 0,
            message: format!(
                "converting from {from} arrives with milestone {}",
                if from == "sdas" { "M2" } else { "M3" }
            ),
        }]),
        _ => Err(vec![ConvertMessage {
            line: 0,
            col: 0,
            message: format!("unknown dialect `{from}`; known: {}", DIALECTS.join(", ")),
        }]),
    }
}

// ---------------------------------------------------------------- sc61

/// sc61's names that differ from the Ref CSV's, and what cuasm calls them.
const SC61_ALIASES: [(&str, &str); 9] = [
    ("rst", "data"),
    ("mvwp", "data"),
    ("readm", "mvmp"),
    ("read", "ldpc"),
    ("case", "dtc"),
    ("case2", "dtc"),
    ("set", "ptc"),
    ("case1", "ptc"),
    // sc61 assembles CPID to D6, which is TSID (PC-1403-Ref: CPID is D7). Keep the bytes.
    ("cpid", "tsid"),
];

/// sc61's mnemonics (its own table, SC61860.h of Rev 0.04), lower case.
const SC61_MNEMONICS: &str = "lii lij lia lib ix dx iy dy mvw exw mvb exb adn sbn adw sbw lidp lidl lip liq adb sbb \
     mvwd exwd mvbd exbd srw slw film fild ldp ldq ldr clra ixl dxl iys dys jrnzp jrnzm jrncp jrncm jrp jrm loop stp \
     stq str push rst data mvwp rtn jrzp jrzm jrcp jrcm inci deci inca deca adm sbm anma orma inck deck incm decm ina \
     nopw wait cup incp decp std mvdm readm mvmp mvmd read ldpc ldd swp ldm sl pop outa outf anim orim tsim cpim ania \
     oria tsia cpia case case2 test cdn adim sbim liih adia sbia call jp case1 set ptc halt jpnz jpnc jpz jpc lp incj \
     decj incb decb adcm sbcm tsma cpma incl decl incn decn inb nopt sc rc sr anid orid tsid cpid leave exab exam outb \
     outc cal";

struct Line<'a> {
    no: u32,
    errors: &'a mut Vec<ConvertMessage>,
    warnings: &'a mut Vec<ConvertMessage>,
}

impl Line<'_> {
    fn refuse(&mut self, col: usize, msg: impl Into<String>) {
        self.errors.push(ConvertMessage { line: self.no, col: col as u32 + 1, message: msg.into() });
    }
    fn warn(&mut self, col: usize, msg: impl Into<String>) {
        self.warnings.push(ConvertMessage { line: self.no, col: col as u32 + 1, message: msg.into() });
    }
}

/// The byte offset of the comment's `;`, outside character literals and strings.
fn comment_start(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (c, quote) {
            ('\'' | '"', None) => quote = Some(c),
            (_, Some(q)) if c == q => quote = None,
            (';', None) => return Some(i),
            _ => {}
        }
    }
    None
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Converts an sc61 operand list (`at` is its column). Each operand is terms joined by `+` and `-`; a term is a
/// name, a number (`$hex`, `&hex`, `&Bbin`, decimal) or a character `'c'`, optionally with sc61's `.H` / `.L`
/// (high / low byte). Everything else is refused: sc61 computes in 16 bits with its own precedence, so anything
/// richer is not converted by guess.
///
/// In `DB` (`db`), an item that is a whole string, `"…"` or `'…'` of one character or more, is its bytes as written
/// (sc61 has no escapes); it becomes a cuasm string.
fn sc61_operands(s: &str, at: usize, db: bool, ln: &mut Line) -> Option<String> {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut expect_term = true;
    let mut ok = true;
    while i < b.len() {
        let c = b[i];
        let col = at + i;
        if c == ' ' || c == '\t' {
            out.push(c);
            i += 1;
            continue;
        }
        if !expect_term {
            match c {
                '+' | '-' => expect_term = true,
                ',' => expect_term = true,
                _ => {
                    ln.refuse(col, format!("`{c}` is not converted from sc61 (only `+`, `-` between terms)"));
                    return None;
                }
            }
            out.push(c);
            i += 1;
            continue;
        }
        // A term, after an optional sign.
        if c == '-' || c == '+' {
            out.push(c);
            i += 1;
            continue;
        }
        let start = i;
        let item_start = out.trim_end().is_empty() || out.trim_end().ends_with(',');
        if db && item_start && (c == '"' || c == '\'') {
            if let Some(len) = b[i + 1..].iter().position(|&q| q == c) {
                let end = i + 1 + len; // the closing quote
                let mut next = end + 1;
                while next < b.len() && (b[next] == ' ' || b[next] == '\t') {
                    next += 1;
                }
                let whole_item = next == b.len() || b[next] == ',';
                if whole_item && len >= 1 && !(c == '\'' && len == 1) {
                    out.push('"');
                    for (k, &ch) in b[i + 1..end].iter().enumerate() {
                        match ch {
                            '\\' => out.push_str("\\\\"),
                            '"' => out.push_str("\\\""),
                            ' '..='~' => out.push(ch),
                            '\t' => out.push_str("\\t"),
                            _ if ch.is_ascii() => out.push_str(&format!("\\x{:02X}", ch as u32)),
                            _ => {
                                ln.refuse(
                                    at + i + 1 + k,
                                    format!("`{ch}` is not ASCII: sc61's bytes for it are not known"),
                                );
                                return None;
                            }
                        }
                    }
                    out.push('"');
                    i = end + 1;
                    expect_term = false;
                    continue;
                }
            }
        }
        let term = if is_ident_start(c) {
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            b[start..i].iter().collect::<String>()
        } else if c == '$' || c == '&' {
            i += 1;
            let binary = c == '&' && i < b.len() && (b[i] == 'B' || b[i] == 'b');
            if binary {
                i += 1;
            }
            let ds = i;
            while i < b.len() && b[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let digits: String = b[ds..i].iter().collect();
            let good = !digits.is_empty()
                && if binary {
                    digits.chars().all(|d| d == '0' || d == '1')
                } else {
                    digits.chars().all(|d| d.is_ascii_hexdigit())
                };
            if !good {
                ln.refuse(col, format!("`{}` is not an sc61 number", b[start..i].iter().collect::<String>()));
                return None;
            }
            format!("{}{digits}", if binary { "0b" } else { "0x" })
        } else if c.is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let digits: String = b[start..i].iter().collect();
            if !digits.chars().all(|d| d.is_ascii_digit()) {
                ln.refuse(col, format!("`{digits}` is not an sc61 number"));
                return None;
            }
            let trimmed = digits.trim_start_matches('0');
            if trimmed.is_empty() { "0".to_string() } else { trimmed.to_string() }
        } else if c == '\'' {
            if i + 2 < b.len() && b[i + 2] == '\'' && b[i + 1] != '\\' && b[i + 1] != '\'' && b[i + 1].is_ascii() {
                i += 3;
                b[start..i].iter().collect()
            } else {
                ln.refuse(col, "only a one-character literal `'c'` is converted from sc61");
                return None;
            }
        } else {
            ln.refuse(col, format!("`{c}` is not converted from sc61"));
            ok = false;
            break;
        };
        // sc61's byte selectors.
        if i + 1 < b.len() && b[i] == '.' {
            let f = match b[i + 1] {
                'H' | 'h' => "hi",
                'L' | 'l' => "lo",
                x => {
                    ln.refuse(at + i, format!("sc61 `.{x}` is not converted (only .H and .L)"));
                    return None;
                }
            };
            out.push_str(&format!("{f}({term})"));
            i += 2;
        } else {
            out.push_str(&term);
        }
        expect_term = false;
    }
    if ok && expect_term && !b.iter().all(|c| c.is_whitespace()) {
        ln.refuse(at + b.len(), "an operand is missing");
        return None;
    }
    ok.then_some(out)
}

fn sc61(text: &str) -> Result<Conversion, Vec<ConvertMessage>> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut out: Vec<String> = Vec::new();
    // `.cpu sc61860` goes on the first empty line before any code, so that line numbers stay; else on top.
    let mut cpu_line: Option<usize> = None;
    let mut seen_code = false;
    let mut has_org = false;
    let mnemonics: Vec<&str> = SC61_MNEMONICS.split_whitespace().collect();

    for (n, raw) in text.lines().enumerate() {
        let mut ln = Line { no: n as u32 + 1, errors: &mut errors, warnings: &mut warnings };
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let (code, comment) = match comment_start(raw) {
            Some(c) => (&raw[..c], &raw[c..]),
            None => (raw, ""),
        };
        if code.trim().is_empty() {
            if !seen_code && cpu_line.is_none() && raw.trim().is_empty() {
                cpu_line = Some(out.len());
            }
            out.push(raw.to_string());
            continue;
        }
        seen_code = true;

        // Label: anything that starts in column 1.
        let mut pos = 0;
        let mut label = String::new();
        if !code.starts_with([' ', '\t']) {
            let end = code.find([' ', '\t']).unwrap_or(code.len());
            label = code[..end].to_string();
            pos = end;
            let name = label.trim_end_matches(':');
            if name.is_empty() || !name.starts_with(is_ident_start) || !name.chars().all(is_ident) {
                ln.refuse(0, format!("`{label}` is not an sc61 label"));
                out.push(raw.to_string());
                continue;
            }
        }
        let ws1_end = pos + code[pos..].len() - code[pos..].trim_start().len();
        let ws1 = &code[pos..ws1_end];
        let rest = &code[ws1_end..];
        let op_end = rest.find([' ', '\t']).unwrap_or(rest.len());
        let op = &rest[..op_end];
        let after_op = &rest[op_end..];
        let ws2_len = after_op.len() - after_op.trim_start().len();
        let ws2 = &after_op[..ws2_len];
        let operands = after_op[ws2_len..].trim_end();
        let ops_col = ws1_end + op_end + ws2_len;
        let op_col = ws1_end;
        let upper = op.to_ascii_uppercase();
        let lower = op.to_ascii_lowercase();

        let conv = |ln: &mut Line| sc61_operands(operands, ops_col, false, ln);
        // (head, mnemonic or directive, operands); the head is the label, or the name of an `EQU`.
        let parts: Option<(String, &str, String)> = if op.is_empty() {
            Some((label.clone(), "", String::new()))
        } else {
            match upper.trim_start_matches('#') {
                "EQU" => {
                    let name = label.trim_end_matches(':');
                    if name.is_empty() {
                        ln.refuse(op_col, "`EQU` without a name");
                        None
                    } else {
                        conv(&mut ln).map(|o| (name.to_string(), "=", o))
                    }
                }
                "ORG" => {
                    has_org = true;
                    conv(&mut ln).map(|o| (label.clone(), ".org", o))
                }
                "DB" => sc61_operands(operands, ops_col, true, &mut ln).map(|o| (label.clone(), ".db", o)),
                "DW" => conv(&mut ln).map(|o| (label.clone(), ".dw", o)),
                "DL" => conv(&mut ln).map(|o| (label.clone(), ".case", o)),
                "INCLUDE" => {
                    let f = operands.trim().trim_start_matches('(').trim_end_matches(')').trim().trim_matches('"');
                    if f.is_empty() || f.contains(['"', '\\']) {
                        ln.refuse(ops_col, "`INCLUDE` needs a file name");
                        None
                    } else {
                        ln.warn(op_col, format!("{f} is included: convert it as well"));
                        Some((label.clone(), ".include", format!("\"{f}\"")))
                    }
                }
                // sc61's IF takes a value (non-zero assembles), no label; it has no ELIF, IFDEF or macros.
                d @ ("IF" | "ELSE" | "ENDIF") if !label.is_empty() => {
                    ln.refuse(0, format!("sc61 `{d}` takes no label"));
                    None
                }
                "IF" => conv(&mut ln).map(|o| (String::new(), ".if", o)),
                d @ ("ELSE" | "ENDIF") if !operands.is_empty() => {
                    ln.refuse(ops_col, format!("sc61 `{d}` takes no operand"));
                    None
                }
                "ELSE" => Some((String::new(), ".else", String::new())),
                "ENDIF" => Some((String::new(), ".endif", String::new())),
                d @ ("START" | "DS" | "INCBIN" | "LIST" | "NOLIST" | "EJECT") => {
                    ln.refuse(op_col, format!("sc61 `{d}` is not converted"));
                    None
                }
                _ if mnemonics.contains(&lower.as_str()) => {
                    let m = SC61_ALIASES.iter().find(|(a, _)| *a == lower).map_or(lower.as_str(), |(_, b)| b);
                    if lower == "cpid" {
                        ln.warn(op_col, "sc61 assembles CPID as D6, which is TSID: written as `tsid` (CPID is D7)");
                    }
                    conv(&mut ln).map(|o| (label.clone(), m, o))
                }
                _ => {
                    ln.refuse(op_col, format!("`{op}` is not an sc61 instruction or directive"));
                    None
                }
            }
        };
        let Some((head, new_op, new_ops)) = parts else {
            out.push(raw.to_string());
            continue;
        };
        // Same columns as the input where the text fits: the operands, then the comment.
        let width = |s: &str| s.chars().count();
        let mut line = format!("{head}{ws1}{new_op}");
        if !new_ops.is_empty() {
            let col = width(&code[..ops_col]);
            let pad = if new_op == "=" { width(ws2) } else { col.saturating_sub(width(&line)).max(1) };
            line.push_str(&" ".repeat(pad));
            line.push_str(&new_ops);
        }
        let line = line.trim_end().to_string();
        if comment.is_empty() {
            out.push(line);
        } else {
            let col = width(code);
            let pad = col.saturating_sub(width(&line)).max(1);
            out.push(format!("{line}{}{comment}", " ".repeat(pad)));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    if has_org {
        let cpu = "        .cpu     sc61860".to_string();
        match cpu_line {
            Some(i) => out[i] = cpu,
            None => out.insert(0, cpu),
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    Ok(Conversion { text, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(s: &str) -> String {
        convert("sc61", s).unwrap_or_else(|e| panic!("{e:?}")).text
    }

    fn refused(s: &str) -> String {
        convert("sc61", s).expect_err("should be refused")[0].to_string()
    }

    #[test]
    fn corpus_lines() {
        let src = [
            "; header",
            "",
            "X4000            EQU $4000",
            "",
            "        ORG $0000",
            "RESET:          WAIT  $E0                 ; 0000 4EE0    ",
            "                JRZM  L0008               ; 0016 390F",
            "\tCASE1 4,L52FA                 ; 52E7  7A0452FA   dispatch",
            "\tCASE2                         ; 52EB  69",
            "\tDL    $23,L537A",
            "\tDW    FN_STRS          ; default",
            "L491A:",
            "                DB    $43,$42                             ; 0900 CB",
            "                MVWP",
        ];
        let want = [
            "; header",
            "        .cpu     sc61860",
            "X4000            = 0x4000",
            "",
            "        .org 0x0000",
            "RESET:          wait  0xE0                ; 0000 4EE0    ",
            "                jrzm  L0008               ; 0016 390F",
            "\tptc   4,L52FA                 ; 52E7  7A0452FA   dispatch",
            "\tdtc                           ; 52EB  69",
            "\t.case 0x23,L537A",
            "\t.dw   FN_STRS          ; default",
            "L491A:",
            "                .db   0x43,0x42                           ; 0900 CB",
            "                data",
        ];
        assert_eq!(conv(&src.join("\n")), want.join("\n") + "\n");
    }

    #[test]
    fn numbers_and_selectors() {
        assert_eq!(
            conv("\tLIA &1F\n\tLIA &B101\n\tLIA 007\n\tLIA X.H\n\tLIB X.L+1\n\tLIA 'A'"),
            ["\tlia 0x1F", "\tlia 0b101", "\tlia 7", "\tlia hi(X)", "\tlib lo(X)+1", "\tlia 'A'"].join("\n") + "\n"
        );
    }

    #[test]
    fn refusals() {
        assert_eq!(refused("\tLIA 2*3"), "1:7: `*` is not converted from sc61 (only `+`, `-` between terms)");
        assert_eq!(refused("\tLIA (1)"), "1:6: `(` is not converted from sc61");
        assert_eq!(refused("\tLIA X.N"), "1:7: sc61 `.N` is not converted (only .H and .L)");
        assert_eq!(refused("L1: IF X"), "1:1: sc61 `IF` takes no label");
        assert_eq!(refused("\tENDIF X"), "1:8: sc61 `ENDIF` takes no operand");
        assert_eq!(refused("\tFOO 1"), "1:2: `FOO` is not an sc61 instruction or directive");
        assert_eq!(refused("\tLIA $G1"), "1:6: `$G1` is not an sc61 number");
        assert_eq!(refused("\tLIA \"A\""), "1:6: `\"` is not converted from sc61");
        assert_eq!(refused("\tDB \"A\"+1"), "1:5: `\"` is not converted from sc61");
        assert_eq!(refused("\tDB 'it''s'"), "1:5: only a one-character literal `'c'` is converted from sc61");
        assert_eq!(refused("\tDB \"\""), "1:5: `\"` is not converted from sc61");
        assert_eq!(refused("\tDB \"Ä\""), "1:6: `Ä` is not ASCII: sc61's bytes for it are not known");
        assert_eq!(refused("\tLIA 1+"), "1:8: an operand is missing");
        assert_eq!(refused("1X: RTN"), "1:1: `1X:` is not an sc61 label");
    }

    #[test]
    fn conditions() {
        assert_eq!(
            conv("\tIF   DEBUG\n\tLIA  1\n\tELSE\n\tLIA  $02 ; two\n\tENDIF\n"),
            "\t.if  DEBUG\n\tlia  1\n\t.else\n\tlia  0x02 ; two\n\t.endif\n"
        );
    }

    #[test]
    fn db_strings_are_their_bytes() {
        assert_eq!(
            conv("TXT:\tDB \"HELLO; WORLD\",0 ; c\n\tDB 'say \"hi\"','A', \"a\\\\b\""),
            ["TXT:\t.db \"HELLO; WORLD\",0 ; c", "\t.db \"say \\\"hi\\\"\",'A', \"a\\\\\\\\b\"",].join("\n") + "\n"
        );
    }

    #[test]
    fn cpu_only_in_a_program() {
        // An include (no ORG) takes its program's CPU: cuasm refuses a second `.cpu`.
        assert_eq!(conv("; inc\n\nX EQU 1\n"), "; inc\n\nX = 1\n");
        assert_eq!(conv("\tORG $8000\n\tRTN\n"), "        .cpu     sc61860\n\t.org 0x8000\n\trtn\n");
    }

    #[test]
    fn cpid_keeps_its_bytes() {
        let c = convert("sc61", "\tCPID 1").unwrap();
        assert_eq!(c.text, "\ttsid 1\n");
        assert_eq!(c.warnings[0].message, "sc61 assembles CPID as D6, which is TSID: written as `tsid` (CPID is D7)");
    }
}
