//! Tests of the passes, through the public API, with the `none` and `test8` CPUs.

use crate::{Assembly, MemResolver, Options, Severity, SymbolKind, assemble};

fn asm_with(files: &[(&str, &str)], opts: &Options) -> Assembly {
    let mut r = MemResolver::new();
    for (p, t) in files {
        r.add(p, t.as_bytes());
    }
    assemble(files[0].0, &mut r, opts)
}

fn asm(src: &str) -> Assembly {
    asm_with(&[("main.asm", src)], &Options::default())
}

/// The bytes of the single output, or panics with the diagnostics.
fn bytes(src: &str) -> Vec<u8> {
    let a = asm(src);
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs.len(), 1, "outputs: {:?}", a.outputs);
    a.outputs[0].bytes.clone()
}

/// The messages of all errors.
fn errors(src: &str) -> Vec<String> {
    asm(src).diagnostics.iter().filter(|d| d.severity == Severity::Error).map(|d| d.message.clone()).collect()
}

fn first_error(src: &str) -> String {
    errors(src).into_iter().next().unwrap_or_else(|| "(no error)".into())
}

fn value(a: &Assembly, name: &str) -> i64 {
    a.symbols.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no symbol {name}")).value
}

// ---------------------------------------------------------------- data and layout

#[test]
fn db_strings_chars_and_ranges() {
    assert_eq!(bytes(".db 1, -1, 255, -128, 'A', \"ab\\0\""), vec![1, 0xFF, 0xFF, 0x80, 0x41, b'a', b'b', 0]);
    assert!(first_error(".db 256").starts_with("256 (0x100) does not fit in a byte (-128..255)"));
    assert!(first_error(".db -129").starts_with("-129 (-0x81) does not fit in a byte"));
    assert_eq!(bytes(".db lo(0x1234), hi(0x1234), 0x1FF & 0xFF"), vec![0x34, 0x12, 0xFF]);
}

#[test]
fn dw_follows_the_cpu_byte_order() {
    assert_eq!(bytes(".cpu none\n.dw 0x1234, -1"), vec![0x34, 0x12, 0xFF, 0xFF]);
    assert_eq!(first_error(".dw 1"), "`.dw` needs a cpu for its byte order: add `.cpu NAME` or pass --cpu");
    assert!(first_error(".cpu none\n.dw 0x10000").starts_with("65536 (0x10000) does not fit in a word"));
}

#[test]
fn org_gaps_are_filled() {
    assert_eq!(bytes(".org 0x10\n.db 1\n.org 0x13\n.db 2"), vec![1, 0xFF, 0xFF, 2]);
    let a = asm(".org 0x10\n.db 1");
    assert_eq!(a.outputs[0].start, 0x10);
    // Backward into a gap is fine; into written bytes is not.
    assert_eq!(bytes(".org 0x10\n.db 1\n.org 0x14\n.db 4\n.org 0x12\n.db 2"), vec![1, 0xFF, 2, 0xFF, 4]);
    assert_eq!(
        first_error(".org 0x10\n.db 1, 2\n.org 0x11\n.db 3"),
        "bytes at 0x0011 overwrite bytes already written (line 2)"
    );
}

#[test]
fn ds_reserves_and_fills() {
    assert_eq!(bytes(".db 1\n.ds 3\n.ds 2, 0\n.db 2"), vec![1, 0xFF, 0xFF, 0xFF, 0, 0, 2]);
    assert_eq!(bytes(".bank B, fill=0x00\n.db 1\n.ds 2"), vec![1, 0, 0]);
}

