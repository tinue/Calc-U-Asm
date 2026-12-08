//! `calcu-asm-debug` JSON, version 1 (PLAN §6). One record per line of output, so diffs stay readable.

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

pub(crate) fn debug_json(
    a: &Assembly,
    files: &[String],
    loadables: &[Option<crate::LoadableFile>],
    source_paths: Option<&[String]>,
) -> String {
    let mut out = String::from("{\n");
    let _ = writeln!(out, "  \"format\": \"calcu-asm-debug\",");
    let _ = writeln!(out, "  \"version\": 1,");
    let _ = writeln!(out, "  \"tool\": {},", str(&format!("cuasm {}", crate::VERSION)));
    let _ = writeln!(out, "  \"cpu\": {},", opt_str(a.cpu.as_deref()));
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
                // Only when a loadable file is written, so sources without `.machine` keep their JSON.
                let loadable = match loadables.get(i) {
                    Some(Some(l)) => format!(
                        ", \"loadable\": {{\"file\": {}, \"format\": {}, \"header_len\": {}}}",
                        str(&l.file),
                        str(&l.format),
                        opt_num(l.header_len)
                    ),
                    _ => String::new(),
                };
                format!(
                    "{{\"bank\": {}, \"number\": {}, \"file\": {file}, \"start\": {}, \"size\": {}, \"md5\": \"{}\"{loadable}}}",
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
