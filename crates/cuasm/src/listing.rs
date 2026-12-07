//! The readable listing (PLAN §6): fixed columns, every source line, includes and banks marked, symbols at the end.

use std::borrow::Cow;
use std::fmt::Write as _;

use crate::{Assembly, Symbol, fmt_value};

const BYTES_PER_ROW: usize = 4;

fn hex_bytes(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

pub(crate) fn listing(a: &Assembly) -> String {
    let mut out = String::new();
    let main = a.sources.first().map(|s| s.path.as_str()).unwrap_or("-");
    let cpu = a.cpu.as_deref().unwrap_or("-");
    let _ = writeln!(out, "cuasm {}   {main}   cpu {cpu}", crate::VERSION);
    let _ = writeln!(out);

    let phased = !a.phases.is_empty();
    let aw = if phased { 9 } else { 4 };
    let bw = BYTES_PER_ROW * 3 - 1;
    let lw = a.rows.iter().map(|r| r.line).max().unwrap_or(1).to_string().len().max(4);
    let blank_left = " ".repeat(2 + lw + 2 + aw + 2 + bw + 2);
    let _ = writeln!(out, "  {:>lw$}  {:<aw$}  {:<bw$}  Source", "Line", "Addr", "Bytes");

    let addr = |load: u32, run: u32| {
        if load != run { format!("{load:04X}>{run:04X}") } else { format!("{load:04X}") }
    };
    let texts: Vec<Vec<&str>> = a.sources.iter().map(|s| s.text.lines().collect()).collect();
    let mut last_out: Option<usize> = None;
    for r in &a.rows {
        if let Some((o, _, _)) = r.addr
            && last_out != Some(o)
        {
            if last_out.is_some() || a.outputs[o].bank.is_some() {
                let name = a.outputs[o].bank.as_deref().unwrap_or("main");
                let _ = writeln!(out, "{blank_left}; ==== bank {name}");
            }
            last_out = Some(o);
        }
        if let Some(m) = &r.marker {
            let _ = writeln!(out, "{blank_left}{m}");
        }
        // A macro expansion's line: no line number, its text after a `+` per level (syntax §11).
        let (line_col, text) = match &r.expansion {
            Some((t, depth)) => (String::new(), format!("{} {}", "+".repeat(*depth as usize), t.trim())),
            None => (
                r.line.to_string(),
                texts[r.src as usize].get(r.line as usize - 1).copied().unwrap_or("").trim_end().to_string(),
            ),
        };
        let addr_col = if r.skipped {
            "skip".to_string()
        } else {
            r.addr.filter(|_| !r.hide_addr).map(|(_, l, ru)| addr(l, ru)).unwrap_or_default()
        };
        // A fill shows one row of its byte, and how many more there are.
        let (bytes, more): (Cow<[u8]>, usize) = match r.fill {
            Some((b, n)) => {
                (vec![b; (n as usize).min(BYTES_PER_ROW)].into(), (n as usize).saturating_sub(BYTES_PER_ROW))
            }
            None => (r.bytes.as_slice().into(), 0),
        };
        let first = &bytes[..bytes.len().min(BYTES_PER_ROW)];
        let bytes_col = match (r.value, r.cond) {
            (Some(v), _) => format!("={}", fmt_value(v)),
            (None, Some(c)) => format!("={}", c as u8),
            (None, None) => hex_bytes(first),
        };
        let _ = writeln!(out, "  {line_col:>lw$}  {addr_col:<aw$}  {bytes_col:<bw$}  {text}");
        trim_line_end(&mut out);
        if let Some((_, load, run)) = r.addr {
            for (k, chunk) in bytes.chunks(BYTES_PER_ROW).enumerate().skip(1) {
                let off = (k * BYTES_PER_ROW) as u32;
                let _ = writeln!(out, "  {:>lw$}  {:<aw$}  {}", "", addr(load + off, run + off), hex_bytes(chunk));
            }
        }
        if more > 0 {
            let _ = writeln!(out, "  {:>lw$}  {:<aw$}  … {more} more", "", "");
        }
    }

    if !a.symbols.is_empty() {
        let nw = a.symbols.iter().map(|s| s.name.len()).max().unwrap_or(4).max(4);
        let value = |s: &Symbol| match s.bank {
            Some(b) => format!("{b:X}:{}", fmt_value(s.value)),
            None => fmt_value(s.value),
        };
        let vw = a.symbols.iter().map(|s| value(s).len()).max().unwrap_or(4);
        let mut by_name: Vec<&Symbol> = a.symbols.iter().collect();
        by_name.sort_by(|x, y| x.name.cmp(&y.name));
        let mut by_addr = by_name.clone();
        by_addr.sort_by(|x, y| (x.bank, x.value).cmp(&(y.bank, y.value)).then(x.name.cmp(&y.name)));
        for (title, list) in [("Symbols by name", by_name), ("Symbols by value", by_addr)] {
            let _ = writeln!(out, "\n{title}");
            for s in list {
                let src = &a.sources[s.defined_at.source as usize].path;
                let _ = writeln!(
                    out,
                    "  {:<nw$}  {:>vw$}  {:<5}  {src}:{}",
                    s.name,
                    value(s),
                    s.kind.as_str(),
                    s.defined_at.line
                );
            }
        }
    }
    out
}

fn trim_line_end(s: &mut String) {
    // The last line written ends in "\n"; drop the padding before it.
    if s.ends_with('\n') {
        s.pop();
        let t = s.trim_end_matches(' ').len();
        s.truncate(t);
        s.push('\n');
    }
}