#[test]
fn bank_size_base_and_overflow() {
    let a = asm(".bank ROM, size=0x8, base=0x4000\n.org 0x4002\n.db 1");
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].start, 0x4000);
    assert_eq!(a.outputs[0].bytes, vec![0xFF, 0xFF, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    assert_eq!(
        first_error(".bank ROM, size=2, base=0x4000\n.org 0x4000\n.db 1, 2, 3"),
        "bytes at 0x4002 lie beyond the size of bank ROM (0x4000..0x4002)"
    );
    assert_eq!(
        first_error(".bank ROM, base=0x4000\n.org 0x3FFF\n.db 1"),
        "bytes at 0x3FFF lie below the base 0x4000 of bank ROM"
    );
    assert_eq!(first_error(".bank ROM, colour=3"), "unknown bank option `colour`; known: size=, fill=, base=, number=");
    assert_eq!(first_error(".bank A, size=4\n.bank B\n.bank A, size=5"), "bank A was opened with other options");
}

#[test]
fn banks_have_own_address_spaces() {
    let a =
        asm(".org 0x4000\n.db 1\n.bank B08\n.org 0x4000\n.db 8\n.bank B09\n.org 0x4000\n.db 9\n.bank B08\n.db 0x88");
    assert!(a.ok(), "{}", a.render_diagnostics());
    let names: Vec<Option<&str>> = a.outputs.iter().map(|o| o.bank.as_deref()).collect();
    assert_eq!(names, vec![None, Some("B08"), Some("B09")]);
    assert_eq!(a.outputs[1].bytes, vec![8, 0x88]);
    assert_eq!(a.default_file_name(1), "main-B08.bin");
}

#[test]
fn address_limit() {
    assert_eq!(bytes(".org 0xFFFF\n.db 1"), vec![1]);
    assert_eq!(first_error(".org 0xFFFF\n.db 1, 2"), "2 bytes at 0xFFFF go beyond 0xFFFF");
    assert_eq!(first_error(".org 0x10000"), "address 0x10000 is outside 0x0..0xFFFF");
}

#[test]
fn phase_assembles_for_the_run_address() {
    let a = asm(".org 0x8800\n.db 0\n.phase 0x7B00\nR: .db lo($), hi(R)\n.dephase\nAFTER: .db 1");
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].bytes, vec![0, 0x00, 0x7B, 1]);
    assert_eq!(value(&a, "R"), 0x7B00);
    assert_eq!(value(&a, "AFTER"), 0x8803);
    assert_eq!(a.phases.len(), 1);
    assert_eq!((a.phases[0].load, a.phases[0].run, a.phases[0].size), (0x8801, 0x7B00, 2));
    let rec = a.lines.iter().find(|l| l.span.line == 4).unwrap();
    assert_eq!((rec.load, rec.run), (0x8801, 0x7B00));
    assert_eq!(
        first_error(".phase 0x100\n.org 3\n.dephase"),
        "`.org` inside `.phase`; end the phase with `.dephase` first"
    );
    assert_eq!(first_error(".dephase"), "`.dephase` without `.phase`");
    assert_eq!(first_error(".phase 1"), "`.phase` without `.dephase`");
}

#[test]
fn incbin() {
    let files = [
        ("main.asm", ".incbin \"f.bin\"\n.incbin \"f.bin\", 1, 2\n.incbin \"f.bin\", 3"),
        ("f.bin", "\u{1}\u{2}\u{3}\u{4}"),
    ];
    let a = asm_with(&files, &Options::default());
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].bytes, vec![1, 2, 3, 4, 2, 3, 4]);
    let a = asm_with(&[("main.asm", ".incbin \"f.bin\", 1, 9"), ("f.bin", "ab")], &Options::default());
    assert_eq!(a.diagnostics[0].message, "length 0x9 is outside 0x0..0x1");
}

// ---------------------------------------------------------------- symbols

#[test]
fn constants_forward_references_and_dollar() {
    let a = asm(".org 0x100\nX = END - START\nSTART: .db X\nTEXT: .db \"abc\"\nLEN = $ - TEXT\n.db LEN\nEND:");
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].bytes, vec![5, b'a', b'b', b'c', 3]);
    assert_eq!(value(&a, "LEN"), 3);
    assert_eq!(value(&a, "X"), 5);
}

