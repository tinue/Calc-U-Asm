//! The passes.
//!
//! - **load**: read the main source and its includes into one flat list of lines (one statement each), make
//!   local names full, register every symbol definition, pick the CPU.
//! - **pass 1**: sizes (from shapes), addresses, outputs, labels. Values needed here must be defined earlier.
//! - **pass 2**: evaluate and encode, write the bytes.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use crate::cpu::{self, Cpu, Endian, Env, InsnError, fit_byte, fit_word, fmt_hex};
use crate::diag::{Diagnostic, Diags, Note, SourceId, Span};
use crate::expr::{BinOp, Expr, ExprKind, Func, Operand, UnOp};
use crate::lexer::Tok;
use crate::parser::{
    Body, COND_DIRECTIVES, Cond, DataItem, Dir, Head, Line, MacroHead, UsagePart, is_reserved_directive, macro_args,
    parse_cond, parse_endm, parse_line_ext, parse_macro_head,
};
use crate::{
    ADDRESS_LIMIT, Assembly, Include, LineRecord, MacroInfo, Options, Output, Phase, Reference, Resolver, Row,
    SourceFile, Symbol, SymbolKind, Target, machine,
};

mod load;
mod pass1;
mod pass2;
mod symbols;

use load::*;
pub(crate) use symbols::eval_constant;
use symbols::*;

const MAX_INCLUDE_DEPTH: usize = 32;
const MAX_MACRO_DEPTH: usize = 32;
const MAX_EXPANDED_LINES: usize = 1_000_000;
/// Source ids from here on name a macro expansion (`Asm::expansions`), whose lines are its expanded text.
pub(crate) const VIRTUAL: SourceId = 1 << 31;

struct FlatLine {
    src: SourceId,
    line: u32,
    /// None when the line did not parse (its error is already reported).
    parsed: Option<Line>,
    marker: Option<String>,
    /// `.incbin` contents, read during load.
    incbin: Option<Vec<u8>>,
    /// A line of a branch not taken (syntax §10).
    skipped: bool,
    /// A condition's value, 0 or 1, when it was evaluated.
    cond: Option<bool>,
    /// The line calls a macro: its expansion follows.
    call: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Placed {
    /// Pass 1 accepted the statement (else pass 2 skips it).
    ok: bool,
    out: usize,
    load: u32,
    run: u32,
    size: u32,
}

#[derive(Default)]
struct OutState {
    name: Option<String>,
    opened_at: Option<Span>,
    /// The first `.org` in the output.
    first_org: Option<Span>,
    size: Option<u32>,
    fill: u8,
    base: Option<u32>,
    number: Option<i64>,
    /// Location counter (load address).
    lc: u32,
    /// Written ranges: start -> (end, statement).
    written: BTreeMap<u32, (u32, usize)>,
    /// Final placement: (start, end) after pass 1, None when the output has no bytes.
    range: Option<(u32, u32)>,
    /// Index into Assembly::outputs.
    final_index: Option<usize>,
}

/// What a recorded use of a name stands for, until [`Asm::finish`] knows the symbols.
enum RefTo {
    /// Looked up at the end: a symbol, else a macro.
    Name(String),
    /// A symbol definition (index into `Symbols::defs`): a condition's name, which only counts if defined above it.
    Def(usize),
    Known(Target),
}

struct OpenPhase {
    load: u32,
    run: u32,
    span: Span,
    out: usize,
}

struct Asm<'a> {
    opts: &'a Options,
    resolver: &'a mut dyn Resolver,
    sources: Vec<SourceFile>,
    source_index: HashMap<String, SourceId>,
    /// The byte offset of each line of each source, so a line's text is found without scanning the file.
    line_starts: Vec<Vec<usize>>,
    lines: Vec<FlatLine>,
    syms: Symbols,
    diags: Diags,
    cpu: Option<&'static dyn Cpu>,
    cpu_span: Option<Span>,
    /// `.machine`: each name and where it stands, in source order.
    machines: Vec<(String, Span)>,
    /// `.mem`, `.mem1`, `.mem2` (by `Slot::index`): each module and where it stands, in source order.
    mems: [Vec<(String, Span)>; 3],
    /// `.entry`: the run address and the directive, set in pass 2.
    entry: Option<(u32, Span)>,
    /// `bank()` of the `.entry` symbol, when it has one.
    entry_bank: Option<i64>,
    /// `.usage`: the lines with their values, and each directive, set in pass 2.
    usage: Vec<(String, Span)>,
    /// `.breakpoint`: each address with its bank, and its directive, set in pass 2.
    breakpoints: Vec<crate::Breakpoint>,
    // pass 1
    outs: Vec<OutState>,
    cur: usize,
    phase: Option<OpenPhase>,
    phases: Vec<Phase>,
    layout: Vec<Placed>,
    first_bytes: Option<Span>,
    // load
    include_stack: Vec<String>,
    pending_marker: Option<String>,
    incbin_slice: HashMap<usize, (usize, usize)>,
    macros: HashMap<String, Macro>,
    expansions: Vec<Expansion>,
    /// The macros being expanded, outermost first.
    exp_stack: Vec<String>,
    expanded_lines: usize,
    /// The expansion limit was reached: no more expansions.
    expansion_stopped: bool,
    // for the editor
    macro_list: Vec<MacroInfo>,
    /// Every use as found; those inside an expansion are dropped when the assembly is finished.
    refs: Vec<(Span, RefTo)>,
    includes: Vec<Include>,
}

