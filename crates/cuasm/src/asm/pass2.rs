//! Pass 2: evaluate and encode, write the bytes, and gather the results.

use super::*;

pub(super) struct Env2<'s> {
    pub(super) syms: &'s Symbols,
    pub(super) diags: &'s mut Diags,
    pub(super) pc: i64,
}

impl Env for Env2<'_> {
    fn eval(&mut self, e: &Expr) -> Result<i64, InsnError> {
        self.syms.eval(e, Ctx::at(self.pc)).map_err(|d| {
            self.diags.push(d);
            InsnError::Reported
        })
    }

    fn pc(&self) -> i64 {
        self.pc
    }
}

impl Asm<'_> {
    pub(super) fn pass2(&mut self) -> (Vec<Output>, Vec<Row>, Vec<LineRecord>) {
        let mut bufs: Vec<Option<Vec<u8>>> =
            self.outs.iter().map(|o| o.range.map(|(s, e)| vec![o.fill; (e - s) as usize])).collect();
        let mut rows = Vec::with_capacity(self.lines.len());
        let mut records: Vec<LineRecord> = Vec::new();
        let mut roots: Vec<Option<usize>> = Vec::new();
        for i in 0..self.lines.len() {
            let p = self.layout[i];
            let fl = &self.lines[i];
            let mut row = Row {
                src: fl.src,
                line: fl.line,
                marker: fl.marker.clone(),
                skipped: fl.skipped,
                cond: fl.cond,
                ..Default::default()
            };
            if fl.src >= VIRTUAL {
                let depth = self.expansions[(fl.src - VIRTUAL) as usize].depth;
                row.expansion = Some((self.line_text(fl.src, fl.line).to_string(), depth));
                let at = self.place(Span::new(fl.src, fl.line, 1, 1));
                (row.src, row.line) = (at.source, at.line);
            }
            let call = fl.call;
            let Some(line) = self.lines[i].parsed.take() else {
                rows.push(row);
                continue;
            };
            let cx = Ctx::at(p.run as i64);
            if !line.labels.is_empty() || call {
                row.addr = Some((p.out, p.load, p.run));
            }
            let mut bytes: Option<Vec<u8>> = None;
            let mut col_span = None;
            match &line.body {
                Body::Empty => {}
                Body::Const { name, name_span, .. } => row.value = self.pass2_const(i, name, *name_span),
                Body::Insn { mnem, span, ops } if p.ok => {
                    col_span = Some(*span);
                    let c = self.cpu.expect("pass 1 accepted an instruction without a cpu");
                    if self.opts.warnings.cross_bank {
                        self.check_cross_bank(p.out, ops);
                    }
                    let mut out = Vec::new();
                    let mut env = Env2 { syms: &self.syms, diags: &mut self.diags, pc: p.run as i64 };
                    match c.encode(mnem, ops, &mut env, &mut out) {
                        Ok(()) => bytes = Some(out),
                        Err(e) => self.insn_error(c, mnem, *span, e),
                    }
                }
                Body::Insn { .. } => {}
                Body::Dir { dir, span } => {
                    col_span = Some(*span);
                    match dir {
                        Dir::Org(_) | Dir::Bank { .. } | Dir::Phase(_) | Dir::Dephase if p.ok => {
                            row.addr = Some((p.out, p.load, p.run));
                            row.hide_addr = matches!(dir, Dir::Bank { .. });
                        }
                        Dir::Assert(e, msg) => self.pass2_assert(e, msg.as_deref(), cx),
                        Dir::Entry(e) => self.pass2_entry(e, *span, cx),
                        Dir::Usage(parts) => self.pass2_usage(parts, *span, cx),
                        Dir::Breakpoint(es) => self.pass2_breakpoint(es, cx),
                        _ if p.ok && p.size > 0 => bytes = self.pass2_data(i, dir, cx),
                        _ => {}
                    }
                }
            }
            if let Some(mut b) = bytes {
                let span = col_span.unwrap_or(Span::new(row.src, row.line, 1, 1));
                if b.len() != p.size as usize {
                    self.diags
                        .error(span, format!("internal error: {} bytes encoded, {} placed in pass 1", b.len(), p.size));
                    b.resize(p.size as usize, self.outs[p.out].fill);
                }
                if let (Some(buf), Some((start, _)), Some(fi)) =
                    (&mut bufs[p.out], self.outs[p.out].range, self.outs[p.out].final_index)
                {
                    let off = (p.load - start) as usize;
                    buf[off..off + b.len()].copy_from_slice(&b);
                    // An expansion's adjacent bytes form one record: the debugger steps over a call (syntax §9).
                    let root = self.root_expansion(span.source);
                    match records.last_mut() {
                        Some(r)
                            if root.is_some()
                                && roots.last() == Some(&root)
                                && r.output == fi
                                && r.load + r.len == p.load
                                && r.run + r.len == p.run =>
                        {
                            r.len += p.size
                        }
                        _ => {
                            records.push(LineRecord { output: fi, load: p.load, run: p.run, len: p.size, span });
                            roots.push(root);
                        }
                    }
                }
                row.addr = Some((p.out, p.load, p.run));
                if matches!(line.body, Body::Dir { dir: Dir::Ds(..), .. }) {
                    // The listing shows a fill as the byte and its count, not as every byte.
                    row.fill = Some((b[0], b.len() as u32));
                } else {
                    row.bytes = b;
                }
            }
            self.lines[i].parsed = Some(line);
            rows.push(row);
        }
        // Rows name raw output indexes; turn them into final ones.
        for r in &mut rows {
            if let Some((o, l, ru)) = r.addr {
                r.addr = self.outs[o].final_index.map(|f| (f, l, ru));
            }
        }
        let outputs = self
            .outs
            .iter()
            .zip(bufs)
            .filter_map(|(o, b)| {
                let (start, _) = o.range?;
                Some(Output {
                    bank: o.name.clone(),
                    number: o.number,
                    start,
                    bytes: b?,
                    fill: o.fill,
                    sized: o.size.is_some(),
                    origin: o.first_org.or(o.opened_at).map(|s| self.place(s)),
                })
            })
            .collect();
        (outputs, rows, records)
    }

    pub(super) fn pass2_const(&mut self, i: usize, name: &str, span: Span) -> Option<i64> {
        let &k = self.syms.index.get(name)?;
        let d = &self.syms.defs[k];
        if d.kind != SymbolKind::Const {
            return None;
        }
        let v = self.diags.take(self.syms.value_of(name, span, Ctx::at(0)))?;
        if d.stmt == i {
            self.diags.take(self.syms.bank_of(name, span, Ctx::at(0)));
            return Some(v);
        }
        // A repeated definition: the same value, or an error.
        let (_, e, dspan) = d.dups.iter().find(|(s, _, _)| *s == i)?.clone();
        let first = d.span;
        match self.syms.eval(&e, Ctx::at(self.layout[i].run as i64)) {
            Ok(w) if w == v => Some(w),
            Ok(w) => {
                self.diags.push(
                    Diagnostic::error(
                        Some(dspan),
                        format!("`{name}` is redefined with another value ({}, was {})", fmt_hex(w), fmt_hex(v)),
                    )
                    .with_note(Some(first), "first defined here"),
                );
                Some(w)
            }
            Err(err) => {
                self.diags.push(err);
                None
            }
        }
    }

    pub(super) fn pass2_assert(&mut self, e: &Expr, msg: Option<&str>, cx: Ctx) {
        match self.syms.eval(e, cx) {
            Ok(0) => {
                let text = self.span_text(e.span);
                let m = match msg {
                    Some(m) => format!("assertion failed: {m}"),
                    None => format!("assertion failed: {text}"),
                };
                self.diags.error(e.span, m);
            }
            Ok(_) => {}
            Err(d) => self.diags.push(d),
        }
    }

    /// `.entry EXPR`: once, a 16-bit address, for every machine. Metadata, `Assembly::entry`: the tool that adds the
    /// file header puts it there; on a tape of the PC-1403 family, which has no place for it, it is left to a hint.
    pub(super) fn pass2_entry(&mut self, e: &Expr, span: Span, cx: Ctx) {
        if let Some((_, prev)) = self.entry {
            self.diags.push(
                Diagnostic::error(Some(span), "`.entry` is given twice").with_note(Some(prev), "first given here"),
            );
            return;
        }
        let Some((v, bank)) = self.address16(e, "entry", cx) else { return };
        if self.machines.is_empty() {
            self.diags.warning(span, "`.entry` without `.machine`: the run address is for the file a loader (sde) makes for a machine, and none is named");
        }
        self.entry = Some((v, self.place(span)));
        self.entry_bank = bank;
    }

    /// The 16-bit address of `.dir`'s `e`, with `bank()` of `e` when it is a bare symbol with a bank (the PC-1600
    /// file; a label in a bank without a number has none here); None after an error (reported).
    fn address16(&mut self, e: &Expr, dir: &str, cx: Ctx) -> Option<(u32, Option<i64>)> {
        let v = self.diags.take(self.syms.eval(e, cx))?;
        let Ok(v) = u16::try_from(v) else {
            let shown = if v < 0 { v.to_string() } else { format!("{v:#X}") };
            self.diags.error(e.span, format!("`.{dir}` {shown} is not a 16-bit address"));
            return None;
        };
        let bank = e.as_sym().and_then(|n| self.syms.bank_of(n, e.span, cx).ok().flatten());
        Some((v as u32, bank))
    }

    /// `.breakpoint`: each a 16-bit address, with `bank()` of a bare symbol, in source order. Metadata only.
    pub(super) fn pass2_breakpoint(&mut self, es: &[Expr], cx: Ctx) {
        for e in es {
            if let Some((addr, bank)) = self.address16(e, "breakpoint", cx) {
                let span = self.place(e.span);
                self.breakpoints.push(crate::Breakpoint { addr, bank, span });
            }
        }
    }

    /// `.usage`: one line, its `{…}` values written in hex (at least 4 digits) or decimal.
    pub(super) fn pass2_usage(&mut self, parts: &[UsagePart], span: Span, cx: Ctx) {
        let mut line = String::new();
        for p in parts {
            match p {
                UsagePart::Text(t) => line.push_str(t),
                UsagePart::Value { expr, decimal } => {
                    let v = match self.syms.eval(expr, cx) {
                        Ok(v) => v,
                        Err(d) => return self.diags.push(d),
                    };
                    if *decimal {
                        line.push_str(&v.to_string());
                    } else if v < 0 {
                        return self
                            .diags
                            .error(expr.span, format!("`.usage` value {v} is negative: write it with `:d`"));
                    } else {
                        line.push_str(&format!("{v:04X}"));
                    }
                }
            }
        }
        if self.usage.is_empty() && self.machines.is_empty() {
            self.diags.warning(span, "`.usage` without `.machine`: the text is for the file a loader (sde) makes for a machine, and none is named");
        }
        self.usage.push((line, self.place(span)));
    }

    /// A data field: its value, or 0 with the error recorded and `ok` cleared.
    pub(super) fn data_field<T: Default>(
        &mut self,
        e: &Expr,
        cx: Ctx,
        ok: &mut bool,
        fit: impl FnOnce(i64) -> Result<T, String>,
    ) -> T {
        let r = self.syms.eval(e, cx).and_then(|v| fit(v).map_err(|m| Diagnostic::error(Some(e.span), m)));
        let v = self.diags.take(r);
        *ok &= v.is_some();
        v.unwrap_or_default()
    }

    pub(super) fn data_byte(&mut self, e: &Expr, cx: Ctx, what: &str, ok: &mut bool) -> u8 {
        self.data_field(e, cx, ok, |v| fit_byte(v, what))
    }

    pub(super) fn data_word(&mut self, e: &Expr, cx: Ctx, what: &str, ok: &mut bool) -> u16 {
        self.data_field(e, cx, ok, |v| fit_word(v, what))
    }

    /// Bytes of a data directive.
    pub(super) fn pass2_data(&mut self, i: usize, dir: &Dir, cx: Ctx) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut ok = true;
        let endian = self.cpu.map(|c| c.endian()).unwrap_or(Endian::Little);
        match dir {
            Dir::Db(items) => {
                for it in items {
                    match it {
                        DataItem::Str(s, _) => out.extend_from_slice(s),
                        DataItem::Expr(e) => out.push(self.data_byte(e, cx, "a byte", &mut ok)),
                    }
                }
            }
            Dir::Dw(es) => {
                for e in es {
                    out.extend(endian.bytes(self.data_word(e, cx, "a word", &mut ok)));
                }
            }
            Dir::Case(k, a) => {
                out.push(self.data_byte(k, cx, "the key byte", &mut ok));
                out.extend(Endian::Big.bytes(self.data_word(a, cx, "the address word", &mut ok)));
            }
            Dir::Ds(_, fill) => {
                let size = self.layout[i].size as usize;
                let f = match fill {
                    None => self.outs[self.layout[i].out].fill,
                    Some(e) => self.data_byte(e, cx, "the fill byte", &mut ok),
                };
                out.resize(size, f);
            }
            Dir::Incbin { .. } => {
                let (off, n) = *self.incbin_slice.get(&i)?;
                out.extend_from_slice(&self.lines[i].incbin.as_ref()?[off..off + n]);
            }
            _ => return None,
        }
        ok.then_some(out)
    }

    pub(super) fn check_cross_bank(&mut self, cur: usize, ops: &[Operand]) {
        let Some((cs, ce)) = self.outs[cur].range else { return };
        let mut warn = Vec::new();
        for op in ops {
            op.for_each_expr(&mut |e| {
                e.for_each_sym(&mut |name, span| {
                    let Some(d) = self.syms.get(name) else { return };
                    let Some((_, o)) = d.label else { return };
                    if o == cur {
                        return;
                    }
                    let Some((s, e)) = self.outs[o].range else { return };
                    if s < ce && cs < e {
                        let here = self.outs[cur].name.clone().unwrap_or_else(|| "main".into());
                        let there = self.outs[o].name.clone().unwrap_or_else(|| "main".into());
                        warn.push((span, format!("bank {here} refers to {there}:{name} directly, and the two banks share addresses; use the slot or stub")));
                    }
                })
            });
        }
        for (span, msg) in warn {
            self.diags.warning(span, msg);
        }
    }

    pub(super) fn finish(mut self, outputs: Vec<Output>, rows: Vec<Row>, mut records: Vec<LineRecord>) -> Assembly {
        let used = self.syms.used_defines.take();
        for (name, _) in &self.opts.defines {
            if !used.contains(name) {
                self.diags.push(Diagnostic::warning(None, format!("-D {name}: the source has no `{name} ?= …`")));
            }
        }
        let mut symbols = Vec::new();
        // Index into `symbols` of each definition that has a value.
        let mut sym_of = vec![None; self.syms.defs.len()];
        for (i, d) in self.syms.defs.iter().enumerate() {
            let kind = d.kind;
            let cx = Ctx::at(0);
            let (value, bank, output) = match d.label {
                Some((v, o)) => (v, d.label_bank, self.outs[o].final_index),
                None if kind == SymbolKind::Const => {
                    let Some(v) = self.diags.take(self.syms.value_of(&d.name, d.span, cx)) else { continue };
                    (v, self.syms.bank_of(&d.name, d.span, cx).ok().flatten(), None)
                }
                None => continue, // a label pass 1 never placed (its line failed)
            };
            let defined_at = self.place(d.span);
            sym_of[i] = Some(symbols.len());
            symbols.push(Symbol { name: d.name.clone(), value, bank, output, kind, defined_at });
        }
        let phases =
            self.phases.iter().filter_map(|p| Some(Phase { output: self.outs[p.output].final_index?, ..*p })).collect();
        // Source order: by the first flat line of each (file, line); diagnostics without a place go last.
        let mut order: HashMap<(SourceId, u32), usize> = HashMap::new();
        for (i, l) in self.lines.iter().enumerate() {
            order.entry((l.src, l.line)).or_insert(i);
        }
        if outputs.is_empty() && !self.diags.has_errors() {
            self.diags.push(Diagnostic::warning(None, "the source produced no bytes; no binary written"));
        }
        let mut diagnostics = std::mem::take(&mut self.diags.list);
        diagnostics.sort_by_key(|d| match d.span {
            Some(s) => order.get(&(s.source, s.line)).copied().unwrap_or(usize::MAX - 1),
            None => usize::MAX,
        });
        // Places in expansions become the call lines, with the macro notes (syntax §8).
        let mut seen = HashSet::new();
        diagnostics.retain_mut(|d| {
            if let Some(s) = d.span
                && s.source >= VIRTUAL
            {
                let (at, mut notes) = self.resolve(s);
                d.span = Some(at);
                notes.append(&mut d.notes);
                d.notes = notes;
            }
            for n in &mut d.notes {
                if let Some(s) = n.span
                    && s.source >= VIRTUAL
                {
                    n.span = Some(self.place(s));
                }
            }
            seen.insert((d.span, d.message.clone()))
        });
        for r in &mut records {
            r.span = self.place(r.span);
        }
        // Uses are recorded where they are written: a span inside a macro expansion is not one.
        let mut references: Vec<Reference> = std::mem::take(&mut self.refs)
            .into_iter()
            .filter(|(span, _)| span.source < VIRTUAL)
            .filter_map(|(span, to)| {
                let target = match to {
                    RefTo::Known(t) => t,
                    RefTo::Def(i) => Target::Symbol(sym_of[i]?),
                    RefTo::Name(n) => match self.syms.index.get(&n) {
                        Some(&i) => Target::Symbol(sym_of[i]?),
                        None => Target::Macro(self.macros.get(&n)?.index),
                    },
                };
                Some(Reference { span, target })
            })
            .collect();
        references.sort_by_key(|r| (r.span.source, r.span.line, r.span.col));
        references.dedup();
        Assembly {
            cpu: self.cpu.map(|c| c.name().to_string()),
            machines: names(std::mem::take(&mut self.machines)),
            mems: std::mem::take(&mut self.mems).map(names),
            entry: self.entry,
            entry_bank: self.entry_bank,
            usage: std::mem::take(&mut self.usage),
            breakpoints: std::mem::take(&mut self.breakpoints),
            outputs,
            symbols,
            lines: records,
            phases,
            sources: self.sources,
            diagnostics,
            macros: std::mem::take(&mut self.macro_list),
            references,
            includes: std::mem::take(&mut self.includes),
            rows,
        }
    }
}

/// The names of a `.machine` or `.mem` list, without where they stand.
fn names(l: Vec<(String, Span)>) -> Vec<String> {
    l.into_iter().map(|(n, _)| n).collect()
}