#[test]
fn redefinition() {
    assert!(asm("A = 1\nA = 1").ok());
    assert_eq!(first_error("A = 1\nA = 2"), "`A` is redefined with another value (0x2, was 0x1)");
    assert_eq!(first_error("L:\nL:"), "`L` is already defined");
    assert_eq!(first_error("L:\nL = 3"), "`L` is already defined");
    assert!(errors("A = B\nB = A\n.db A").iter().all(|e| e.ends_with("is defined in terms of itself")));
    assert_eq!(first_error(".db NOPE"), "undefined symbol `NOPE`");
}

#[test]
fn local_labels() {
    let a = asm("COPY:\n.loop: .db 1\n.db lo(.loop)\nFILL: .db 2\n.loop: .db lo(.loop), lo(COPY.loop)");
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].bytes, vec![1, 0, 2, 3, 0]);
    let s = a.symbols.iter().find(|s| s.name == "FILL.loop").unwrap();
    assert_eq!((s.value, s.kind), (3, SymbolKind::Local));
    assert_eq!(first_error(".x: .db 1"), "local label `.x` has no global label before it");
    assert_eq!(first_error(".db .x"), "local name `.x` has no global label before it");
}

#[test]
fn pass1_values_must_be_defined_before() {
    assert_eq!(
        first_error(".org LATER\nLATER = 5"),
        "the value of `LATER` is needed in pass 1 but is defined later (line 2)"
    );
    assert_eq!(first_error(".ds N\nN:"), "the value of `N` is needed in pass 1 but is defined later (line 2)");
    // A constant defined before, but depending on a later label, fails at that label.
    assert_eq!(
        first_error("A = B + 1\n.org A\nB:"),
        "the value of `B` is needed in pass 1 but is defined later (line 3)"
    );
    assert!(asm("A = 4\n.org A\nB:\n.ds B - 3").ok());
}

#[test]
fn bank_function() {
    let a = asm("F = 0x4008 @ 3\n.db bank(F)\n.bank B08, number=8\nL: .db bank(L)");
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].bytes, vec![3]);
    assert_eq!(a.outputs[1].bytes, vec![8]);
    assert_eq!(first_error("F = 1\n.db bank(F)"), "F has no bank");
    assert_eq!(first_error(".bank B\nL: .db bank(L)"), "`L` is in bank B, which has no number: `.bank B, number=N`");
    assert_eq!(first_error(".db bank(1)"), "`bank()` takes a symbol");
}

#[test]
fn defines_override_defaults() {
    let src = "ENTRY ?= 0x40C5\n.org ENTRY\n.db 1";
    assert_eq!(asm(src).outputs[0].start, 0x40C5);
    let opts = Options { defines: vec![("ENTRY".into(), 0x7C01)], ..Default::default() };
    let a = asm_with(&[("main.asm", src)], &opts);
    assert_eq!(a.outputs[0].start, 0x7C01);
    let opts = Options { defines: vec![("X".into(), 1)], ..Default::default() };
    let a = asm_with(&[("main.asm", "X = 2")], &opts);
    assert_eq!(a.diagnostics[0].message, "-D X cannot override `X = …`; declare it with `?=`");
    let opts = Options { defines: vec![("Y".into(), 1)], ..Default::default() };
    let a = asm_with(&[("main.asm", ".db 0")], &opts);
    assert!(a.ok());
    assert_eq!(a.diagnostics[0].message, "-D Y: the source has no `Y ?= …`");
}

#[test]
fn expressions() {
    assert_eq!(
        bytes(".db 7 / 2, -7 / 2, -7 % 2, 1 << 4, -16 >> 2, 3 > 2, !5, 0 || 2, 1 ? 4 : 5"),
        vec![3, 0xFD, 0xFF, 16, 0xFC, 1, 0, 1, 4]
    );
    assert_eq!(first_error(".db 1 / 0"), "division by zero");
    assert_eq!(first_error(".db 1 << 64"), "shift count 64 is outside 0..63");
    assert_eq!(first_error("X = 0x7FFFFFFFFFFFFFFF + 1"), "arithmetic overflow (values are 64-bit)");
    // `&&` / `||` do not evaluate the side that does not matter.
    assert_eq!(bytes(".db 0 && 1 / 0, 1 || NOPE"), vec![0, 1]);
}

