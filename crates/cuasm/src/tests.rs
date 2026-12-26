//! Tests of the passes, through the public API, with the `none` and `test8` CPUs.

use crate::{Assembly, MemResolver, Options, Severity, Span, SymbolKind, Target, assemble};

pub(crate) fn asm_with(files: &[(&str, &str)], opts: &Options) -> Assembly {
    let mut r = MemResolver::new();
    for (p, t) in files {
        r.add(p, t.as_bytes());
    }
    assemble(files[0].0, &mut r, opts)
}

pub(crate) fn asm(src: &str) -> Assembly {
    asm_with(&[("main.asm", src)], &Options::default())
}

/// The bytes of the single output, or panics with the diagnostics.
pub(crate) fn bytes(src: &str) -> Vec<u8> {
    let a = asm(src);
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.outputs.len(), 1, "outputs: {:?}", a.outputs);
    a.outputs[0].bytes.clone()
}

/// The messages of all errors.
pub(crate) fn errors(src: &str) -> Vec<String> {
    asm(src).diagnostics.iter().filter(|d| d.severity == Severity::Error).map(|d| d.message.clone()).collect()
}

pub(crate) fn first_error(src: &str) -> String {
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
    assert_eq!(first_error(".cpu pdp11"), "unknown cpu `pdp11`; known: none, sc61860, lh5801, lh5803, z80, z80u");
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
    assert_eq!(first_error(".machine pc1600"), "`.machine pc1600` needs cpu lh5801 or lh5803 or z80 or z80u");
}

#[test]
fn machines_and_modules() {
    let a = asm(".cpu lh5801\n.machine pc1500, PC1500A\n.machine pc1600\n.mem ce161, CE163F\n.mem2 ce1601m");
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.machines, ["pc1500", "pc1500a", "pc1600"]);
    assert_eq!(a.mems, [vec!["ce161".to_string(), "ce163f".into()], vec![], vec!["ce1601m".into()]]);
    assert!(a.debug_json().contains("  \"machines\": [\"pc1500\", \"pc1500a\", \"pc1600\"],\n"));
    assert!(a.debug_json().contains("  \"mem\": {\"mem\": [\"ce161\", \"ce163f\"], \"mem2\": [\"ce1601m\"]},\n"));
    assert!(
        asm(".cpu sc61860\n.machine pc1260, pc1261, pc1262, pc1350, pc1360, pc1401, pc1402, pc1403, pc1403h, pc1421, pc1460, pc1475")
            .ok()
    );

    let e = |src: &str| first_error(&format!(".cpu lh5801\n{src}"));
    assert_eq!(e(".machine pc1401"), "`.machine pc1401` needs cpu sc61860");
    assert_eq!(e(".machine pc1500, pc1500"), "`.machine` names `pc1500` twice");
    assert_eq!(e(".machine pc1500\n.machine pc1500"), "`.machine` names `pc1500` twice");
    assert!(e(".machine pc1450").starts_with("unknown machine `pc1450`; known: pc1260, pc1261, pc1262, pc1350,"));
    assert_eq!(
        first_error(".cpu lh5803\n.machine pc1500"),
        "`.machine pc1500` needs cpu lh5801",
        "the LH5803 is the PC-1600's"
    );
    assert_eq!(
        e(".machine pc1500\n.mem ce1600m"),
        "unknown module `ce1600m` for `.mem`; known: ce151, ce155, ce161, ce1638, ce163f"
    );
    assert_eq!(e(".machine pc1500\n.mem ce161, ce161"), "`.mem` names `ce161` twice");
    assert_eq!(e(".machine pc1600\n.mem ce161"), "`.mem` needs `.machine` `pc1500` or `pc1500a`");
    assert_eq!(
        e(".machine pc1500\n.mem1 ce161"),
        "`.mem1` needs `.machine` `pc1350` or `pc1360` or `pc1460` or `pc1475` or `pc1600`"
    );
    assert_eq!(e(".mem ce161"), "`.mem` needs `.machine` `pc1500` or `pc1500a`");
    assert!(e(".machine pc1600\n.mem1 superramr4").starts_with("unknown module `superramr4` for `.mem1`"));
    assert_eq!(e(".machine"), "expected a machine name");
    // The slots of the PC-1360 take its RAM cards only, the PC-1600's none of them.
    let a = asm(
        ".cpu sc61860\n.machine pc1360, pc1403\n.mem1 card8k, CARD32K\n.mem2 card2k\n.if mem1(card32k)\nnopw\n.endif",
    );
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(a.mems, [vec![], vec!["card8k".to_string(), "card32k".into()], vec!["card2k".into()]]);
    assert_eq!(a.outputs[0].bytes.len(), 1);
    assert_eq!(
        first_error(".cpu sc61860\n.machine pc1360\n.mem1 ce1600m"),
        "module `ce1600m` does not fit `.mem1`: pc1360 takes card2k, card4k, card8k, card16k, card32k"
    );
    // The PC-1350's one slot takes two of them.
    assert!(asm(".cpu sc61860\n.machine pc1350\n.mem1 card8k, card16k\nnopw").ok());
    assert_eq!(
        first_error(".cpu sc61860\n.machine pc1350\n.mem1 card32k"),
        "module `card32k` does not fit `.mem1`: pc1350 takes card8k, card16k"
    );
    // The PC-1475's two take 64 KB too, the PC-1360's do not.
    assert!(asm(".cpu sc61860\n.machine pc1475\n.mem1 card32k\n.mem2 card64k\nnopw").ok());
    assert_eq!(
        first_error(".cpu sc61860\n.machine pc1360\n.mem2 card64k"),
        "module `card64k` does not fit `.mem2`: pc1360 takes card2k, card4k, card8k, card16k, card32k"
    );
    // The PC-1460's one slot takes them all.
    assert!(asm(".cpu sc61860\n.machine pc1460\n.mem1 card2k, card4k, card8k, card16k, card32k\nnopw").ok());
    assert_eq!(
        first_error(".cpu sc61860\n.machine pc1460\n.mem2 card8k"),
        "`.mem2` needs `.machine` `pc1360` or `pc1475` or `pc1600`"
    );
    assert!(
        e(".machine pc1600\n.mem2 card8k").starts_with("module `card8k` does not fit `.mem2`: pc1600 takes ce161,")
    );
    assert_eq!(
        first_error(".cpu sc61860\n.machine pc1403\n.mem1 card8k"),
        "`.mem1` needs `.machine` `pc1350` or `pc1360` or `pc1460` or `pc1475` or `pc1600`"
    );
    assert_eq!(
        first_error(".cpu sc61860\n.machine pc1360\n.mem ce155"),
        "`.mem` needs `.machine` `pc1500` or `pc1500a`"
    );
    let opts = Options { mems: [None, Some(vec!["ce155".into()]), None], ..Default::default() };
    let a = asm_with(&[("m.asm", ".cpu sc61860\n.machine pc1360\n.mem1 card8k\nnopw")], &opts);
    assert!(a.render_diagnostics().contains("--mem1: module `ce155` does not fit `.mem1`: pc1360"));
    // The PC-1401's ROM sources have a local label `.mem`: it stays one.
    let a = asm(".cpu lh5801\nL: nop\nbch .mem\n.mem: nop\n.mem1: .dw .mem1");
    assert!(a.ok(), "{}", a.render_diagnostics());
}