pub(crate) fn assemble(main: &str, resolver: &mut dyn Resolver, opts: &Options) -> Assembly {
    let mut a = Asm {
        opts,
        resolver,
        sources: Vec::new(),
        source_index: HashMap::new(),
        line_starts: Vec::new(),
        lines: Vec::new(),
        syms: Symbols::default(),
        diags: Diags::new(opts.max_errors),
        cpu: None,
        cpu_span: None,
        machines: Vec::new(),
        mems: Default::default(),
        entry: None,
        entry_bank: None,
        usage: Vec::new(),
        breakpoints: Vec::new(),
        outs: vec![OutState { fill: 0xFF, ..Default::default() }],
        cur: 0,
        phase: None,
        phases: Vec::new(),
        layout: Vec::new(),
        first_bytes: None,
        include_stack: Vec::new(),
        pending_marker: None,
        incbin_slice: HashMap::new(),
        macros: HashMap::new(),
        expansions: Vec::new(),
        exp_stack: Vec::new(),
        expanded_lines: 0,
        expansion_stopped: false,
        macro_list: Vec::new(),
        refs: Vec::new(),
        includes: Vec::new(),
    };
    if let Some(name) = &opts.cpu {
        match cpu::by_name(name) {
            Some(c) => a.cpu = Some(c),
            None => a.diags.push(Diagnostic::error(None, cpu::unknown(name))),
        }
    }
    a.given_names();
    match a.resolver.load(None, main) {
        Ok(text) => {
            let id = a.add_source(text);
            let mut scope = None;
            a.include_stack.push(a.sources[id as usize].path.clone());
            a.load_file(id, &mut scope);
            a.check_given_names();
            a.pass1();
            let (outputs, rows, records) = a.pass2();
            a.finish(outputs, rows, records)
        }
        Err(e) => {
            a.diags.push(Diagnostic::error(None, format!("cannot read {main}: {e}")));
            a.finish(Vec::new(), Vec::new(), Vec::new())
        }
    }
}

/// The names `flag` gives, each once, that `check` finds nothing wrong with; given, not written: no place in a source.
fn given(
    diags: &mut Diags,
    names: &[String],
    flag: &str,
    check: impl Fn(&str) -> Option<String>,
) -> Vec<(String, Span)> {
    let mut list: Vec<(String, Span)> = Vec::new();
    for n in names {
        match check(n) {
            Some(e) => diags.push(Diagnostic::error(None, format!("{flag}: {e}"))),
            None if !list.iter().any(|(m, _)| m == n) => list.push((n.clone(), Span::new(0, 0, 0, 0))),
            None => {}
        }
    }
    list
}

impl<'a> Asm<'a> {
    /// `--machine` and `--mem…` in place of the source's directives: known before its first line, so that its
    /// conditions see them; the directives they replace are left aside (asm/load.rs).
    fn given_names(&mut self) {
        let opts = self.opts;
        if let Some(names) = &opts.machines {
            self.machines = given(&mut self.diags, names, "--machine", machine::check_name);
        }
        for slot in machine::Slot::ALL {
            if let Some(names) = &opts.mems[slot.index()] {
                let flag = format!("--{}", slot.name());
                self.mems[slot.index()] = given(&mut self.diags, names, &flag, |n| machine::check_module(slot, n));
            }
        }
    }

    /// After loading, when the CPU is known: the given machines go with it, the given modules with the machines.
    fn check_given_names(&mut self) {
        if self.opts.machines.is_some() {
            for (n, _) in &self.machines {
                if let Some(e) = machine::check(n, self.cpu.map(|c| c.name())) {
                    self.diags.push(Diagnostic::error(None, format!("--machine: {e}")));
                }
            }
        }
        for slot in machine::Slot::ALL {
            let Some(modules) = self.opts.mems[slot.index()].as_ref().filter(|m| !m.is_empty()) else { continue };
            let errors: Vec<String> = match self.slot_without_machine(slot) {
                Some(e) => vec![e],
                None => modules.iter().filter_map(|m| self.module_without_machine(slot, m)).collect(),
            };
            for e in errors {
                self.diags.push(Diagnostic::error(None, format!("--{}: {e}", slot.name())));
            }
        }
    }