#[test]
fn assert_directive() {
    assert!(asm(".assert 1").ok());
    assert_eq!(first_error("X = 3\n.assert X == 4"), "assertion failed: X == 4");
    assert_eq!(first_error(".assert 0, \"table has 26 entries\""), "assertion failed: table has 26 entries");
}

// ---------------------------------------------------------------- includes and cpus

#[test]
fn includes_nest_and_detect_cycles() {
    let files = [
        ("src/main.asm", ".include \"a.inc\"\n.db A + B"),
        ("src/a.inc", "A = 1\n.include \"sub/b.inc\""),
        ("src/sub/b.inc", "B = 2"),
    ];
    let a = asm_with(&files, &Options::default());
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].bytes, vec![3]);
    assert_eq!(
        a.sources.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(),
        vec!["src/main.asm", "src/a.inc", "src/sub/b.inc"]
    );
    let cyc = [("m.asm", ".include \"a.inc\""), ("a.inc", ".include \"m.asm\"")];
    assert_eq!(asm_with(&cyc, &Options::default()).diagnostics[0].message, "`m.asm` includes itself");
    // Reading an include twice is fine; its constants agree with themselves.
    let twice = [("m.asm", ".include \"a.inc\"\n.include \"a.inc\"\n.db A"), ("a.inc", "A = 1")];
    assert!(asm_with(&twice, &Options::default()).ok());
    assert!(first_error(".include \"nope.inc\"").starts_with("cannot include nope.inc: file not found"));
}

#[test]
fn cpu_selection() {
    assert_eq!(first_error(".cpu pdp11"), "unknown cpu `pdp11`; known: none, sc61860 (lh5801, lh5803 and z80 follow)");
    assert_eq!(
        first_error(".cpu lh5801"),
        "cpu `lh5801` is not available yet (milestone M2); this build knows `none`, `sc61860`"
    );
    assert_eq!(first_error(".cpu none\n.cpu none"), "`.cpu` is given twice");
    assert_eq!(first_error(".db 1\n.cpu none"), "`.cpu` must come before the first byte");
    assert_eq!(first_error("  nop"), "no cpu: start the source with `.cpu NAME` or pass --cpu");
    assert_eq!(first_error(".cpu none\n  nop"), "`nop`: cpu none has no instructions, only data directives");
    let opts = Options { cpu: Some("test8".into()), ..Default::default() };
    assert_eq!(
        asm_with(&[("m.asm", ".cpu none")], &opts).diagnostics[0].message,
        "`.cpu none` disagrees with --cpu test8"
    );
    assert_eq!(first_error(".cpu none\n.case 1, 2"), "`.case` is for cpu sc61860 only");
    assert_eq!(first_error(".machine pc1600"), "`.machine pc1600` is not available yet (milestone M3)");
}

#[test]
fn instructions_through_a_cpu() {
    let src = ".cpu test8\n.org 0x100\nSTART: nop\nld a, 5\nld a, (DATA)\njr START\njp DATA\nDATA: .dw START";
    let a = asm(src);
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs[0].bytes, vec![0, 1, 5, 2, 0x0B, 0x01, 4, 0xF8, 3, 0x0B, 0x01, 0x00, 0x01]);
    assert_eq!(
        a.lines.iter().map(|l| (l.run, l.len)).collect::<Vec<_>>(),
        vec![(0x100, 1), (0x101, 2), (0x103, 3), (0x106, 2), (0x108, 3), (0x10B, 2)]
    );
    assert_eq!(first_error(".cpu test8\nld a, 300"), "300 does not fit in a byte");
    assert_eq!(first_error(".cpu test8\nX: jr X + 200"), "jump target out of range (+198)");
    assert_eq!(first_error(".cpu test8\nmul a"), "unknown instruction `mul` for cpu test8");
    assert_eq!(first_error(".cpu test8\nld 1, a"), "bad operands for `ld`");
    assert_eq!(first_error(".cpu test8\na: nop"), "`a` is a register of cpu test8; it cannot be a symbol");
    assert_eq!(first_error(".cpu test8\nld a, NOPE"), "undefined symbol `NOPE`");
    // Mnemonics and registers in any case.
    assert_eq!(bytes(".cpu test8\nNOP\nLD A, 1"), vec![0, 1, 1]);
}