#[test]
fn given_machine_and_modules_replace_the_directives() {
    use crate::machine::parse_names;
    let src = ".cpu lh5801\n.machine pc1500\n.mem ce163f\n.if machine(pc1500a)\n.org 0x7C01\n\
               .elif mem(ce163f) || mem(ce1638)\n.org 0x0112\n.elif mem(ce155)\n.org 0x38C5\n.else\n.org 0x40C5\n.endif\nnop";
    let with = |machine: Option<&str>, mem: Option<&str>| {
        let opts = Options {
            machines: machine.map(parse_names),
            mems: [mem.map(parse_names), None, None],
            ..Default::default()
        };
        asm_with(&[("m.asm", src)], &opts)
    };
    let a = with(None, None);
    assert_eq!((a.outputs[0].start, a.machines.clone()), (0x0112, vec!["pc1500".to_string()]));
    let a = with(Some("pc1500a"), None);
    assert!(a.ok(), "{}", a.render_diagnostics());
    assert_eq!(
        (a.outputs[0].start, a.machines.clone(), a.mems[0].clone()),
        (0x7C01, vec!["pc1500a".into()], vec!["ce163f".into()])
    );
    let a = with(None, Some("ce155"));
    assert_eq!((a.outputs[0].start, a.mems[0].clone()), (0x38C5, vec!["ce155".to_string()]));
    let a = with(None, Some("none"));
    assert_eq!((a.outputs[0].start, a.mems[0].len()), (0x40C5, 0));
    assert_eq!(with(Some("PC1500, pc1500a"), Some("CE1638")).machines, ["pc1500", "pc1500a"]);
    // Checked where they are given: known, with the CPU, the slot with a machine that has it.
    let says = |m: Option<&str>, mem: Option<&str>, text: &str| {
        let a = with(m, mem);
        assert!(a.diagnostics.iter().any(|d| d.message.starts_with(text)), "{text}: {}", a.render_diagnostics());
    };
    says(Some("pc1450"), None, "--machine: unknown machine `pc1450`");
    says(Some("pc1403"), None, "--machine: `.machine pc1403` needs cpu sc61860");
    says(None, Some("ce1601m"), "--mem: unknown module `ce1601m` for `.mem`");
    says(Some("pc1600"), Some("ce161"), "--mem: `.mem` needs `.machine` `pc1500` or `pc1500a`");
}

