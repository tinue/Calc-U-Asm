//! `calcu-asm-debug` JSON, version 1. One record per line of output, so diffs stay readable.

use std::fmt::Write as _;

use crate::{Assembly, md5};

/// `s` as a JSON string, quotes included.
pub fn str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn opt_str(s: Option<&str>) -> String {
    s.map(str).unwrap_or_else(|| "null".into())
}

fn opt_num<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map(|v| v.to_string()).unwrap_or_else(|| "null".into())
}

fn array(out: &mut String, key: &str, items: Vec<String>, last: bool) {
    let comma = if last { "" } else { "," };
    if items.is_empty() {
        let _ = writeln!(out, "  {}: []{comma}", str(key));
        return;
    }
    let _ = writeln!(out, "  {}: [", str(key));
    let n = items.len();
    for (i, it) in items.into_iter().enumerate() {
        let _ = writeln!(out, "    {it}{}", if i + 1 < n { "," } else { "" });
    }
    let _ = writeln!(out, "  ]{comma}");
}

/// `["a", "b"]` on one line.
fn inline<'s>(items: impl IntoIterator<Item = &'s str>) -> String {
    format!("[{}]", items.into_iter().map(str).collect::<Vec<_>>().join(", "))
}

/// `{"mem": [...], "mem1": [...], "mem2": [...]}`, the slots a directive names only.
fn mem_object(a: &Assembly) -> String {
    let slots: Vec<String> =
        a.named_mems().map(|(s, l)| format!("{}: {}", str(s.name()), inline(l.iter().map(String::as_str)))).collect();
    format!("{{{}}}", slots.join(", "))
}

pub(crate) fn debug_json(a: &Assembly, files: &[String], source_paths: Option<&[String]>) -> String {
    let mut out = String::from("{\n");
    let _ = writeln!(out, "  \"format\": \"calcu-asm-debug\",");
    let _ = writeln!(out, "  \"version\": 1,");
    let _ = writeln!(out, "  \"tool\": {},", str(&format!("cuasm {}", crate::VERSION)));
    let _ = writeln!(out, "  \"cpu\": {},", opt_str(a.cpu.as_deref()));
    // The program's metadata, for a loader that has only this record (the debugger's in-memory load).
    let _ = writeln!(out, "  \"machines\": {},", inline(a.machines.iter().map(String::as_str)));
    let _ = writeln!(out, "  \"mem\": {},", mem_object(a));
    let _ = writeln!(out, "  \"entry\": {},", opt_num(a.entry.map(|(e, _)| e)));
    let _ = writeln!(out, "  \"entry_bank\": {},", opt_num(a.entry_bank));
    let _ = writeln!(out, "  \"usage\": {},", inline(a.usage.iter().map(|(u, _)| u.as_str())));
    let breakpoints: Vec<String> =
        a.breakpoints.iter().map(|b| format!("{{\"value\": {}, \"bank\": {}}}", b.addr, opt_num(b.bank))).collect();
    let _ = writeln!(out, "  \"breakpoints\": [{}],", breakpoints.join(", "));
    array(
        &mut out,
        "sources",
        a.sources
            .iter()
            .map(|s| {
                let path = source_paths.and_then(|p| p.get(s.id as usize)).unwrap_or(&s.path);
                format!("{{\"id\": {}, \"path\": {}, \"md5\": \"{}\"}}", s.id, str(path), s.md5)
            })
            .collect(),
        false,
    );
    array(
        &mut out,
        "outputs",
        a.outputs
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let file = opt_str(files.get(i).map(String::as_str));
                format!(
                    "{{\"bank\": {}, \"number\": {}, \"file\": {file}, \"start\": {}, \"size\": {}, \"md5\": \"{}\"}}",
                    opt_str(o.bank.as_deref()),
                    opt_num(o.number),
                    o.start,
                    o.bytes.len(),
                    md5::hex(&o.bytes)
                )
            })
            .collect(),
        false,
    );
    let _ = writeln!(out, "  \"lines_fields\": [\"output\", \"run_addr\", \"len\", \"source\", \"line\", \"col\"],");
    array(
        &mut out,
        "lines",
        a.lines
            .iter()
            .map(|l| {
                format!("[{}, {}, {}, {}, {}, {}]", l.output, l.run, l.len, l.span.source, l.span.line, l.span.col)
            })
            .collect(),
        false,
    );
    array(
        &mut out,
        "phases",
        a.phases
            .iter()
            .map(|p| {
                format!("{{\"output\": {}, \"load\": {}, \"run\": {}, \"size\": {}}}", p.output, p.load, p.run, p.size)
            })
            .collect(),
        false,
    );
    array(
        &mut out,
        "symbols",
        a.symbols
            .iter()
            .map(|s| {
                format!(
                    "{{\"name\": {}, \"value\": {}, \"bank\": {}, \"output\": {}, \"kind\": \"{}\", \"source\": {}, \"line\": {}}}",
                    str(&s.name),
                    s.value,
                    opt_num(s.bank),
                    opt_num(s.output),
                    s.kind.as_str(),
                    s.defined_at.source,
                    s.defined_at.line
                )
            })
            .collect(),
        true,
    );
    out.push_str("}\n");
    out
}
