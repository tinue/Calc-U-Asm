//! Pass 1: sizes from shapes, addresses, outputs and banks, labels.

use super::*;

impl Asm<'_> {
    pub(super) fn run_now(&self) -> u32 {
        let lc = self.outs[self.cur].lc;
        match &self.phase {
            Some(p) => p.run.wrapping_add(lc.wrapping_sub(p.load)),
            None => lc,
        }
    }

    pub(super) fn eval1(&mut self, e: &Expr, stmt: usize) -> Option<i64> {
        let cx = Ctx { dollar: self.run_now() as i64, limit: Some(stmt), load: None };
        self.diags.take(self.syms.eval(e, cx))
    }

    /// A pass-1 value that must lie in `lo..=hi`.
    pub(super) fn eval1_in(&mut self, e: &Expr, stmt: usize, lo: i64, hi: i64, what: &str) -> Option<i64> {
        let v = self.eval1(e, stmt)?;
        if (lo..=hi).contains(&v) {
            Some(v)
        } else {
            self.diags.error(e.span, format!("{what} {} is outside {}..{}", fmt_hex(v), fmt_hex(lo), fmt_hex(hi)));
            None
        }
    }

    pub(super) fn stmt_span(&self, i: usize) -> Span {
        let l = &self.lines[i];
        match &l.parsed {
            Some(Line { body: Body::Insn { span, .. } | Body::Dir { span, .. }, .. }) => *span,
            Some(Line { body: Body::Const { name_span, .. }, .. }) => *name_span,
            Some(Line { labels, .. }) if !labels.is_empty() => labels[0].span,
            _ => Span::new(l.src, l.line, 1, 1),
        }
    }

    /// Places `size` bytes at the location counter; false when they do not fit.
    pub(super) fn emit(&mut self, i: usize, size: u32, span: Span) -> bool {
        let run = self.run_now();
        let o = &mut self.outs[self.cur];
        let load = o.lc;
        let end = load as u64 + size as u64;
        if end > ADDRESS_LIMIT as u64 || run as u64 + size as u64 > ADDRESS_LIMIT as u64 {
            self.diags.error(span, format!("{size} bytes at 0x{load:04X} go beyond 0xFFFF"));
            return false;
        }
        let end = end as u32;
        if size > 0 {
            if let Some((&s, &(e, by))) = o.written.range(..end).next_back()
                && e > load
            {
                let at = s.max(load);
                let by_span = self.stmt_span(by);
                self.diags.push(
                    Diagnostic::error(
                        Some(span),
                        format!("bytes at 0x{at:04X} overwrite bytes already written (line {})", by_span.line),
                    )
                    .with_note(Some(by_span), "written here"),
                );
                return false;
            }
            let o = &mut self.outs[self.cur];
            o.written.insert(load, (end, i));
            o.lc = end;
            self.first_bytes.get_or_insert(span);
        }
        true
    }

    pub(super) fn pass1(&mut self) {
        for i in 0..self.lines.len() {
            let Some(line) = self.lines[i].parsed.take() else {
                self.layout.push(Placed {
                    ok: false,
                    out: self.cur,
                    load: self.outs[self.cur].lc,
                    run: self.run_now(),
                    size: 0,
                });
                continue;
            };
            let run = self.run_now();
            for l in &line.labels {
                if let Some(&k) = self.syms.index.get(&l.name) {
                    let out = &self.outs[self.cur];
                    let (number, name) = (out.number, out.name.clone());
                    let d = &mut self.syms.defs[k];
                    if d.stmt == i && d.kind != SymbolKind::Const {
                        d.label = Some((run as i64, self.cur));
                        d.label_bank = number;
                        d.label_bank_name = name;
                    }
                }
            }
            let before = Placed { ok: true, out: self.cur, load: self.outs[self.cur].lc, run, size: 0 };
            let (ok, size, after) = self.pass1_body(i, &line.body);
            let mut placed = if after {
                Placed { ok, out: self.cur, load: self.outs[self.cur].lc, run: self.run_now(), size: 0 }
            } else {
                before
            };
            if ok && size > 0 {
                let span = self.stmt_span_of(&line, i);
                placed.ok = self.emit(i, size, span);
                placed.size = if placed.ok { size } else { 0 };
            } else {
                placed.ok = ok;
            }
            self.layout.push(placed);
            self.lines[i].parsed = Some(line);
        }
        if let Some(p) = self.phase.take() {
            self.diags.error(p.span, "`.phase` without `.dephase`");
        }
        self.place_outputs();
    }

    pub(super) fn stmt_span_of(&self, line: &Line, i: usize) -> Span {
        match &line.body {
            Body::Insn { span, .. } | Body::Dir { span, .. } => *span,
            _ => Span::new(self.lines[i].src, self.lines[i].line, 1, 1),
        }
    }

    /// Pass 1 of one statement: (accepted, size, placed after the statement rather than before).
    pub(super) fn pass1_body(&mut self, i: usize, body: &Body) -> (bool, u32, bool) {
        match body {
            Body::Empty => (true, 0, false),
            Body::Const { name, .. } => {
                if let Some(&k) = self.syms.index.get(name) {
                    let run = self.run_now() as i64;
                    let d = &mut self.syms.defs[k];
                    if d.stmt == i {
                        d.dollar = Some(run);
                    }
                }
                (true, 0, false)
            }
            Body::Insn { mnem, span, ops } => {
                let word = self.span_text(*span);
                if let Some(m) = self.macros.get(word) {
                    let def = m.span;
                    self.diags.push(
                        Diagnostic::error(Some(*span), format!("macro `{word}` is used before its definition"))
                            .with_note(Some(def), "defined here"),
                    );
                    return (false, 0, false);
                }
                let Some(c) = self.cpu else {
                    self.diags.error(*span, "no cpu: start the source with `.cpu NAME` or pass --cpu");
                    return (false, 0, false);
                };
                match c.size(mnem, ops) {
                    Ok(n) => (true, n, false),
                    Err(e) => {
                        self.insn_error(c, mnem, *span, e);
                        (false, 0, false)
                    }
                }
            }
            Body::Dir { dir, span } => self.pass1_dir(i, dir, *span),
        }
    }

    pub(super) fn insn_error(&mut self, c: &dyn Cpu, mnem: &str, span: Span, e: InsnError) {
        match e {
            InsnError::Unknown => self.diags.error(span, format!("unknown instruction `{mnem}` for cpu {}", c.name())),
            InsnError::At(s, msg) => self.diags.error(s.unwrap_or(span), msg),
            InsnError::Reported => {}
        }
    }

    pub(super) fn pass1_dir(&mut self, i: usize, dir: &Dir, span: Span) -> (bool, u32, bool) {
        let fail = (false, 0, false);
        match dir {
            Dir::Cpu(..) => {
                if let Some(first) = self.first_bytes {
                    self.diags.push(
                        Diagnostic::error(Some(span), "`.cpu` must come before the first byte")
                            .with_note(Some(first), "first byte here"),
                    );
                    return fail;
                }
                (true, 0, false)
            }
            // Replaced by --machine, --mem…: checked where they are given.
            Dir::Machine(_) if self.opts.machines.is_some() => (true, 0, false),
            Dir::Mem(slot, _) if self.opts.mems[slot.index()].is_some() => (true, 0, false),
            Dir::Machine(names) => {
                let mut ok = true;
                for (name, name_span) in names {
                    if let Some(e) = machine::check(name, self.cpu.map(|c| c.name())) {
                        self.diags.error(*name_span, e);
                        ok = false;
                    }
                }
                if !ok {
                    return fail;
                }
                (true, 0, false)
            }
            Dir::Mem(slot, modules) => {
                if let Some(e) = self.slot_without_machine(*slot) {
                    self.diags.error(span, e);
                    return fail;
                }
                let mut ok = true;
                for (module, module_span) in modules {
                    if let Some(e) = self.module_without_machine(*slot, module) {
                        self.diags.error(*module_span, e);
                        ok = false;
                    }
                }
                if !ok {
                    return fail;
                }
                (true, 0, false)
            }
            Dir::Case(..) => {
                if !self.cpu.is_some_and(|c| c.has_case_tables()) {
                    self.diags.error(span, "`.case` is for cpu sc61860 only");
                    return fail;
                }
                (true, 3, false)
            }
            Dir::Org(e) => {
                if let Some(p) = &self.phase {
                    let ps = p.span;
                    self.diags.push(
                        Diagnostic::error(Some(span), "`.org` inside `.phase`; end the phase with `.dephase` first")
                            .with_note(Some(ps), "the phase starts here"),
                    );
                    return fail;
                }
                let Some(v) = self.eval1_in(e, i, 0, ADDRESS_LIMIT as i64 - 1, "address") else { return fail };
                let o = &mut self.outs[self.cur];
                o.lc = v as u32;
                o.first_org.get_or_insert(span);
                (true, 0, true)
            }
            Dir::Bank { name, name_span, opts } => self.pass1_bank(i, name, *name_span, opts, span),
            Dir::Phase(e) => {
                if let Some(p) = &self.phase {
                    let ps = p.span;
                    self.diags.push(
                        Diagnostic::error(Some(span), "`.phase` inside `.phase`")
                            .with_note(Some(ps), "the phase starts here"),
                    );
                    return fail;
                }
                let Some(v) = self.eval1_in(e, i, 0, ADDRESS_LIMIT as i64 - 1, "address") else { return fail };
                self.phase = Some(OpenPhase { load: self.outs[self.cur].lc, run: v as u32, span, out: self.cur });
                (true, 0, true)
            }
            Dir::Dephase => {
                let Some(p) = self.phase.take() else {
                    self.diags.error(span, "`.dephase` without `.phase`");
                    return fail;
                };
                let size = self.outs[p.out].lc - p.load;
                self.phases.push(Phase { output: p.out, load: p.load, run: p.run, size });
                (true, 0, true)
            }
            Dir::Include(..) | Dir::Assert(..) | Dir::Entry(..) | Dir::Usage(..) | Dir::Breakpoint(..) => {
                (true, 0, false)
            }
            Dir::Incbin { offset, len, .. } => {
                let Some(total) = self.lines[i].incbin.as_ref().map(|b| b.len()) else { return fail };
                let off = match offset {
                    Some(e) => match self.eval1_in(e, i, 0, total as i64, "offset") {
                        Some(v) => v as usize,
                        None => return fail,
                    },
                    None => 0,
                };
                let n = match len {
                    Some(e) => match self.eval1_in(e, i, 0, (total - off) as i64, "length") {
                        Some(v) => v as usize,
                        None => return fail,
                    },
                    None => total - off,
                };
                self.incbin_slice.insert(i, (off, n));
                (true, n as u32, false)
            }
            Dir::Db(items) => {
                let n: usize = items.iter().map(|it| if let DataItem::Str(s, _) = it { s.len() } else { 1 }).sum();
                (true, n as u32, false)
            }
            Dir::Dw(es) => {
                if self.cpu.is_none() {
                    self.diags.error(span, "`.dw` needs a cpu for its byte order: add `.cpu NAME` or pass --cpu");
                    return fail;
                }
                (true, 2 * es.len() as u32, false)
            }
            Dir::Ds(n, _) => match self.eval1_in(n, i, 0, ADDRESS_LIMIT as i64, "count") {
                Some(v) => (true, v as u32, false),
                None => fail,
            },
        }
    }

    pub(super) fn pass1_bank(
        &mut self,
        i: usize,
        name: &str,
        name_span: Span,
        opts: &[crate::parser::BankOpt],
        span: Span,
    ) -> (bool, u32, bool) {
        let fail = (false, 0, false);
        if let Some(p) = &self.phase {
            let ps = p.span;
            self.diags.push(
                Diagnostic::error(Some(span), "`.bank` inside `.phase`").with_note(Some(ps), "the phase starts here"),
            );
            return fail;
        }
        let (mut size, mut fill, mut base, mut number) = (None, None, None, None);
        let mut ok = true;
        for o in opts {
            let lim = ADDRESS_LIMIT as i64;
            let (slot, lo, hi) = match o.key.as_str() {
                "size" => (&mut size, 1, lim),
                "fill" => (&mut fill, -128, 255),
                "base" => (&mut base, 0, lim - 1),
                "number" => (&mut number, 0, i64::MAX),
                _ => {
                    self.diags.error(
                        o.key_span,
                        format!("unknown bank option `{}`; known: size=, fill=, base=, number=", o.key),
                    );
                    ok = false;
                    continue;
                }
            };
            if slot.is_some() {
                self.diags.error(o.key_span, format!("`{}=` is given twice", o.key));
                ok = false;
                continue;
            }
            *slot = self.eval1_in(&o.value, i, lo, hi, &o.key);
            ok &= slot.is_some();
        }
        if !ok {
            return fail;
        }
        if let Some(k) = self.outs.iter().position(|o| o.name.as_deref() == Some(name)) {
            let o = &self.outs[k];
            let same = size.is_none_or(|v| o.size == Some(v as u32))
                && fill.is_none_or(|v| o.fill == v as u8)
                && base.is_none_or(|v| o.base == Some(v as u32))
                && number.is_none_or(|v| o.number == Some(v));
            if !same {
                let at = o.opened_at;
                self.diags.push(
                    Diagnostic::error(Some(name_span), format!("bank {name} was opened with other options"))
                        .with_note(at, "opened here"),
                );
                return fail;
            }
            self.cur = k;
        } else {
            self.outs.push(OutState {
                name: Some(name.to_string()),
                opened_at: Some(name_span),
                size: size.map(|v| v as u32),
                fill: fill.map(|v| v as u8).unwrap_or(0xFF),
                base: base.map(|v| v as u32),
                number,
                lc: base.unwrap_or(0) as u32,
                ..Default::default()
            });
            self.cur = self.outs.len() - 1;
        }
        (true, 0, true)
    }

    /// Start and end of every output, checked against `base=` and `size=`.
    pub(super) fn place_outputs(&mut self) {
        let mut next = 0;
        for k in 0..self.outs.len() {
            let o = &self.outs[k];
            if o.written.is_empty() && o.size.is_none() {
                continue;
            }
            let lowest = o.written.keys().next().copied();
            let highest = o.written.values().map(|&(e, _)| e).max();
            let start = o.base.or(lowest).unwrap_or(0);
            let end = match o.size {
                Some(s) => start as u64 + s as u64,
                None => highest.unwrap_or(start) as u64,
            };
            let label = o.name.clone().unwrap_or_else(|| "main".into());
            if end > ADDRESS_LIMIT as u64 {
                if let Some(at) = o.opened_at {
                    self.diags.error(at, format!("bank {label} would end beyond 0xFFFF (0x{start:04X} + size)"));
                }
                continue;
            }
            let end = end as u32;
            let mut bad = None;
            for (&s, &(e, by)) in &o.written {
                if s < start {
                    bad = Some((by, format!("bytes at 0x{s:04X} lie below the base 0x{start:04X} of bank {label}")));
                    break;
                }
                if e > end {
                    bad = Some((
                        by,
                        format!(
                            "bytes at 0x{:04X} lie beyond the size of bank {label} (0x{start:04X}..0x{end:04X})",
                            s.max(end)
                        ),
                    ));
                    break;
                }
            }
            if let Some((by, msg)) = bad {
                let sp = self.stmt_span(by);
                self.diags.error(sp, msg);
                continue;
            }
            let o = &mut self.outs[k];
            o.range = Some((start, end));
            o.final_index = Some(next);
            next += 1;
        }
    }
}