#[test]
fn cross_bank_warning() {
    let src =
        ".cpu test8\n.bank B08, number=8\n.org 0x4000\nP: nop\n.bank B09\n.org 0x4000\n.db lo(P)\n.dw bank(P) + 0 * P";
    let a = asm(src);
    assert!(a.ok(), "{}", a.render_diagnostics());
    let w: Vec<_> = a.diagnostics.iter().filter(|d| d.severity == Severity::Warning).collect();
    assert_eq!(w.len(), 0, "data does not warn: {w:?}");
    let a = asm(".cpu test8\n.bank B08, number=8\n.org 0x4000\nP: nop\n.bank B09\n.org 0x4000\njp P\nld a, bank(P)");
    let w: Vec<_> = a.diagnostics.iter().filter(|d| d.severity == Severity::Warning).collect();
    assert_eq!(w.len(), 1);
    assert_eq!(
        w[0].message,
        "bank B09 refers to B08:P directly, and the two banks share addresses; use the slot or stub"
    );
    assert_eq!(w[0].span.unwrap().line, 7);
    let opts = Options { warnings: crate::Warnings { cross_bank: false, ..Default::default() }, ..Default::default() };
    let src = ".cpu test8\n.bank B08\n.org 0x4000\nP: nop\n.bank B09\n.org 0x4000\njp P";
    assert!(asm_with(&[("m.asm", src)], &opts).diagnostics.is_empty());
    // Banks at different addresses do not warn.
    assert!(asm(".cpu test8\n.bank LO\n.org 0x0\nP: nop\n.bank HI\n.org 0x8000\njp P").diagnostics.is_empty());
}

// ---------------------------------------------------------------- diagnostics

#[test]
fn diagnostics_render_gcc_style() {
    let a = asm("START:\n\t.db 1,\t300 ; x");
    let text = a.render_diagnostics();
    assert_eq!(
        text,
        "main.asm:2:9: error: 300 (0x12C) does not fit in a byte (-128..255); write lo(x) or x & 0xFF to truncate\n    2 | \t.db 1,\t300 ; x\n      | \t      \t^~~\n"
    );
    let a = asm("L:\nL:");
    assert!(a.render_diagnostics().contains("main.asm:1:1: note: first defined here"));
}

#[test]
fn errors_continue_and_stop_at_the_limit() {
    let src: String = (0..150).map(|i| format!(".db {}\n", 1000 + i)).collect();
    let opts = Options { max_errors: 100, ..Default::default() };
    let a = asm_with(&[("m.asm", &src)], &opts);
    assert_eq!(a.error_count(), 101); // 100 and "too many errors"
    assert_eq!(a.diagnostics.last().unwrap().message, "too many errors; stopped reporting after 100");
}

#[test]
fn parse_errors_keep_going() {
    let errs = errors(".db 1 2\n.org\n.db 300\nX EQU 3");
    assert_eq!(errs.len(), 4, "{errs:?}");
}

#[test]
fn sym_file_and_names() {
    let a = asm(".org 0x10\nB: .db 1\nA = 0x20\nBIG = 0x12345\nNEG = -1");
    assert_eq!(a.sym_file(), ".SYMBOLS:\n0010 B\n0020 A\n");
    assert_eq!(a.stem(), "main");
}

