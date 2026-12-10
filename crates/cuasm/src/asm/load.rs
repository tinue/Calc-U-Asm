//! Reading the sources: includes, conditions (syntax §10), macros (syntax §11), and the
//! registration of every definition.

use std::borrow::Cow;

use super::*;

/// An open `.if` while lines are read.
pub(super) struct CondFrame {
    pub(super) span: Span,
    pub(super) word: String,
    /// The lines around the `.if` are assembled.
    pub(super) parent: bool,
    /// The current branch is assembled.
    pub(super) active: bool,
    /// A branch was taken (or the condition failed): later branches are not.
    pub(super) taken: bool,
    pub(super) seen_else: bool,
}

/// A `.macro` whose body is being read.
pub(super) struct MacroDef {
    pub(super) head: Option<MacroHead>,
    pub(super) span: Span,
    pub(super) body: Vec<(String, SourceId, u32)>,
    /// Open conditions in the body.
    pub(super) depth: i32,
    pub(super) ok: bool,
}

pub(super) struct Macro {
    /// Shared, so that an expansion takes them without a copy.
    pub(super) params: Rc<[String]>,
    /// The body lines: text, file and line.
    pub(super) body: Rc<[(String, SourceId, u32)]>,
    /// The name at the definition.
    pub(super) span: Span,
    /// Expansions so far: the N of `NAME#N.local`.
    pub(super) count: u32,
    /// Index into `Asm::macro_list`.
    pub(super) index: usize,
}

/// One expansion of a macro call. Its lines have the source id `VIRTUAL | index`.
pub(super) struct Expansion {
    pub(super) name: String,
    /// The call statement (in a file, or in an outer expansion).
    pub(super) call: Span,
    /// Expanded text, and the body line it comes from.
    pub(super) lines: Vec<(String, SourceId, u32)>,
    /// 1 for a call in a file, 2 for a call inside that expansion …
    pub(super) depth: u32,
}