    /// Why no machine named has `slot`, or None.
    pub(super) fn slot_without_machine(&self, slot: machine::Slot) -> Option<String> {
        let hosts = machine::with_slot(slot);
        if self.machines.iter().any(|(m, _)| hosts.contains(&m.as_str())) {
            return None;
        }
        let hosts: Vec<String> = hosts.iter().map(|h| format!("`{h}`")).collect();
        Some(format!("`.{}` needs `.machine` {}", slot.name(), hosts.join(" or ")))
    }

    /// Why `module` fits `slot` in no machine named, or None.
    pub(super) fn module_without_machine(&self, slot: machine::Slot, module: &str) -> Option<String> {
        machine::check_fit(slot, module, self.machines.iter().map(|(m, _)| m.as_str()))
    }

    fn add_source(&mut self, t: crate::SourceText) -> SourceId {
        if let Some(&id) = self.source_index.get(&t.path) {
            return id;
        }
        let id = self.sources.len() as SourceId;
        self.source_index.insert(t.path.clone(), id);
        let starts = std::iter::once(0).chain(t.text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        self.line_starts.push(starts);
        self.sources.push(SourceFile::new(id, t.path, t.text));
        id
    }

    /// The path a line's `.include` and `.incbin` are found from: its file, or for an expanded line the file of the
    /// macro's body.
    fn path_of(&self, src: SourceId, line: u32) -> String {
        let src = if src >= VIRTUAL {
            self.expansions[(src - VIRTUAL) as usize].lines.get(line as usize - 1).map(|l| l.1).unwrap_or(0)
        } else {
            src
        };
        self.sources.get(src as usize).map(|s| s.path.clone()).unwrap_or_default()
    }

    /// The text of a line of a file or of an expansion.
    fn line_text(&self, src: SourceId, line: u32) -> &str {
        if src >= VIRTUAL {
            let e = &self.expansions[(src - VIRTUAL) as usize];
            return e.lines.get(line as usize - 1).map(|l| l.0.as_str()).unwrap_or("");
        }
        let text = &self.sources[src as usize].text;
        let starts = &self.line_starts[src as usize];
        let Some(&a) = starts.get(line as usize - 1) else { return "" };
        let b = starts.get(line as usize).copied().unwrap_or(text.len());
        // As `str::lines`: without the `\n`, and without a `\r` before it.
        let l = &text[a..b];
        l.strip_suffix('\n').map_or(l, |l| l.strip_suffix('\r').unwrap_or(l))
    }

    /// The outermost expansion a line belongs to.
    fn root_expansion(&self, mut src: SourceId) -> Option<usize> {
        if src < VIRTUAL {
            return None;
        }
        loop {
            let i = (src - VIRTUAL) as usize;
            src = self.expansions[i].call.source;
            if src < VIRTUAL {
                return Some(i);
            }
        }
    }

    /// The call line in a file a place in an expansion stands for.
    fn place(&self, mut s: Span) -> Span {
        while s.source >= VIRTUAL {
            s = self.expansions[(s.source - VIRTUAL) as usize].call;
        }
        s
    }

    /// A place in an expansion as the source has it: the call line, and a note per level (syntax §8).
    fn resolve(&self, mut s: Span) -> (Span, Vec<Note>) {
        let mut notes = Vec::new();
        while s.source >= VIRTUAL {
            let e = &self.expansions[(s.source - VIRTUAL) as usize];
            if let Some((_, bsrc, bline)) = e.lines.get(s.line as usize - 1) {
                let text = self.line_text(*bsrc, *bline);
                let at = match Head::of(text, false) {
                    Some(h) => {
                        let first = &h.toks[0];
                        let last = h.toks.last().unwrap_or(first);
                        Span::new(*bsrc, *bline, first.col, last.col + last.len - first.col)
                    }
                    None => {
                        let col = text.len() - text.trim_start().len() + 1;
                        Span::new(*bsrc, *bline, col as u32, text.trim().len().max(1) as u32)
                    }
                };
                let what = if notes.is_empty() { "in macro" } else { "called from macro" };
                notes.push(Note { span: Some(at), message: format!("{what} `{}`", e.name) });
            }
            s = e.call;
        }
        (s, notes)
    }

    fn span_text(&self, s: Span) -> &str {
        let line = self.line_text(s.source, s.line);
        let a = (s.col as usize - 1).min(line.len());
        let b = (a + s.len as usize).min(line.len());
        line.get(a..b).unwrap_or("")
    }
}