#[test]
fn parse_value_for_defines() {
    assert_eq!(crate::parse_value("0x7C01"), Ok(0x7C01));
    assert_eq!(crate::parse_value("-3"), Ok(-3));
    assert_eq!(crate::parse_value("1 << 4"), Ok(16));
    assert!(crate::parse_value("X").is_err());
    assert!(crate::parse_value("$10").is_err());
}

// ---------------------------------------------------------------- golden files

/// Each `tests/golden/X.asm` is assembled with the other files of the folder available; the listing, debug
/// info, symbol file, diagnostics and bytes must equal `X.lst`, `X.dbg.json`, `X.sym`, `X.err`, `X.hex`.
/// `CUASM_BLESS=1 cargo test golden` rewrites them.
#[test]
fn golden() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let bless = std::env::var_os("CUASM_BLESS").is_some();
    let mut r = MemResolver::new();
    let mut mains = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".asm") || name.ends_with(".inc") {
            r.add(&name, std::fs::read(&p).unwrap());
        }
        if name.ends_with(".asm") {
            mains.push(name);
        }
    }
    mains.sort();
    assert!(!mains.is_empty());
    let mut failed = Vec::new();
    for main in &mains {
        let a = assemble(main, &mut r.clone(), &Options::default());
        let stem = main.trim_end_matches(".asm");
        let hex: String = a
            .outputs
            .iter()
            .map(|o| {
                let b: Vec<String> = o.bytes.iter().map(|x| format!("{x:02X}")).collect();
                format!("{} @{:04X}: {}\n", o.bank.as_deref().unwrap_or("main"), o.start, b.join(" "))
            })
            .collect();
        for (ext, got) in [
            ("lst", a.listing()),
            ("dbg.json", a.debug_json()),
            ("sym", a.sym_file()),
            ("err", a.render_diagnostics()),
            ("hex", hex),
        ] {
            let path = dir.join(format!("{stem}.{ext}"));
            if bless {
                std::fs::write(&path, &got).unwrap();
            } else if std::fs::read_to_string(&path).unwrap_or_default() != got {
                failed.push(format!("{stem}.{ext}"));
            }
        }
    }
    assert!(failed.is_empty(), "golden files differ (CUASM_BLESS=1 to rewrite): {failed:?}");
}

// ---------------------------------------------------------------- fuzz