/// Replaces every name token equal to a parameter with its argument, outside strings and comments; in the string of
/// a `.usage` line also inside its `{…}` values (syntax §11).
pub(super) fn substitute(text: &str, params: &[String], args: &[String]) -> String {
    let Ok(toks) = crate::lexer::lex_line(text) else { return text.to_string() };
    let usage = matches!(toks.get(crate::parser::label_end(&toks)).map(|t| &t.tok),
        Some(Tok::Ident(n)) if n.eq_ignore_ascii_case(".usage"));
    let mut out = String::new();
    let mut at = 0;
    for t in &toks {
        let a = t.col as usize - 1;
        let replaced = match &t.tok {
            Tok::Ident(n) => params.iter().position(|p| p == n).map(|k| Cow::Borrowed(args[k].as_str())),
            Tok::Str(_) if usage => Some(Cow::Owned(substitute_values(&text[a..a + t.len as usize], params, args))),
            _ => None,
        };
        if let Some(r) = replaced {
            out.push_str(&text[at..a]);
            out.push_str(&r);
            at = a + t.len as usize;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// The `{…}` values of a `.usage` string as written (with its quotes), their parameters replaced; `{{` and `}}`
/// stay braces.
fn substitute_values(quoted: &str, params: &[String], args: &[String]) -> String {
    let mut out = String::new();
    let mut rest = quoted;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..=i]);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('{') {
            out.push('{');
            rest = r;
            continue;
        }
        let Some(end) = rest.find('}') else { break };
        let (value, format) = crate::parser::split_format(&rest[..end]);
        out.push_str(&substitute(value, params, args));
        if let Some(f) = format {
            out.push(':');
            out.push_str(f);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Puts a local name (`.x`) under the global label before it; the error when there is none.
pub(super) fn qualify(scope: &Option<String>, name: &mut String, what: &str) -> Result<(), String> {
    if name.starts_with('.') {
        match scope {
            Some(s) => name.insert_str(0, s),
            None => return Err(format!("local {what} `{name}` has no global label before it")),
        }
    }
    Ok(())
}

/// Qualifies the local names of an expression; false if one has no global label before it.
pub(super) fn qualify_expr(scope: &Option<String>, e: &mut Expr, diags: &mut Diags) -> bool {
    let mut ok = true;
    e.map_syms(&mut |name, span| {
        if let Err(m) = qualify(scope, name, "name") {
            diags.error(span, m);
            ok = false;
        }
    });
    ok
}

impl Asm<'_> {
    pub(super) fn load_file(&mut self, id: SourceId, scope: &mut Option<String>) {
        let text = self.sources[id as usize].text.clone();
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        self.load_lines(id, &lines, scope);
    }

    pub(super) fn push_line(&mut self, src: SourceId, line: u32, parsed: Option<Line>) -> usize {
        let idx = self.lines.len();
        let marker = self.pending_marker.take();
        self.lines.push(FlatLine { src, line, parsed, marker, incbin: None, skipped: false, cond: None, call: false });
        idx
    }

    /// Reads lines of a file or of a macro expansion (syntax §10, §11): conditions, macro definitions and calls,
    /// includes, and every other line parsed and registered.
    pub(super) fn load_lines(&mut self, src: SourceId, lines: &[String], scope: &mut Option<String>) {
        let internal = src >= VIRTUAL;
        let mut conds: Vec<CondFrame> = Vec::new();
        let mut def: Option<MacroDef> = None;
        // Inside a `.macro` … `.endm` of a skipped block: its condition directives are not followed.
        let mut skip_def = false;
        for (n, raw) in lines.iter().enumerate() {
            let line_no = n as u32 + 1;
            let raw = raw.as_str();
            let head = Head::of(raw, internal);
            let word = head.as_ref().map(Head::lower).unwrap_or_default();

            if let Some(d) = &mut def {
                self.push_line(src, line_no, Some(Line::empty()));
                if self.def_line(d, head.as_ref(), &word, raw, src, line_no) {
                    let d = def.take().expect("a definition is open");
                    self.define_macro(d);
                }
                continue;
            }
            let active = conds.last().is_none_or(|c| c.active);
            if !active && skip_def {
                skip_def = word != ".endm";
                let idx = self.push_line(src, line_no, None);
                self.lines[idx].skipped = true;
                continue;
            }
            if let Some(h) = &head
                && COND_DIRECTIVES.contains(&word.as_str())
            {
                self.cond_line(&mut conds, h, &word, raw, src, line_no, scope);
                continue;
            }
            if !active {
                skip_def = word == ".macro";
                let idx = self.push_line(src, line_no, None);
                self.lines[idx].skipped = true;
                continue;
            }
            if let Some(h) = &head {
                if word == ".macro" && internal {
                    self.push_line(src, line_no, Some(Line::empty()));
                    self.diags.error(h.word_span(src, line_no), "a macro cannot be defined by a macro's expansion");
                    continue;
                }
                if word == ".macro" {
                    self.push_line(src, line_no, Some(Line::empty()));
                    let head = self.diags.take(parse_macro_head(h, raw, src, line_no));
                    let span = h.stmt_span(src, line_no);
                    def = Some(MacroDef { head, span, body: Vec::new(), depth: 0, ok: true });
                    continue;
                }
                if word == ".endm" {
                    self.push_line(src, line_no, Some(Line::empty()));
                    self.diags.error(h.word_span(src, line_no), "`.endm` without `.macro`");
                    continue;
                }
                if !h.is_const() && self.macros.contains_key(h.word()) {
                    self.call_line(h, raw, src, line_no, scope);
                    continue;
                }
            }
            self.plain_line(raw, src, line_no, internal, scope);
        }
        if let Some(d) = def {
            self.diags.error(d.span, "`.macro` without `.endm` in this file");
        }
        for c in conds {
            let place = if internal { "this macro body".to_string() } else { self.path_of(src, 1) };
            self.diags.error(c.span, format!("`{}` is not closed in {place}", c.word));
        }
    }

    /// A line that is not a condition, a macro definition or a call.
    pub(super) fn plain_line(
        &mut self,
        raw: &str,
        src: SourceId,
        line_no: u32,
        internal: bool,
        scope: &mut Option<String>,
    ) {
        let parsed = self.diags.take(parse_line_ext(raw, src, line_no, internal));
        let idx = self.push_line(src, line_no, parsed);
        self.register(idx, scope);

        let Some(Line { body: Body::Dir { dir, span }, .. }) = &self.lines[idx].parsed else { return };
        let span = *span;
        // Only these act at load; cloning just them spares copying every `.db` and its expressions.
        let dir = match dir {
            Dir::Include(..) | Dir::Incbin { .. } | Dir::Cpu(..) | Dir::Machine(..) | Dir::Mem(..) => dir.clone(),
            _ => return,
        };
        match dir {
            Dir::Include(_, file_span) if internal => {
                self.diags.error(file_span, "`.include` cannot be used in a macro expansion");
            }
            Dir::Include(file, file_span) => {
                if self.include_stack.len() > MAX_INCLUDE_DEPTH {
                    self.diags.error(file_span, format!("includes nested deeper than {MAX_INCLUDE_DEPTH}"));
                    return;
                }
                let path = self.path_of(src, line_no);
                // No file of that name: the built-in include, if there is one.
                match self.resolver.load(Some(&path), &file).or_else(|e| crate::builtin_include(&file).ok_or(e)) {
                    Ok(t) => {
                        if self.include_stack.contains(&t.path) {
                            self.diags.error(file_span, format!("`{}` includes itself", t.path));
                            return;
                        }
                        let child = self.add_source(t);
                        let child_path = self.sources[child as usize].path.clone();
                        let link = Include { span: file_span, path: child_path.clone(), binary: false };
                        self.includes.push(link);
                        self.pending_marker = Some(format!("; ---- {child_path} (included at line {line_no})"));
                        self.include_stack.push(child_path);
                        self.load_file(child, scope);
                        self.include_stack.pop();
                        self.pending_marker = Some(format!("; ---- back in {path}"));
                    }
                    Err(e) => self.diags.error(file_span, format!("cannot include {file}: {e}")),
                }
            }
            Dir::Incbin { path: file, path_span, .. } => {
                let path = self.path_of(src, line_no);
                match self.resolver.load_binary(Some(&path), &file) {
                    Ok((found, bytes)) => {
                        self.lines[idx].incbin = Some(bytes);
                        if src < VIRTUAL {
                            self.includes.push(Include { span: path_span, path: found, binary: true });
                        }
                    }
                    Err(e) => self.diags.error(path_span, format!("cannot read {file}: {e}")),
                }
            }
            Dir::Cpu(name, name_span) => self.set_cpu(&name, name_span, span),
            // Known at once, so that the conditions below can ask for them (`machine()`, `mem()`).
            Dir::Machine(_) if self.opts.machines.is_some() => {}
            Dir::Mem(slot, _) if self.opts.mems[slot.index()].is_some() => {}
            Dir::Machine(names) => {
                for (name, name_span) in names {
                    if let Some(e) = machine::check_name(&name) {
                        self.diags.error(name_span, e);
                    } else {
                        Self::add_name(&mut self.diags, &mut self.machines, "machine", name, name_span);
                    }
                }
            }
            Dir::Mem(slot, modules) => {
                for (module, module_span) in modules {
                    if let Some(e) = machine::check_module(slot, &module) {
                        self.diags.error(module_span, e);
                    } else {
                        Self::add_name(&mut self.diags, &mut self.mems[slot.index()], slot.name(), module, module_span);
                    }
                }
            }
            _ => {}
        }
    }

    /// Adds a `.machine` or `.mem` name, unless the directive gave it before.
    fn add_name(diags: &mut Diags, list: &mut Vec<(String, Span)>, dir: &str, name: String, span: Span) {
        match list.iter().find(|(n, _)| *n == name) {
            Some((_, prev)) => diags.push(
                Diagnostic::error(Some(span), format!("`.{dir}` names `{name}` twice"))
                    .with_note(Some(*prev), "first named here"),
            ),
            None => list.push((name, span)),
        }
    }

    // ------------------------------------------------------------------ conditions (syntax §10)

    #[allow(clippy::too_many_arguments)]
    pub(super) fn cond_line(
        &mut self,
        conds: &mut Vec<CondFrame>,
        h: &Head,
        word: &str,
        raw: &str,
        src: SourceId,
        line_no: u32,
        scope: &Option<String>,
    ) {
        let idx = self.push_line(src, line_no, Some(Line::empty()));
        let span = h.word_span(src, line_no);
        let opens = matches!(word, ".if" | ".ifdef" | ".ifndef");
        // Whether the lines around this directive are assembled: only then is it looked at closely.
        let live = if opens { conds.last().is_none_or(|c| c.active) } else { conds.last().is_none_or(|c| c.parent) };
        if !opens && conds.is_empty() {
            self.diags.error(span, format!("`{word}` without `.if`"));
            return;
        }
        if !live {
            if opens {
                conds.push(CondFrame {
                    span,
                    word: word.to_string(),
                    parent: false,
                    active: false,
                    taken: true,
                    seen_else: false,
                });
            } else if word == ".endif" {
                conds.pop();
            }
            return;
        }
        let parsed = self.diags.take(parse_cond(h, raw, src, line_no));
        if opens {
            let (active, taken) = self.decide(parsed, idx, scope);
            conds.push(CondFrame { span, word: word.to_string(), parent: true, active, taken, seen_else: false });
            return;
        }
        let top = conds.last_mut().expect("checked above");
        match word {
            ".endif" => {
                conds.pop();
            }
            ".else" => {
                if top.seen_else {
                    self.diags.error(span, "`.else` after `.else`");
                    top.active = false;
                    return;
                }
                top.seen_else = true;
                top.active = !top.taken;
                top.taken = true;
            }
            _ => {
                if top.seen_else {
                    self.diags.error(span, "`.elif` after `.else`");
                    top.active = false;
                    return;
                }
                if top.taken {
                    top.active = false;
                    return;
                }
                let (active, taken) = self.decide(parsed, idx, scope);
                let top = conds.last_mut().expect("checked above");
                (top.active, top.taken) = (active, taken);
            }
        }
    }

    /// Evaluates an `.if`, `.elif` or `.ifdef` and records the outcome on its line: whether its block is
    /// assembled, and whether the chain is decided (after an error too, so that no other branch is assembled).
    pub(super) fn decide(&mut self, parsed: Option<Cond>, idx: usize, scope: &Option<String>) -> (bool, bool) {
        let v = parsed.and_then(|c| self.cond_value(c, idx, scope));
        self.lines[idx].cond = v;
        let on = v == Some(true);
        (on, v.is_none() || on)
    }

    /// The value of a condition; None after an error (reported).
    pub(super) fn cond_value(&mut self, c: Cond, idx: usize, scope: &Option<String>) -> Option<bool> {
        let opts = self.opts;
        match c {
            Cond::Expr(mut e) => {
                if !qualify_expr(scope, &mut e, &mut self.diags) {
                    return None;
                }
                e.for_each_name(&mut |name, span| self.cond_ref(name, span));
                let selection = Selection { machines: &self.machines, mems: &self.mems };
                let cx = Ctx {
                    dollar: 0,
                    limit: Some(idx),
                    load: Some(opts.defines.as_slice()),
                    selection: Some(selection),
                };
                self.diags.take(self.syms.eval(&e, cx)).map(|v| v != 0)
            }
            Cond::Ifdef(not, mut name, span) => {
                self.diags.take(qualify(scope, &mut name, "name").map_err(|m| Diagnostic::error(Some(span), m)))?;
                self.cond_ref(&name, span);
                let defined = self.syms.is_defined(&name, Some(opts.defines.as_slice()));
                Some(defined != not)
            }
            Cond::Else | Cond::Endif => None,
        }
    }

    /// A name in a condition refers to a symbol defined above it, if any (syntax §10).
    fn cond_ref(&mut self, name: &str, span: Span) {
        if let Some(&i) = self.syms.index.get(name) {
            self.refs.push((span, RefTo::Def(i)));
        }
    }

    // ------------------------------------------------------------------ macros (syntax §11)

    /// One line of a macro definition; true at its `.endm`.
    pub(super) fn def_line(
        &mut self,
        d: &mut MacroDef,
        h: Option<&Head>,
        word: &str,
        raw: &str,
        src: SourceId,
        line: u32,
    ) -> bool {
        if let Err(e) = crate::lexer::lex_line(raw) {
            self.diags.error(Span::new(src, line, e.col, e.len), e.msg);
            d.ok = false;
            return false;
        }
        let Some(h) = h else {
            d.body.push((raw.to_string(), src, line));
            return false;
        };
        match word {
            ".endm" => {
                self.diags.take(parse_endm(h, raw, src, line));
                if d.depth > 0 {
                    self.diags.error(h.word_span(src, line), "the body's conditions are not closed: `.endif` missing");
                    d.ok = false;
                }
                return true;
            }
            ".macro" => {
                self.diags.error(h.word_span(src, line), "a macro cannot be defined inside another (`.endm` missing?)");
                d.ok = false;
            }
            ".include" => {
                self.diags.error(h.word_span(src, line), "`.include` cannot be used in a macro body");
                d.ok = false;
            }
            ".if" | ".ifdef" | ".ifndef" => d.depth += 1,
            ".endif" => {
                d.depth -= 1;
                if d.depth < 0 {
                    self.diags.error(h.word_span(src, line), "`.endif` without `.if` in this macro body");
                    d.ok = false;
                    d.depth = 0;
                }
            }
            _ => {}
        }
        d.body.push((raw.to_string(), src, line));
        false
    }

    pub(super) fn define_macro(&mut self, d: MacroDef) {
        let Some(((name, name_span), params)) = d.head else { return };
        if !d.ok {
            return;
        }
        let mut ok = self.check_macro_name(&name, name_span, "a macro");
        for (i, (p, ps)) in params.iter().enumerate() {
            ok &= self.check_macro_name(p, *ps, "a parameter");
            if params[..i].iter().any(|(q, _)| q == p) {
                self.diags.error(*ps, format!("parameter `{p}` is given twice"));
                ok = false;
            }
        }
        if !ok {
            return;
        }
        let names: Vec<String> = params.iter().map(|(p, _)| p.clone()).collect();
        if let Some(m) = self.macros.get(&name) {
            let same = *m.params == *names
                && m.body.len() == d.body.len()
                && m.body.iter().zip(&d.body).all(|(a, b)| a.0 == b.0);
            if !same {
                let first = m.span;
                self.diags.push(
                    Diagnostic::error(Some(name_span), format!("macro `{name}` is already defined, differently"))
                        .with_note(Some(first), "first defined here"),
                );
            }
            return;
        }
        let index = self.macro_list.len();
        let locals = self.body_refs(index, &names, &d.body);
        self.macro_list.push(MacroInfo { name: name.clone(), defined_at: name_span, params, locals });
        let m = Macro { params: names.into(), body: d.body.into(), span: name_span, count: 0, index };
        self.macros.insert(name, m);
    }

    /// Records the uses of names in a macro body, read as written (syntax §11): its parameters, its local labels,
    /// and every other name, looked up at the end. Returns the body's `.x:` labels.
    fn body_refs(&mut self, index: usize, params: &[String], body: &[(String, SourceId, u32)]) -> Vec<(String, Span)> {
        use crate::parser::{defines_const, label_end};
        let lexed: Vec<(Vec<crate::lexer::Token>, SourceId, u32)> = body
            .iter()
            .filter_map(|(text, src, line)| Some((crate::lexer::lex_line(text).ok()?, *src, *line)))
            .collect();
        let mut locals: Vec<(String, Span)> = Vec::new();
        for (toks, src, line) in &lexed {
            for t in toks[..label_end(toks)].iter().step_by(2) {
                if let Tok::Ident(n) = &t.tok
                    && n.starts_with('.')
                    && !locals.iter().any(|(l, _)| l == n)
                {
                    locals.push((n.clone(), Span::new(*src, *line, t.col, t.len)));
                }
            }
        }
        for (toks, src, line) in &lexed {
            let word = label_end(toks);
            let is_const = defines_const(toks, word);
            for (i, t) in toks.iter().enumerate().skip(word) {
                let Tok::Ident(n) = &t.tok else { continue };
                let span = Span::new(*src, *line, t.col, t.len);
                let to = if let Some(k) = params.iter().position(|p| p == n) {
                    RefTo::Known(Target::Param(index, k))
                } else if let Some(k) = locals.iter().position(|(l, _)| l == n) {
                    RefTo::Known(Target::MacroLocal(index, k))
                } else if n.starts_with('.') || (i == word && is_const) {
                    continue;
                } else {
                    RefTo::Name(n.clone())
                };
                self.refs.push((span, to));
            }
        }
        locals
    }

    /// A macro or parameter name may not be a mnemonic or register of the CPU.
    pub(super) fn check_macro_name(&mut self, name: &str, span: Span, what: &str) -> bool {
        let Some(c) = self.cpu else { return true };
        let clash = if c.is_mnemonic(name) {
            "a mnemonic"
        } else if c.is_register(name) {
            "a register"
        } else {
            return true;
        };
        self.diags.error(span, format!("`{name}` is {clash} of cpu {}; it cannot be {what}", c.name()));
        false
    }

    /// A line that calls a macro: its labels, then the expansion.
    pub(super) fn call_line(&mut self, h: &Head, raw: &str, src: SourceId, line_no: u32, scope: &mut Option<String>) {
        let word_col = h.toks[h.word].col as usize;
        let labels = raw.get(..word_col - 1).unwrap_or("");
        let parsed = self.diags.take(parse_line_ext(labels, src, line_no, src >= VIRTUAL));
        let idx = self.push_line(src, line_no, parsed);
        self.lines[idx].call = true;
        self.register(idx, scope);
        let index = self.macros[h.word()].index;
        self.refs.push((h.word_span(src, line_no), RefTo::Known(Target::Macro(index))));
        self.expand(h, raw, src, line_no, scope);
    }

    pub(super) fn expand(&mut self, h: &Head, raw: &str, src: SourceId, line_no: u32, scope: &Option<String>) {
        if self.expansion_stopped {
            return;
        }
        let name = h.word().to_string();
        let call = h.stmt_span(src, line_no);
        if self.exp_stack.contains(&name) {
            let chain: Vec<&str> = self.exp_stack.iter().map(String::as_str).chain([name.as_str()]).collect();
            let from = self.exp_stack.iter().position(|n| *n == name).unwrap_or(0);
            self.diags.error(call, format!("macro `{name}` calls itself: {}", chain[from..].join(" → ")));
            return;
        }
        if self.exp_stack.len() >= MAX_MACRO_DEPTH {
            self.diags.error(call, format!("macro calls nested deeper than {MAX_MACRO_DEPTH}"));
            return;
        }
        let m = &self.macros[&name];
        let (params, body) = (Rc::clone(&m.params), Rc::clone(&m.body));

        // Arguments: the text of each, local names made full in the caller's scope.
        let ranges = macro_args(h);
        if ranges.len() != params.len() {
            let takes = match params.len() {
                0 => "no arguments".to_string(),
                1 => "1 argument".to_string(),
                n => format!("{n} arguments"),
            };
            self.diags.error(call, format!("macro `{name}` takes {takes}, {} given", ranges.len()));
            return;
        }
        let mut args = Vec::with_capacity(ranges.len());
        for (k, r) in ranges.into_iter().enumerate() {
            if r.is_empty() {
                self.diags.error(call, format!("argument {} of macro `{name}` is empty", k + 1));
                return;
            }
            let mut text = String::new();
            let mut at = h.toks[r.start].col as usize - 1;
            for t in &h.toks[r.clone()] {
                let (a, b) = (t.col as usize - 1, (t.col + t.len) as usize - 1);
                text.push_str(&raw[at..a]);
                match &t.tok {
                    Tok::Ident(n) if !is_reserved_directive(n) => {
                        let mut n = n.clone();
                        if let Err(m) = qualify(scope, &mut n, "name") {
                            self.diags.error(Span::new(src, line_no, t.col, t.len), m);
                            return;
                        }
                        text.push_str(&n);
                        // In an expansion the argument's names are recorded where they are written: the outer
                        // call's arguments or the macro body.
                        self.refs.push((Span::new(src, line_no, t.col, t.len), RefTo::Name(n)));
                    }
                    _ => text.push_str(&raw[a..b]),
                }
                at = b;
            }
            args.push(text);
        }

        self.expanded_lines += body.len();
        if self.expanded_lines > MAX_EXPANDED_LINES {
            self.diags.error(call, format!("macro expansions grow beyond {MAX_EXPANDED_LINES} lines"));
            self.expansion_stopped = true;
            return;
        }
        let m = self.macros.get_mut(&name).expect("looked up above");
        m.count += 1;
        let count = m.count;

        let mut lines = Vec::with_capacity(body.len());
        for (text, bsrc, bline) in body.iter() {
            lines.push((substitute(text, &params, &args), *bsrc, *bline));
        }
        let texts: Vec<String> = lines.iter().map(|l| l.0.clone()).collect();
        let id = VIRTUAL | self.expansions.len() as SourceId;
        self.expansions.push(Expansion { name: name.clone(), call, lines, depth: self.exp_stack.len() as u32 + 1 });
        self.exp_stack.push(name.clone());
        let mut inner = Some(format!("{name}#{count}"));
        self.load_lines(id, &texts, &mut inner);
        self.exp_stack.pop();
    }

    pub(super) fn set_cpu(&mut self, name: &str, name_span: Span, span: Span) {
        let Some(c) = cpu::by_name(name) else {
            self.diags.error(name_span, unknown_cpu(name));
            return;
        };
        if let Some(prev) = self.cpu_span {
            self.diags
                .push(Diagnostic::error(Some(span), "`.cpu` is given twice").with_note(Some(prev), "first given here"));
            return;
        }
        if let Some(cur) = self.cpu
            && cur.name() != c.name()
        {
            self.diags.error(name_span, format!("`.cpu {}` disagrees with --cpu {}", c.name(), cur.name()));
            return;
        }
        self.cpu = Some(c);
        self.cpu_span = Some(span);
        let mut defined: Vec<(String, Span)> = self.macros.iter().map(|(n, m)| (n.clone(), m.span)).collect();
        defined.sort_by_key(|(_, s)| (s.source, s.line));
        for (n, s) in defined {
            if !self.check_macro_name(&n, s, "a macro") {
                self.macros.remove(&n);
            }
        }
    }

    /// Makes local names full and records the line's symbol definitions.
    pub(super) fn register(&mut self, idx: usize, scope: &mut Option<String>) {
        let Some(mut line) = self.lines[idx].parsed.take() else { return };
        // In an expansion every `.x` belongs to the expansion: a label there starts no scope.
        let starts_scope = self.lines[idx].src < VIRTUAL;
        let mut labels = Vec::new();
        for mut l in std::mem::take(&mut line.labels) {
            if l.name.starts_with('.') {
                if let Err(m) = qualify(scope, &mut l.name, "label") {
                    self.diags.error(l.span, m);
                    continue;
                }
                self.define(idx, &l.name, SymbolKind::Local, l.span, None, None);
            } else {
                if starts_scope {
                    *scope = Some(l.name.clone());
                }
                self.define(idx, &l.name, SymbolKind::Label, l.span, None, None);
            }
            labels.push(l);
        }
        line.labels = labels;

        match &mut line.body {
            Body::Empty => {}
            Body::Const { name, name_span, expr, bank, default } => {
                qualify_expr(scope, expr, &mut self.diags);
                if let Some(b) = bank {
                    qualify_expr(scope, b, &mut self.diags);
                }
                let ok = qualify(scope, name, "constant").map_err(|m| self.diags.error(*name_span, m)).is_ok();
                if let Some(&(_, v)) = self.opts.defines.iter().rev().find(|(n, _)| n == name) {
                    self.syms.used_defines.get_mut().insert(name.clone());
                    if *default {
                        *expr = Expr { kind: ExprKind::Num(v), span: expr.span };
                    } else {
                        self.diags
                            .error(*name_span, format!("-D {name} cannot override `{name} = …`; declare it with `?=`"));
                    }
                }
                if ok {
                    let (name, span, expr, bank) = (name.clone(), *name_span, expr.clone(), bank.clone());
                    self.define(idx, &name, SymbolKind::Const, span, Some(expr), bank);
                }
            }
            Body::Insn { ops, .. } => {
                for op in ops {
                    op.for_each_expr_mut(&mut |e| {
                        qualify_expr(scope, e, &mut self.diags);
                    });
                }
            }
            Body::Dir { dir, .. } => {
                let mut q = |e: &mut Expr| {
                    qualify_expr(scope, e, &mut self.diags);
                };
                match dir {
                    Dir::Case(a, b) => {
                        q(a);
                        q(b);
                    }
                    Dir::Org(e) | Dir::Phase(e) | Dir::Assert(e, _) | Dir::Entry(e) => q(e),
                    Dir::Usage(parts) => parts.iter_mut().for_each(|p| {
                        if let UsagePart::Value { expr, .. } = p {
                            q(expr)
                        }
                    }),
                    Dir::Bank { opts, .. } => opts.iter_mut().for_each(|o| q(&mut o.value)),
                    Dir::Incbin { offset, len, .. } => {
                        offset.iter_mut().chain(len.iter_mut()).for_each(q);
                    }
                    Dir::Db(items) => items.iter_mut().for_each(|i| {
                        if let DataItem::Expr(e) = i {
                            q(e)
                        }
                    }),
                    Dir::Dw(es) | Dir::Breakpoint(es) => es.iter_mut().for_each(q),
                    Dir::Ds(n, fill) => {
                        q(n);
                        fill.iter_mut().for_each(q);
                    }
                    Dir::Cpu(..) | Dir::Machine(..) | Dir::Mem(..) | Dir::Dephase | Dir::Include(..) => {}
                }
            }
        }
        // A file's statement: its names are uses where they are written (a macro body's are recorded with its
        // definition, an argument's at the call).
        let refs = &mut self.refs;
        line.for_each_expr(&mut |e| e.for_each_name(&mut |n, s| refs.push((s, RefTo::Name(n.to_string())))));
        self.lines[idx].parsed = Some(line);
    }

    pub(super) fn define(
        &mut self,
        stmt: usize,
        name: &str,
        kind: SymbolKind,
        span: Span,
        expr: Option<Expr>,
        bank_expr: Option<Expr>,
    ) {
        let bare = name.rsplit('.').next().unwrap_or(name);
        if let Some(c) = self.cpu
            && c.is_register(bare)
        {
            self.diags.error(span, format!("`{bare}` is a register of cpu {}; it cannot be a symbol", c.name()));
            return;
        }
        if let Some(&i) = self.syms.index.get(name) {
            let d = &mut self.syms.defs[i];
            if kind == SymbolKind::Const
                && d.kind == SymbolKind::Const
                && let Some(e) = expr
            {
                d.dups.push((stmt, e, span));
                self.refs.push((span, RefTo::Def(i)));
                return;
            }
            let first = d.span;
            self.diags.push(
                Diagnostic::error(Some(span), format!("`{name}` is already defined"))
                    .with_note(Some(first), "first defined here"),
            );
            return;
        }
        self.syms.index.insert(name.to_string(), self.syms.defs.len());
        self.syms.defs.push(SymDef {
            name: name.to_string(),
            kind,
            stmt,
            span,
            label: None,
            label_bank: None,
            label_bank_name: None,
            expr,
            bank_expr,
            dollar: None,
            dups: Vec::new(),
            cache: Cell::new(None),
            busy: Cell::new(false),
        });
    }
}