#[test]
fn conditions_ask_for_machine_and_modules() {
    // memtest's placement, derived from the machine and the module.
    let pick = "\n.if machine(pc1500a)\n.org 0x7C01\n.elif mem(ce163f)\n.org 0x0112\n.elif mem(ce161)\n.org 0x00C5\n\
                .elif mem(ce155)\n.org 0x38C5\n.else\n.org 0x40C5\n.endif\nnop";
    for (setting, start) in [
        (".machine pc1500a\n.mem ce161", 0x7C01),
        (".machine pc1500\n.mem ce163f", 0x0112),
        (".machine pc1500\n.mem ce161", 0x00C5),
        (".machine pc1500\n.mem ce155", 0x38C5),
        (".machine pc1500", 0x40C5),
    ] {
        let a = asm(&format!(".cpu lh5801\n{setting}{pick}"));
        assert!(a.ok(), "{setting}: {}", a.render_diagnostics());
        assert_eq!(a.outputs[0].start, start, "{setting}");
    }
    // Only what is given above the condition counts; a name must exist.
    assert!(asm(".cpu lh5801\n.if machine(pc1500)\n.assert 0\n.endif\n.machine pc1500").ok());
    assert!(asm(".cpu lh5801\n.machine pc1600\n.mem2 ce161\n.if mem2(CE161) && !mem1(ce161)\nnop\n.endif").ok());
    assert_eq!(
        first_error(".cpu none\n.if machine(pc1450)\n.endif").split(';').next(),
        Some("unknown machine `pc1450`")
    );
    assert!(first_error(".cpu none\n.if mem(ce1600m)\n.endif").starts_with("unknown module `ce1600m` for `.mem`"));
    assert_eq!(first_error(".cpu none\n.if machine(0x10)\n.endif"), "`machine()` takes a machine name");
    assert_eq!(
        first_error(".cpu none\nX = machine(pc1500)"),
        "`machine()` can only be used in a condition (`.if`, `.elif`)"
    );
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
fn entry_and_usage_want_a_machine() {
    let warnings = |src: &str| -> Vec<String> {
        let a = asm(src);
        assert!(a.ok(), "{}", a.render_diagnostics());
        a.diagnostics.iter().filter(|d| d.severity == Severity::Warning).map(|d| d.message.clone()).collect()
    };
    assert_eq!(
        warnings(".cpu test8\n.entry S\n.usage \"CALL &{S}\"\n.usage \"again\"\nS: nop"),
        [
            "`.entry` without `.machine`: the run address is for the file a loader (sde) makes for a machine, and none is named",
            "`.usage` without `.machine`: the text is for the file a loader (sde) makes for a machine, and none is named",
        ]
    );
    assert!(warnings(".cpu z80\n.machine pc1600\n.entry S\n.usage \"CALL &{S}\"\nS: nop").is_empty());
}

/// The run address is metadata of every SC61860 machine, one without a disk drive too.
#[test]
fn entry_on_every_sc61860_machine() {
    let sc61860 = |m: &&str| crate::machine::find(m).unwrap().cpus.contains(&"sc61860");
    for m in crate::machine::available_names().into_iter().filter(sc61860) {
        let a = asm(&format!(".cpu sc61860\n.machine {m}\n.entry GO\n.org 0x3900\nrtn\nGO: rtn"));
        assert!(a.ok() && a.diagnostics.is_empty(), "{m}: {}", a.render_diagnostics());
        assert_eq!(a.entry.map(|(address, _)| address), Some(0x3901), "{m}");
        assert!(a.debug_json().contains("\"entry\": 14593"), "{m}: {}", a.debug_json());
    }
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
    let opts = Options { warnings: crate::Warnings { cross_bank: false }, ..Default::default() };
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
    assert_eq!(a.error_count(), 100); // the ones shown; "too many errors" is a note
    let last = a.diagnostics.last().unwrap();
    assert_eq!(
        (last.severity, last.message.as_str()),
        (Severity::Note, "too many errors; stopped reporting after 100")
    );
    assert!(!a.ok());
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

// ---------------------------------------------------------------- conditions (syntax §10)

fn with_defines(src: &str, defines: &[(&str, i64)]) -> Assembly {
    let opts = Options { defines: defines.iter().map(|(n, v)| (n.to_string(), *v)).collect(), ..Default::default() };
    asm_with(&[("main.asm", src)], &opts)
}

fn ok_bytes(a: &Assembly) -> Vec<u8> {
    assert!(a.ok(), "{}", a.render_diagnostics());
    a.outputs.first().map(|o| o.bytes.clone()).unwrap_or_default()
}

#[test]
fn conditions_choose_a_branch() {
    let src = |c: &str| format!(".if {c}\n.db 1\n.elif X == 2\n.db 2\n.else\n.db 3\n.endif\n.db 9");
    assert_eq!(bytes(&format!("X = 2\n{}", src("X == 1"))), vec![2, 9]);
    assert_eq!(bytes(&format!("X = 1\n{}", src("X == 1"))), vec![1, 9]);
    assert_eq!(bytes(&format!("X = 5\n{}", src("X == 1"))), vec![3, 9]);
    // Nested: an inner true branch inside an outer false one stays skipped.
    assert_eq!(bytes(".if 0\n.if 1\n.db 1\n.endif\n.else\n.db 2\n.endif"), vec![2]);
    assert_eq!(bytes(".ifdef X\n.db 1\n.endif\nX = 1\n.ifdef X\n.db 2\n.endif\n.ifndef Y\n.db 3\n.endif"), vec![2, 3]);
    assert_eq!(bytes("A = 1\n.if defined(A) && !defined(B)\n.db 1\n.endif"), vec![1]);
    // A local constant in the current scope.
    assert_eq!(bytes("G:\n.x = 1\n.if .x\n.db 1\n.endif\n.ifdef .x\n.db 2\n.endif"), vec![1, 2]);
}

#[test]
fn skipped_lines_do_not_exist() {
    // Not parsed, no include read, no symbols.
    assert_eq!(bytes(".if 0\n  garbage @@ 'x\n.include \"missing.inc\"\nL: .db 1\n.endif\n.db 2"), vec![2]);
    assert_eq!(first_error(".if 0\nL: .db 1\n.endif\n.db L"), "undefined symbol `L`");
    // Two branches may define the same name.
    assert_eq!(bytes("F = 0\n.if F\nV = 1\n.else\nV = 2\n.endif\n.db V"), vec![2]);
}

#[test]
fn conditions_take_defines() {
    // -D reaches conditions without `?=`, and counts as used.
    let a = with_defines(".if F\n.db 1\n.endif\n.ifdef G\n.db 2\n.endif", &[("F", 1), ("G", 0)]);
    assert_eq!(ok_bytes(&a), vec![1, 2]);
    assert!(a.diagnostics.is_empty(), "{}", a.render_diagnostics());
    // With `?=`, the -D value; without -D, the default.
    let src = "F ?= 0\n.if F\n.db 1\n.else\n.db 0\n.endif";
    assert_eq!(ok_bytes(&with_defines(src, &[("F", 1)])), vec![1]);
    assert_eq!(bytes(src), vec![0]);
    // A -D read by nothing is still reported.
    let a = with_defines(".if 0\n.if F\n.endif\n.endif\n.db 0", &[("F", 1)]);
    assert_eq!(a.diagnostics[0].message, "-D F: the source has no `F ?= …`");
}

#[test]
fn conditions_refuse_forward_references_labels_and_dollar() {
    assert_eq!(
        first_error(".if X\n.endif\nX = 1"),
        "`X` is not defined above this line; `.ifdef X` tests whether it is"
    );
    assert!(first_error("L: .db 0\n.if L\n.endif").starts_with("`L` is a label: its address is known only after"));
    assert!(
        first_error("L: .db 0\nC = L + 1\n.if C\n.endif")
            .starts_with("`C` cannot be used in a condition: `L` is a label")
    );
    assert_eq!(first_error(".if $\n.endif"), "`$` cannot be used in a condition; check addresses with `.assert`");
    assert_eq!(first_error("C = $\n.if C\n.endif").split(':').next().unwrap(), "`C` cannot be used in a condition");
    assert_eq!(first_error(".db defined(X)"), "`defined()` can only be used in a condition (`.if`, `.elif`)");
}

#[test]
fn a_failed_condition_takes_no_branch() {
    let a = asm(".if Y\n.db 1\n.elif 1\n.db 2\n.else\n.db 3\n.endif\n.db 4");
    assert_eq!(a.error_count(), 1, "{}", a.render_diagnostics());
}

#[test]
fn conditions_balance_per_file() {
    assert_eq!(first_error(".endif"), "`.endif` without `.if`");
    assert_eq!(first_error(".else"), "`.else` without `.if`");
    assert_eq!(first_error(".if 1\n.else\n.else\n.endif"), "`.else` after `.else`");
    assert_eq!(first_error(".if 1\n.else\n.elif 1\n.endif"), "`.elif` after `.else`");
    assert_eq!(first_error(".if 1\n.db 0"), "`.if` is not closed in main.asm");
    assert_eq!(first_error("X: .if 1\n.endif"), "`.if` stands alone: no label on its line");
    assert_eq!(first_error(".if 1 2\n.endif"), "unexpected number 2 at the end of the statement");
    let a = asm_with(&[("main.asm", ".include \"a.inc\"\n.endif"), ("a.inc", ".if 1\n")], &Options::default());
    let errs: Vec<_> = a.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(errs, ["`.if` is not closed in a.inc", "`.endif` without `.if`"]);
}

#[test]
fn hasbank_tells_whether_a_symbol_has_a_bank() {
    assert_eq!(bytes("F = 1 @ 3\nG = 2\n.db hasbank(F), hasbank(G)"), vec![1, 0]);
    let a = asm(".bank B, number=2\nL: .db hasbank(L)\n.bank C\nM: .db hasbank(M)");
    assert_eq!((a.outputs[0].bytes.clone(), a.outputs[1].bytes.clone()), (vec![1], vec![0]));
    assert_eq!(first_error(".db hasbank(Q)"), "undefined symbol `Q`");
    assert_eq!(first_error(".db hasbank(1)"), "`hasbank()` takes a symbol");
}

// ---------------------------------------------------------------- macros (syntax §11)

#[test]
fn macros_substitute_arguments() {
    assert_eq!(bytes(".macro twice v\n.db v, v\n.endm\ntwice 7\ntwice 1 + 1"), vec![7, 7, 2, 2]);
    // Commas inside strings, characters and parentheses do not split.
    assert_eq!(
        bytes(".macro m a, b, c\n.db a, b, c\n.endm\nm \"x,y\", ',', lo((0x1234))"),
        vec![b'x', b',', b'y', b',', 0x34]
    );
    // Plain text: precedence is the body's business.
    assert_eq!(bytes(".macro dbl n\n.db n * 2, (n) * 2\n.endm\ndbl 1 + 2"), vec![5, 6]);
    // Not inside strings, comments or `Global.local` names.
    assert_eq!(bytes(".macro m v\n.db \"v\", v ; v\n.endm\nm 1"), vec![b'v', 1]);
    // `$` is the address of the expanded statement.
    assert_eq!(bytes(".macro here\n.db $\n.endm\n.org 5\n.db 0\nhere\nhere"), vec![0, 6, 7]);
    // A constant line is never a call.
    assert_eq!(bytes(".macro X\n.db 1\n.endm\nX = 3\n.db X\nX"), vec![3, 1]);
}

#[test]
fn macro_argument_errors() {
    let m = ".macro m a, b\n.db a, b\n.endm\n";
    assert_eq!(first_error(&format!("{m}m 1")), "macro `m` takes 2 arguments, 1 given");
    assert_eq!(first_error(&format!("{m}m 1,")), "argument 2 of macro `m` is empty");
    assert_eq!(first_error(".macro z\n.endm\nz 1"), "macro `z` takes no arguments, 1 given");
}

#[test]
fn macro_locals_belong_to_the_expansion() {
    let src = ".cpu test8\n.macro w\n.l: jr .l\n.endm\nS: nop\nw\nw\n.x: jr .x";
    let a = asm(src);
    assert_eq!(ok_bytes(&a), vec![0, 4, 0xFE, 4, 0xFE, 4, 0xFE]);
    assert_eq!(value(&a, "w#1.l"), 1);
    assert_eq!(value(&a, "w#2.l"), 3);
    // The caller's scope is unchanged: `.x` is `S.x`.
    assert_eq!(value(&a, "S.x"), 5);
    // A local name passed as an argument is the caller's.
    let a = asm(".cpu test8\n.macro j t\njr t\n.endm\nC: nop\n.x: nop\nj .x");
    assert_eq!(ok_bytes(&a), vec![0, 0, 4, 0xFD]);
    // ... also from inside an expansion.
    let a = asm(".cpu test8\n.macro j t\njr t\n.endm\n.macro o\n.y: nop\nj .y\n.endm\nC: o");
    assert_eq!(ok_bytes(&a), vec![0, 4, 0xFD]);
    // Other labels are global: defining one twice is an error.
    assert_eq!(first_error(".macro g\nG: .db 0\n.endm\ng\ng"), "`G` is already defined");
}

#[test]
fn macros_nest_but_do_not_recurse() {
    assert_eq!(bytes(".macro in v\n.db v\n.endm\n.macro out v\nin v\nin v + 1\n.endm\nout 1"), vec![1, 2]);
    assert_eq!(first_error(".macro a\nb\n.endm\n.macro b\na\n.endm\na"), "macro `a` calls itself: a → b → a");
    let mut src = String::new();
    for k in 0..40 {
        src.push_str(&format!(".macro m{k}\nm{}\n.endm\n", k + 1));
    }
    src.push_str(".macro m40\n.db 0\n.endm\nm0");
    assert_eq!(first_error(&src), "macro calls nested deeper than 32");
    // Conditions in a body are decided per expansion.
    assert_eq!(bytes(".macro m n\n.if n > 1\n.db 1\n.else\n.db 0\n.endif\n.endm\nm 2\nm 0"), vec![1, 0]);
}

#[test]
fn macro_expansions_are_capped() {
    // 2^21 lines: stops at the cap instead of running out of memory.
    let mut src = String::from(".macro m0\n; nothing\n.endm\n");
    for k in 1..=21 {
        src.push_str(&format!(".macro m{k}\nm{p}\nm{p}\n.endm\n", p = k - 1));
    }
    src.push_str("m21");
    let start = std::time::Instant::now();
    let errs = errors(&src);
    assert_eq!(errs, ["macro expansions grow beyond 1000000 lines"]);
    assert!(start.elapsed().as_secs() < 60);
}

#[test]
fn macro_definitions() {
    assert_eq!(first_error("m\n.macro m\n.endm"), "macro `m` is used before its definition");
    assert_eq!(first_error(".cpu test8\n.macro nop\n.endm"), "`nop` is a mnemonic of cpu test8; it cannot be a macro");
    assert_eq!(first_error(".macro nop\n.endm\n.cpu test8"), "`nop` is a mnemonic of cpu test8; it cannot be a macro");
    assert_eq!(
        first_error(".cpu test8\n.macro m a\n.endm"),
        "`a` is a register of cpu test8; it cannot be a parameter"
    );
    assert_eq!(first_error(".macro m p, p\n.endm"), "parameter `p` is given twice");
    assert_eq!(first_error(".macro m.x\n.endm"), "`m.x`: a macro name has no `.`");
    assert_eq!(first_error(".macro m\n.db 0"), "`.macro` without `.endm` in this file");
    assert_eq!(first_error(".endm"), "`.endm` without `.macro`");
    assert_eq!(first_error(".macro m\n.macro n\n.endm"), "a macro cannot be defined inside another (`.endm` missing?)");
    assert_eq!(first_error(".macro m\n.include \"x\"\n.endm"), "`.include` cannot be used in a macro body");
    assert_eq!(first_error(".macro m\n.if 1\n.endm"), "the body's conditions are not closed: `.endif` missing");
    assert_eq!(first_error(".macro m\n.endif\n.endm"), "`.endif` without `.if` in this macro body");
    assert_eq!(
        first_error(".macro m\n.db 'ab'\n.endm").split(';').next().unwrap(),
        "a character literal holds one character: `'A'`"
    );
    assert_eq!(first_error("L: .macro m\n.endm"), "`.macro` stands alone: no label on its line");
    // The same definition again is fine (an include read twice); another is an error.
    assert_eq!(bytes(".macro m\n.db 1\n.endm\n.macro m\n.db 1\n.endm\nm"), vec![1]);
    assert_eq!(
        first_error(".macro m\n.db 1\n.endm\n.macro m\n.db 2\n.endm"),
        "macro `m` is already defined, differently"
    );
    // In a skipped block, a definition is skipped whole, its conditions too.
    assert_eq!(
        first_error(".if 0\n.macro m\n.if 1\n.endm\n.endif\nm"),
        "no cpu: start the source with `.cpu NAME` or pass --cpu"
    );
    // Macros live apart from symbols.
    assert_eq!(bytes(".macro B\n.db B\n.endm\nB = 4\nB"), vec![4]);
}

#[test]
fn diagnostics_in_an_expansion_point_at_the_call() {
    let a = asm_with(
        &[("main.asm", ".include \"m.inc\"\n  .db 0\n  big 300 ; call"), ("m.inc", ".macro big v\n  .db v\n.endm\n")],
        &Options::default(),
    );
    let text = a.render_diagnostics();
    assert!(text.starts_with("main.asm:3:3: error: 300 (0x12C) does not fit in a byte"), "{text}");
    assert!(text.contains("    3 |   big 300 ; call\n      |   ^~~~~~~\n"), "{text}");
    assert!(text.contains("m.inc:2:3: note: in macro `big`\n    2 |   .db v\n      |   ^~~~~\n"), "{text}");
    // Nested: one note per level.
    let a = asm(".macro in v\n.db v\n.endm\n.macro out v\nin v\n.endm\nout 300");
    let d = &a.diagnostics[0];
    assert_eq!(d.span.unwrap().line, 7);
    let notes: Vec<_> = d.notes.iter().map(|n| (n.message.as_str(), n.span.unwrap().line)).collect();
    assert_eq!(notes, [("in macro `in`", 2), ("called from macro `out`", 5)]);
}

#[test]
fn expansions_map_to_the_call_line() {
    let a = asm(".cpu test8\n.macro m\nnop\nX: nop\n.endm\nS: m\nnop");
    assert!(a.ok(), "{}", a.render_diagnostics());
    let lines: Vec<_> = a.lines.iter().map(|r| (r.run, r.len, r.span.line, r.span.col)).collect();
    assert_eq!(lines, [(0, 2, 6, 4), (2, 1, 7, 1)]);
    let x = a.symbols.iter().find(|s| s.name == "X").unwrap();
    assert_eq!(x.defined_at.line, 6);
}

#[test]
fn farcall_as_a_macro() {
    let fc = ".cpu test8\n.macro farcall target\n.assert hasbank(target), \"farcall needs a constant with a bank: use call\"\n.db 0xE7\n.db hasbank(target) ? bank(target) : 0\n.dw target\n.endm\n";
    assert_eq!(bytes(&format!("{fc}B3RDSK = 0x4008 @ 3\nfarcall B3RDSK")), vec![0xE7, 3, 0x08, 0x40]);
    let errs = errors(&format!("{fc}MYSUB = 0x4008\nfarcall MYSUB"));
    assert_eq!(errs, ["assertion failed: farcall needs a constant with a bank: use call"]);
}

// ---------------------------------------------------------------- references (more in golden/refs.asm)

#[test]
fn references_of_incbin_nested_macros_and_skipped_lines() {
    let src = "\
.cpu test8
.macro inner v
.db v
.endm
.macro outer w
inner w
.endm
X = 1
outer X
.if 0
.db X
.endif
.incbin \"sub/f.bin\"
";
    let a = asm_with(&[("main.asm", src), ("sub/f.bin", "\u{1}")], &Options::default());
    assert!(a.ok(), "{}", a.render_diagnostics());
    let refs: Vec<(u32, u32, Target)> = a.references.iter().map(|r| (r.span.line, r.span.col, r.target)).collect();
    let x = Target::Symbol(a.symbols.iter().position(|s| s.name == "X").unwrap());
    assert_eq!(
        refs,
        [
            (3, 5, Target::Param(0, 0)), // `v` in inner's body
            (6, 1, Target::Macro(0)),    // `inner` called in outer's body
            (6, 7, Target::Param(1, 0)), // `w` there
            (9, 1, Target::Macro(1)),    // the call in the file
            (9, 7, x),                   // its argument, once (not again from the expansions)
        ]
    );
    assert_eq!((a.includes[0].path.as_str(), a.includes[0].binary, a.includes[0].span.line), ("sub/f.bin", true, 13));
}

#[test]
fn the_editor_lists_agree_with_the_assembler() {
    for name in crate::cpu::KNOWN.iter().chain(&["test8"]) {
        let c = crate::cpu::by_name(name).unwrap();
        for m in c.mnemonics() {
            assert!(c.is_mnemonic(m), "{name}: {m} listed but not a mnemonic");
        }
        for r in c.registers() {
            assert!(c.is_register(r), "{name}: {r} listed but not a register");
        }
    }
    assert!(crate::cpu::by_name("sc61860").unwrap().mnemonics().len() > 100);
}

// ---------------------------------------------------------------- .breakpoint

#[test]
fn breakpoint_is_metadata_in_source_order() {
    let src = ".cpu none\n.org 0x10\n.breakpoint LATER, 0x10\n.db 1\nLATER: .db 2\n.breakpoint 0x12\n";
    // No bytes of its own.
    assert_eq!(bytes(src), vec![1, 2]);
    let a = asm(src);
    let got: Vec<(u32, Option<i64>)> = a.breakpoints.iter().map(|b| (b.addr, b.bank)).collect();
    assert_eq!(got, [(0x11, None), (0x10, None), (0x12, None)]);
    assert!(a.debug_json().contains("\"breakpoints\": [{\"value\": 17, \"bank\": null}, {\"value\": 16, \"bank\": null}, {\"value\": 18, \"bank\": null}],"));
    assert!(asm(".cpu none\n.db 1").debug_json().contains("\"breakpoints\": [],"));
}

#[test]
fn breakpoint_needs_16_bit_addresses() {
    assert_eq!(first_error(".breakpoint 0x10000"), "`.breakpoint` 0x10000 is not a 16-bit address");
    assert_eq!(first_error(".breakpoint -1"), "`.breakpoint` -1 is not a 16-bit address");
    assert_eq!(first_error(".breakpoint NOWHERE"), "undefined symbol `NOWHERE`");
}

// ---------------------------------------------------------------- golden files

/// The references and includes, one per line: `file:line:col text -> what it stands for (where it is defined)`.
fn refs_text(a: &Assembly) -> String {
    let at = |s: Span| format!("{}:{}:{}", a.sources[s.source as usize].path, s.line, s.col);
    let text = |s: Span| {
        let line = a.sources[s.source as usize].text.lines().nth(s.line as usize - 1).unwrap_or("");
        line.get(s.col as usize - 1..(s.col + s.len) as usize - 1).unwrap_or("?").to_string()
    };
    let mut out = String::new();
    for r in &a.references {
        let what = match r.target {
            Target::Symbol(i) => {
                let s = &a.symbols[i];
                format!("{} {} ({})", s.kind.as_str(), s.name, at(s.defined_at))
            }
            Target::Macro(m) => format!("macro {} ({})", a.macros[m].name, at(a.macros[m].defined_at)),
            Target::Param(m, k) => {
                let (p, s) = &a.macros[m].params[k];
                format!("param {p} of {} ({})", a.macros[m].name, at(*s))
            }
            Target::MacroLocal(m, k) => {
                let (l, s) = &a.macros[m].locals[k];
                format!("macro-local {l} of {} ({})", a.macros[m].name, at(*s))
            }
        };
        out.push_str(&format!("{} {} -> {what}\n", at(r.span), text(r.span)));
    }
    for i in &a.includes {
        let kind = if i.binary { "incbin" } else { "include" };
        out.push_str(&format!("{} {} -> {kind} {}\n", at(i.span), text(i.span), i.path));
    }
    out
}

/// Each `tests/golden/X.asm` is assembled with the other files of the folder available; the listing, debug
/// info, symbol file, diagnostics, bytes and references must equal `X.lst`, `X.dbg.json`, `X.sym`, `X.err`,
/// `X.hex`, `X.refs`.
/// `CUASM_BLESS=1 cargo test golden` rewrites them. The tool version appears as `cuasm {VERSION}`.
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
        // `; golden: -D NAME=V -D FLAG` on the first line sets defines.
        let text = std::fs::read_to_string(dir.join(main)).unwrap();
        let mut opts = Options::default();
        if let Some(args) = text.lines().next().and_then(|l| l.strip_prefix("; golden:")) {
            for d in args.split("-D").map(str::trim).filter(|d| !d.is_empty()) {
                opts.defines.push(crate::parse_define(d).unwrap());
            }
        }
        let a = assemble(main, &mut r.clone(), &opts);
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
            ("refs", refs_text(&a)),
        ] {
            // The tool version is a placeholder so that a release bump does not touch every golden file.
            let got = got.replace(concat!("cuasm ", env!("CARGO_PKG_VERSION")), "cuasm {VERSION}");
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
/// (default 2); `CUASM_FUZZ_SECS=3600 cargo test --release fuzz -- --nocapture` is the one-hour run.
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
        ".entry",
        ".usage",
        ".breakpoint",
        "\"{X}\"",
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
        "z80",
        "ix",
        "iy",
        "(ix",
        "bit",
        "rst",
        "im",
        "djnz",
        "ex",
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
        ".if",
        ".elif",
        ".else",
        ".endif",
        ".ifdef",
        ".ifndef",
        ".macro",
        ".endm",
        "defined(",
        "hasbank(",
        "M",
        "R",
        "#1",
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
        ".macro M p, q\n.db p\n.l: jr .l\n.endm",
        "M 1, 2",
        "L: M .loop, (1, 2)",
        "M \"a,b\", ','",
        ".if Y\n.db 1\n.elif Y == 2\nM 3, 4\n.else\n.db 2\n.endif",
        ".ifdef X",
        ".ifndef Q",
        ".else",
        ".endif",
        ".endm",
        ".macro R\nR\n.endm\nR",
        ".if defined(Y) && hasbank(F)",
        "\tIF Y\n\tELSE\n\tENDIF",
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

#[test]
fn builtin_includes_come_last() {
    // Nothing on disk: the built-in file, named `<cuasm>/…`, in any case.
    for name in ["PC1600.inc", "pc1600.INC"] {
        let a = asm(&format!(".cpu z80\n.include \"{name}\"\n.org 0\n.dw CLS\n"));
        assert!(a.ok(), "{}", a.render_diagnostics());
        assert_eq!(a.outputs[0].bytes, [0x12, 0x01]);
        assert_eq!(a.sources[1].path, "<cuasm>/PC1600.inc");
    }
    // A file of that name beside the source wins.
    let a = asm_with(
        &[("main.asm", ".cpu z80\n.include \"PC1600.inc\"\n.org 0\n.dw CLS\n"), ("PC1600.inc", "CLS = 0x1234\n")],
        &Options::default(),
    );
    assert_eq!((a.outputs[0].bytes.as_slice(), a.sources[1].path.as_str()), ([0x34, 0x12].as_slice(), "PC1600.inc"));
    // Not for .incbin, nor for a path, nor for a name that is no built-in.
    for src in [".incbin \"PC1600.inc\"\n", ".include \"x/PC1600.inc\"\n", ".include \"PC9999.inc\"\n"] {
        let a = asm(&format!(".cpu z80\n.org 0\n{src}"));
        assert!(!a.ok(), "{src}");
    }
    // Every built-in assembles on its own under its machine's CPU; the shared one needs a machine (next test).
    for b in crate::builtin_includes().iter().filter(|b| crate::machine::find(b.machine).is_some()) {
        let cpu = match b.machine {
            "pc1600" if !b.name.contains("LH5803") => "z80",
            m => crate::machine::find(m).unwrap().cpus[0],
        };
        let a = asm(&format!(".cpu {cpu}\n.include \"{}\"\n", b.name));
        assert!(a.ok(), "{}: {}", b.name, a.render_diagnostics());
    }
}

/// `SC61860.inc` takes the machine's own include and start address by `.machine` and `.mem1`, and refuses what it has no
/// one address for.
#[test]
fn the_shared_sc61860_include_follows_the_machine() {
    let program = |lines: &str| {
        asm(&format!(
            ".cpu sc61860\n{lines}\n.include \"SC61860.inc\"\n.org PROG_START\nS: clear_screen\n show_text T, 2\n \
             wait_key\n rtn\nT: .db \"HI\"\n"
        ))
    };
    for (lines, include, start) in [
        (".machine pc1403h", "PC1403.inc", 0x8030),
        (".machine pc1403", "PC1403.inc", 0xE030),
        (".machine pc1401", "PC1401.inc", 0x3800),
        (".machine pc1402", "PC1401.inc", 0x2000),
        (".machine pc1421", "PC1421.inc", 0x3800),
        (".machine pc1261", "PC1261.inc", 0x4080),
        (".machine pc1460\n.mem1 card16k", "PC1460.inc", 0xC030),
        (".machine pc1360", "PC1360.inc", 0x8030),
        (".machine pc1360\n.mem1 card8k\n.mem2 card32k", "PC1360.inc", 0xE030),
        (".machine pc1475\n.mem1 card64k", "PC1475.inc", 0x8030),
        (".machine pc1350", "PC1350.inc", 0x6030),
        (".machine pc1350\n.mem1 card8k\nPC1350_V0 = 1", "PC1350-V0.inc", 0x4030),
    ] {
        let a = program(lines);
        assert!(a.ok(), "{lines}: {}", a.render_diagnostics());
        assert_eq!(
            (a.sources[2].path.as_str(), a.outputs[0].start),
            (format!("<cuasm>/{include}").as_str(), start),
            "{lines}"
        );
    }
    // Every card a machine takes moves the start by its size; 64 KB is seen in halves of 32 KB.
    for m in crate::machine::available_names().into_iter().filter_map(crate::machine::find) {
        let base = if m.name == "pc1350" { 0x6030 } else { 0x10030 };
        for card in m.modules(crate::machine::Slot::Mem1).iter().filter(|_| m.cpus == ["sc61860"]) {
            let kb: u32 = card.trim_start_matches("card").trim_end_matches('k').parse().unwrap();
            let a = program(&format!(".machine {}\n.mem1 {card}", m.name));
            assert!(a.ok(), "{} {card}: {}", m.name, a.render_diagnostics());
            assert_eq!(a.outputs[0].start, base - kb.min(32) * 1024, "{} {card}", m.name);
        }
    }
    for (lines, message) in [
        ("", "needs a .machine line"),
        (".machine pc1403, pc1403h", "needs one machine"),
        (".machine pc1360\n.mem1 card8k, card16k", "needs one card"),
        (".machine pc1260", "does not know the program start of the PC-1260"),
        (".machine pc1262", "does not know the program start of the PC-1262"),
    ] {
        let a = program(lines);
        assert!(!a.ok() && a.render_diagnostics().contains(message), "{lines}: {}", a.render_diagnostics());
    }
}