/// Random lines from fragments and mutations of real ones must never panic. Runs for CUASM_FUZZ_SECS seconds
/// (default 2); `CUASM_FUZZ_SECS=3600 cargo test --release fuzz -- --nocapture` is the M0 one-hour run.
#[test]
fn fuzz_no_panic() {
    const FRAGS: &[&str] = &[
        ".org",
        ".db",
        ".dw",
        ".ds",
        ".bank",
        ".phase",
        ".dephase",
        ".include",
        ".incbin",
        ".assert",
        ".cpu",
        ".case",
        ".machine",
        "none",
        "test8",
        "nop",
        "ld",
        "a",
        "jr",
        "jp",
        "X",
        "Y",
        ".l",
        "X.l",
        "$",
        "0x",
        "0xFFFF",
        "0x10000",
        "-",
        "+",
        "*",
        "/",
        "%",
        "<<",
        ">>",
        "&&",
        "||",
        "?",
        ":",
        "(",
        ")",
        "#",
        ",",
        "=",
        "?=",
        "@",
        "'",
        "\"",
        "\\",
        "lo(",
        "hi(",
        "bank(",
        "1",
        "0",
        "-1",
        "255",
        "256",
        "9223372036854775807",
        "\"s\"",
        "'c'",
        ";",
        "size=",
        "fill=",
        "base=",
        "number=",
        "\"inc.inc\"",
        "\"b.bin\"",
        "\t",
        " ",
        "é",
        "0b",
        "_",
        "~",
        "!",
        "af'",
        "sc61860",
        "jrz",
        "jrnzm",
        "loop",
        "lp",
        "cal",
        "ptc",
        "dtc",
        "lidp",
        "EQU",
        "ORG",
        "DL",
        "CASE1",
        "&B",
        ".H",
    ];
    const SEED: &[&str] = &[
        ".cpu test8",
        ".org 0x100",
        "START: nop",
        ".loop: jr .loop",
        "X = $ - START",
        ".db X, 'A', \"str\"",
        ".dw START, 0x1234",
        ".bank B, size=0x10, base=0x4000, number=1",
        ".phase 0x7B00",
        ".dephase",
        ".include \"inc.inc\"",
        ".incbin \"b.bin\", 1, 1",
        ".assert X >= 0",
        "ld a, (START + 1)",
        "Y ?= 3",
        "F = 0x4008 @ 3",
        ".db bank(F)",
        ".ds 3, 0",
        "jp START.loop",
        ".cpu sc61860",
        "jrnz START",
        "lp 0x3F",
        "cal 0x1FFF",
        "ptc 2, START",
        "dtc",
        ".case 1, START",
        "K EQU $41",
        "        LIA K.H",
        "        CASE1 2,START",
    ];
    let secs: u64 = std::env::var("CUASM_FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let mut seed: u64 =
        std::env::var("CUASM_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut runs = 0u64;
    while std::time::Instant::now() < deadline {
        let mut src = String::new();
        for _ in 0..1 + rnd(12) {
            let line: String = match rnd(3) {
                0 => (0..rnd(8)).map(|_| FRAGS[rnd(FRAGS.len())]).collect::<Vec<_>>().join(if rnd(2) == 0 {
                    " "
                } else {
                    ""
                }),
                1 => SEED[rnd(SEED.len())].to_string(),
                _ => {
                    let mut b = SEED[rnd(SEED.len())].as_bytes().to_vec();
                    for _ in 0..1 + rnd(3) {
                        let i = rnd(b.len() + 1);
                        match rnd(3) {
                            0 if i < b.len() => {
                                b.remove(i);
                            }
                            1 => b.insert(i, FRAGS[rnd(FRAGS.len())].as_bytes()[0]),
                            _ => b.insert(i, rnd(128) as u8),
                        }
                    }
                    String::from_utf8_lossy(&b).into_owned()
                }
            };
            src.push_str(&line);
            src.push('\n');
        }
        let inc: String = (0..rnd(3)).map(|_| SEED[rnd(SEED.len())]).collect::<Vec<_>>().join("\n");
        let mut r = MemResolver::new();
        r.add("main.asm", src.as_bytes()).add("inc.inc", inc.as_bytes()).add("b.bin", vec![1u8, 2, 3]);
        let opts = Options { defines: vec![("Y".into(), rnd(3) as i64)], ..Default::default() };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let a = assemble("main.asm", &mut r, &opts);
            let _ = (a.listing(), a.debug_json(), a.sym_file(), a.render_diagnostics());
            let _ = crate::convert::convert("sc61", &src);
        }));
        assert!(result.is_ok(), "panic on input:\n{src}\n---- inc.inc:\n{inc}");
        runs += 1;
    }
    eprintln!("fuzz: {runs} sources in {secs} s, no panic");
}

#[test]
fn relative_paths() {
    use crate::relative_path;
    assert_eq!(relative_path("/a/b/x.asm", "/a/b"), "x.asm");
    assert_eq!(relative_path("/a/src/x.asm", "/a/out"), "../src/x.asm");
    assert_eq!(relative_path("/a/b/./c/../x.asm", "/a/b/"), "x.asm");
    assert_eq!(relative_path("/x.asm", "/a/b"), "../../x.asm");
    assert_eq!(relative_path("src/x.asm", ""), "src/x.asm");
    assert_eq!(relative_path("src/x.asm", "src"), "x.asm");
    assert_eq!(relative_path("x.asm", "/a"), "x.asm"); // no shared root: as it is
}
