//! The `cuasm` binary end to end: files written, names, exit codes.

use std::path::PathBuf;
use std::process::Command;

fn workdir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cuasm(dir: &PathBuf, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_cuasm")).args(args).current_dir(dir).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn writes_outputs_and_side_files() {
    let d = workdir("writes");
    std::fs::create_dir_all(d.join("inc")).unwrap();
    std::fs::write(d.join("inc/k.inc"), "K = 7\n").unwrap();
    std::fs::write(
        d.join("p.asm"),
        ".cpu none\n.include \"k.inc\"\nENTRY ?= 0x100\n.org ENTRY\n.db K\n.bank B1\n.org 0x4000\n.db 1, 2\n",
    )
    .unwrap();
    let (code, err) =
        cuasm(&d, &["-I", "inc", "-D", "ENTRY=0x7C01", "--list", "--sym", "--debug", "-o", "B1=one.bin", "p.asm"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read(d.join("p.bin")).unwrap(), vec![7]);
    assert_eq!(std::fs::read(d.join("one.bin")).unwrap(), vec![1, 2]);
    for f in ["p.lst", "p.sym", "p.dbg.json"] {
        assert!(d.join(f).is_file(), "{f} missing");
    }
    let dbg = std::fs::read_to_string(d.join("p.dbg.json")).unwrap();
    assert!(dbg.contains("\"file\": \"one.bin\", \"start\": 16384"), "{dbg}");
    assert!(dbg.contains("\"start\": 31745"), "{dbg}");
}

#[test]
fn debug_info_paths_are_relative_to_its_directory() {
    // cuasm runs in d, the source is in src/, its include in src/inc/, -o puts the outputs in out/.
    let d = workdir("relative");
    std::fs::create_dir_all(d.join("src/inc")).unwrap();
    std::fs::create_dir_all(d.join("out")).unwrap();
    std::fs::write(d.join("src/inc/k.inc"), "K = 7\n").unwrap();
    std::fs::write(d.join("src/p.asm"), ".cpu none\n.include \"inc/k.inc\"\n.org 0x100\n.db K\n").unwrap();
    let (code, err) = cuasm(&d, &["--debug", "-o", "out/p.bin", "src/p.asm"]);
    assert_eq!(code, 0, "{err}");
    let dbg = std::fs::read_to_string(d.join("out/p.dbg.json")).unwrap();
    assert!(dbg.contains("\"path\": \"../src/p.asm\""), "{dbg}");
    assert!(dbg.contains("\"path\": \"../src/inc/k.inc\""), "{dbg}");
    assert!(dbg.contains("\"file\": \"p.bin\""), "{dbg}");
}

#[test]
fn errors_write_nothing_and_exit_1() {
    let d = workdir("errors");
    std::fs::write(d.join("e.asm"), ".db 300\n").unwrap();
    let (code, err) = cuasm(&d, &["--list", "e.asm"]);
    assert_eq!(code, 1);
    assert!(err.starts_with("e.asm:1:5: error: 300 (0x12C) does not fit in a byte"), "{err}");
    assert!(err.ends_with("cuasm: 1 error; nothing written\n"), "{err}");
    assert!(!d.join("e.bin").exists() && !d.join("e.lst").exists());
}

#[test]
fn long_options_take_an_attached_value() {
    let d = workdir("attached");
    std::fs::write(d.join("e.asm"), "\tfoo\n\tbar\n\tbaz\n").unwrap();
    let (code, err) = cuasm(&d, &["--cpu=z80", "--machine=pc1600", "--max-errors=1", "e.asm"]);
    assert_eq!(code, 1);
    assert!(err.contains("cuasm: note: too many errors; stopped reporting after 1\n"), "{err}");
    assert!(err.ends_with("cuasm: 1 error; nothing written\n"), "{err}");
    let (code, err) = cuasm(&d, &["--max-errors=x", "e.asm"]);
    assert_eq!(code, 2);
    assert!(err.contains("--max-errors: `x` is not a number"), "{err}");
}

#[test]
fn usage_errors_exit_2() {
    let d = workdir("usage");
    assert_eq!(cuasm(&d, &["--bogus"]).0, 2);
    assert_eq!(cuasm(&d, &[]).0, 2);
    assert_eq!(cuasm(&d, &["-D", "X=)", "a.asm"]).0, 2);
    assert_eq!(cuasm(&d, &["--version"]).0, 0);
    let (code, err) = cuasm(&d, &["-W", "size", "a.asm"]);
    assert_eq!(code, 2);
    assert!(err.contains("unknown warning -Wsize; known: cross-bank, no-cross-bank"), "{err}");
    // A name the option does not know is the command line's error; one that does not go with the source, the source's.
    std::fs::write(d.join("a.asm"), "\t.cpu z80\n\tnop\n").unwrap();
    for (args, text) in [
        (&["--cpu", "foo", "a.asm"][..], "unknown cpu `foo`; known: none, sc61860"),
        (&["--machine", "pc1600,foo", "a.asm"], "--machine: unknown machine `foo`; known: pc1260"),
        (&["--mem=foo", "a.asm"], "--mem: unknown module `foo` for `.mem`; known: ce151"),
        (&["--mem1", "cus256", "a.asm"], "--mem1: unknown module `cus256` for `.mem1`"),
    ] {
        let (code, err) = cuasm(&d, args);
        assert_eq!(code, 2, "{args:?}: {err}");
        assert!(err.starts_with(&format!("cuasm: error: {text}")), "{args:?}: {err}");
        assert_eq!(err.lines().count(), 1, "{args:?}: {err}");
    }
    assert!(!d.join("a.bin").exists());
    assert_eq!(cuasm(&d, &["--machine", "pc1403", "a.asm"]).0, 1);
    assert_eq!(cuasm(&d, &["--cpu", "Z80", "--mem1", "none", "a.asm"]).0, 0);
    let (code, err) = cuasm(&d, &["missing.asm"]);
    assert_eq!(code, 1);
    assert!(err.contains("cannot read missing.asm"), "{err}");
}

#[test]
fn an_input_not_read_exits_1() {
    let d = workdir("input");
    std::fs::write(d.join("x.bin"), [0u8; 4]).unwrap();
    std::fs::write(d.join("empty.bin"), []).unwrap();
    for (args, msg) in [
        (&["disasm", "--cpu", "z80", "missing.bin"][..], "cannot read missing.bin"),
        (&["disasm", "--cpu", "z80", "empty.bin"], "empty.bin is empty"),
        (&["disasm", "--cpu", "z80", "--names", "missing.sym", "x.bin"], "cannot read missing.sym"),
        (&["convert", "--from", "tasm", "missing.asm"], "cannot read missing.asm"),
    ] {
        let (code, err) = cuasm(&d, args);
        assert_eq!(code, 1, "{args:?}");
        assert!(err.contains(msg) && err.ends_with("cuasm: nothing written\n"), "{args:?}: {err}");
    }
    // A wrong command line stays 2.
    assert_eq!(cuasm(&d, &["include", "a", "b"]).0, 2);
    assert_eq!(cuasm(&d, &["include", "NOPE.inc"]).0, 2);
}

#[test]
fn convert_from_sc61_then_assemble() {
    let d = workdir("convert");
    std::fs::write(
        d.join("old.asm"),
        "; old\n\nK EQU $41\n        ORG $8000\nTOP:    LIA K\n        JRNZM TOP ; back\n",
    )
    .unwrap();
    let (code, err) = cuasm(&d, &["convert", "--from", "sc61", "old.asm", "-o", "new.asm"]);
    assert_eq!(code, 0, "{err}");
    let (code, err) = cuasm(&d, &["new.asm"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read(d.join("new.bin")).unwrap(), vec![0x02, 0x41, 0x29, 0x03]);

    std::fs::write(d.join("bad.asm"), "        ORG $8000\n        DS 3\n").unwrap();
    let (code, err) = cuasm(&d, &["convert", "--from", "sc61", "bad.asm", "-o", "bad2.asm"]);
    assert_eq!(code, 1);
    assert!(err.starts_with("bad.asm:2:9: error: sc61 `DS` is not converted"), "{err}");
    // The refused line is shown with a caret under the column, as for assembly errors.
    assert!(err.contains("    2 |         DS 3\n      |         ^\n"), "{err}");
    assert!(!d.join("bad2.asm").exists());
    let (code, err) = cuasm(&d, &["convert", "--from", "masm", "old.asm"]);
    assert_eq!((code, err.trim()), (2, "cuasm: error: unknown dialect `masm`; known: sc61, sdas, tasm, zasm"));

    // zasm: `.cpu z80` comes with the first `org`; `defb 1234H` is two bytes, as zasm writes it.
    std::fs::write(d.join("z.asm"), "K:  equ 0FEH\n    org 0C0C5H\nTOP: ld a,K\n    jr TOP\n    defb 1234H\n").unwrap();
    let (code, err) = cuasm(&d, &["convert", "--from", "zasm", "z.asm", "-o", "z2.asm"]);
    assert_eq!(code, 0, "{err}");
    let (code, err) = cuasm(&d, &["z2.asm"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read(d.join("z2.bin")).unwrap(), vec![0x3E, 0xFE, 0x18, 0xFC, 0x12, 0x34]);

    // A far-call macro of the include beside the source: its call becomes `farcall`, the macro a banked constant.
    std::fs::create_dir_all(d.join("far")).unwrap();
    std::fs::write(d.join("far/R.inc"), "B3RDSK macro\n\trst 20H\n\tdefb 03H\n\tdefw 4008H\n\tendm\n").unwrap();
    std::fs::write(d.join("far/p.asm"), "#target bin\n#include \"R.inc\"\n#code C, 0C0C5H\n\tB3RDSK\n").unwrap();
    for f in ["R.inc", "p.asm"] {
        let (code, err) = cuasm(&d, &["convert", "--from", "zasm", &format!("far/{f}"), "-o", f]);
        assert_eq!(code, 0, "{err}");
    }
    assert!(std::fs::read_to_string(d.join("p.asm")).unwrap().contains("\tfarcall B3RDSK\n"));
    let (code, err) = cuasm(&d, &["p.asm"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read(d.join("p.bin")).unwrap(), vec![0xE7, 0x03, 0x08, 0x40]);
}

#[test]
fn machine_writes_the_plain_bytes() {
    let d = workdir("machine");
    let src = ".cpu sc61860\n.machine pc1403\n.org 0x8030\nlia 1\nGO: rtn\n.entry GO\n.bank ROM, base=0x4000, size=2\n.db 1\n";
    std::fs::write(d.join("count.asm"), src).unwrap();
    let ls = |d: &PathBuf| {
        let mut v: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != "count.asm")
            .collect();
        v.sort();
        for n in &v {
            std::fs::remove_file(d.join(n)).unwrap();
        }
        v
    };
    // `.machine` and `.entry` are metadata: the plain bytes, no tape.
    let (code, err) = cuasm(&d, &["count.asm"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(std::fs::read(d.join("count.bin")).unwrap(), [0x02, 0x01, 0x37]);
    assert_eq!(ls(&d), ["count-ROM.bin", "count.bin"]);
    // `--raw` and `-f bin` are still accepted and change nothing.
    for args in [&["--raw", "count.asm"][..], &["-f", "bin", "count.asm"], &["-fbin", "count.asm"]] {
        assert_eq!(cuasm(&d, args), (0, String::new()), "{args:?}");
        assert_eq!(ls(&d), ["count-ROM.bin", "count.bin"], "{args:?}");
    }
    assert_eq!(cuasm(&d, &["-o", "x.bin", "--debug", "count.asm"]).0, 0);
    let dbg = std::fs::read_to_string(d.join("x.dbg.json")).unwrap();
    assert!(
        dbg.contains("\"file\": \"x.bin\", \"start\": 32816, \"size\": 3, \"md5\": \"") && !dbg.contains("loadable"),
        "{dbg}"
    );
    assert_eq!(ls(&d), ["count-ROM.bin", "x.bin", "x.dbg.json"]);

    // Loadable files are sde's: -f load and --name say so, and nothing is written.
    for args in [
        &["-f", "load", "count.asm"][..],
        &["-f", "bin,load", "count.asm"],
        &["--name", "X", "count.asm"],
        &["--name=X", "count.asm"],
    ] {
        let (code, err) = cuasm(&d, args);
        assert_eq!(code, 2, "{args:?}");
        assert!(err.starts_with("cuasm: error: ") && err.contains("sde adds the header"), "{args:?}: {err}");
        assert!(ls(&d).is_empty(), "{args:?}");
    }
    let (code, err) = cuasm(&d, &["-f", "elf", "count.asm"]);
    assert_eq!(code, 2);
    assert!(err.contains("unknown format `elf`; known: bin"), "{err}");
}

// ---------------------------------------------------------------- cuasm disasm

/// Runs cuasm in `dir`: exit code, stdout, stderr.
fn cuasm_out(dir: &PathBuf, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_cuasm")).args(args).current_dir(dir).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code().unwrap_or(-1), text(&out.stdout), text(&out.stderr))
}

/// Disassembles `image` at `org` under `cpu` with `extra` options, assembles the text and compares the bytes.
fn disasm_round_trip(d: &PathBuf, cpu: &str, org: &str, image: &[u8], extra: &[&str]) -> String {
    std::fs::write(d.join("in.bin"), image).unwrap();
    let mut args = vec!["disasm", "--cpu", cpu, "--org", org, "in.bin", "-o", "out.asm"];
    args.extend_from_slice(extra);
    let (code, err) = cuasm(d, &args);
    assert_eq!(code, 0, "{err}");
    let (code, err) = cuasm(d, &["--raw", "-o", "back.bin", "out.asm"]);
    assert_eq!(code, 0, "{err}");
    assert!(std::fs::read(d.join("back.bin")).unwrap() == image, "{cpu}: the reassembled bytes differ");
    std::fs::read_to_string(d.join("out.asm")).unwrap()
}

/// The golden cases `crates/cuasm/tests/golden/disasm-*.asm`: assembled, then disassembled with the command on
/// their first line, they come back unchanged (the library's golden test holds their bytes, `.hex`).
/// `CUASM_BLESS=1` rewrites them.
#[test]
fn disasm_golden() {
    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../cuasm/tests/golden");
    let bless = std::env::var_os("CUASM_BLESS").is_some();
    let d = workdir("disasm-golden");
    let mut n = 0;
    for e in std::fs::read_dir(&golden).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("disasm-") {
            std::fs::copy(&p, d.join(&name)).unwrap();
        }
    }
    for e in std::fs::read_dir(&golden).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if !(name.starts_with("disasm-") && name.ends_with(".asm")) {
            continue;
        }
        n += 1;
        let want = std::fs::read_to_string(&p).unwrap();
        let args: Vec<&str> = want.lines().next().unwrap().strip_prefix("; cuasm ").unwrap().split(' ').collect();
        let bin = args.last().unwrap();
        let (code, err) = cuasm(&d, &["--raw", "-o", bin, &name]);
        assert_eq!(code, 0, "{name}: {err}");
        let (code, got, err) = cuasm_out(&d, &args);
        assert_eq!(code, 0, "{name}: {err}");
        if bless {
            std::fs::write(&p, &got).unwrap();
        } else {
            assert_eq!(got, want, "{name} differs (CUASM_BLESS=1 to rewrite)");
        }
    }
    assert_eq!(n, 3);
}

#[test]
fn disasm_names_from_sym_dbg_json_and_inc() {
    let d = workdir("disasm-names");
    std::fs::write(
        d.join("p.asm"),
        ".cpu z80\nOUTSIDE = 0x7000\n.org 0x8000\nSTART:  ld hl, OUTSIDE\nLOOP:   djnz LOOP\n        jp START\n",
    )
    .unwrap();
    assert_eq!(cuasm(&d, &["--sym", "--debug", "p.asm"]).0, 0);
    let image = std::fs::read(d.join("p.bin")).unwrap();
    // A cuasm source as names: assembled (an .inc here, which also names the instruction's second byte).
    std::fs::write(d.join("n.inc"), "START = 0x8000\nLOOP = 0x8003\nOUTSIDE = 0x7000\nHALF = 0x8001\n").unwrap();
    let want = "\t.cpu z80
OUTSIDE          = 0x7000
HALF             = 0x8001   ; inside the instruction at 8000
\t.org 0x8000
START:
\tld hl, OUTSIDE                  ; 8000  210070
LOOP:
\tdjnz LOOP                       ; 8003  10fe
\tjp START                        ; 8005  c30080
";
    let half = "HALF             = 0x8001   ; inside the instruction at 8000\n";
    for (file, want) in
        [("p.sym", want.replace(half, "")), ("p.dbg.json", want.replace(half, "")), ("n.inc", want.into())]
    {
        let text = disasm_round_trip(&d, "z80", "0x8000", &image, &["--names", file]);
        let body: String = text.lines().skip(2).map(|l| format!("{l}\n")).collect();
        assert_eq!(body, want, "--names {file}");
    }
    // A --data range; a name inside it starts a new .db line. Names from two files, the first one wins; `b`, a register, is left out.
    std::fs::write(d.join("m.sym"), ".SYMBOLS:\n8000 FIRST\n8005 MIDDLE\n8006 b\n").unwrap();
    let text = disasm_round_trip(
        &d,
        "z80",
        "0x8000",
        &image,
        &["--data", "0x8003-0x8007", "--names", "m.sym", "--names", "n.inc"],
    );
    assert!(
        text.ends_with(
            "FIRST:\nSTART:\n\tld hl, OUTSIDE                  ; 8000  210070\nLOOP:\n\t.db 0x10, 0xFE                  ; 8003  10fe\nMIDDLE:\n\t.db 0xC3, 0x00, 0x80            ; 8005  c30080\n"
        ),
        "{text}"
    );
}

/// A label beats a constant of the same address where the names file tells them apart (a source, a `.dbg.json`);
/// a `.sym` does not, so its first name wins (it lists an address's names by name).
#[test]
fn disasm_names_label_beats_constant() {
    let d = workdir("disasm-kinds");
    std::fs::write(d.join("p.asm"), ".cpu z80\nA_PORT = 0x8000\n.org 0x8000\nSTART:  jp START\n").unwrap();
    assert_eq!(cuasm(&d, &["--sym", "--debug", "p.asm"]).0, 0);
    let image = std::fs::read(d.join("p.bin")).unwrap();
    for (file, want) in [
        ("p.asm", "START:\nA_PORT:\n\tjp START "),
        ("p.dbg.json", "START:\nA_PORT:\n\tjp START "),
        ("p.sym", "A_PORT:\nSTART:\n\tjp A_PORT "),
    ] {
        let text = disasm_round_trip(&d, "z80", "0x8000", &image, &["--names", file]);
        assert!(text.contains(want), "--names {file}: {text}");
    }
}

/// Two constants of one value: the width the source writes it with chooses, `0x0015` for a word (a call target,
/// a 16-bit immediate), `0x15` for a Z80 port; a byte immediate stays a number. A `.dbg.json` does not say how a
/// value is written: the first constant names the word, and no port is named.
#[test]
fn disasm_names_width_chooses_between_constants() {
    let d = workdir("disasm-width");
    let src = ".cpu z80\nP_SERU = 0x15\nEXROMCAL = 0x0015\nP_ODD = 0x7F\n.org 0x8000\n\
               call EXROMCAL\nout (P_SERU), a\nin a, (P_SERU)\nld hl, EXROMCAL\nld a, 0x15\nout (P_ODD), a\n";
    std::fs::write(d.join("p.asm"), src).unwrap();
    assert_eq!(cuasm(&d, &["--debug", "p.asm"]).0, 0);
    let image = std::fs::read(d.join("p.bin")).unwrap();
    let text = disasm_round_trip(&d, "z80", "0x8000", &image, &["--names", "p.asm"]);
    let body: String = text.lines().skip(2).map(|l| format!("{l}\n")).collect();
    assert_eq!(
        body,
        "\t.cpu z80
EXROMCAL         = 0x0015
P_SERU           = 0x15
P_ODD            = 0x7F
\t.org 0x8000
\tcall EXROMCAL                   ; 8000  cd1500
\tout (P_SERU), a                 ; 8003  d315
\tin a, (P_SERU)                  ; 8005  db15
\tld hl, EXROMCAL                 ; 8007  211500
\tld a, 0x15                      ; 800A  3e15
\tout (P_ODD), a                  ; 800C  d37f
"
    );
    // The output keeps the widths, so as `--names` it names the same way.
    std::fs::write(d.join("out.asm"), &text).unwrap();
    let again = disasm_round_trip(&d, "z80", "0x8000", &image, &["--names", "out.asm"]);
    assert_eq!(again.lines().skip(2).map(|l| format!("{l}\n")).collect::<String>(), body);
    let text = disasm_round_trip(&d, "z80", "0x8000", &image, &["--names", "p.dbg.json"]);
    assert!(
        text.contains("\tcall P_SERU ") && text.contains("\tout (0x15), a ") && !text.contains("EXROMCAL"),
        "{text}"
    );
}

#[test]
fn disasm_json() {
    let d = workdir("disasm-json");
    // jp 0x8005 / ED 4C (a duplicate of neg) / ld a, ixh (undocumented) / call (cut at the end)
    std::fs::write(d.join("z.bin"), [0xC3, 0x05, 0x80, 0xED, 0x4C, 0xDD, 0x7C, 0xCD, 0x00]).unwrap();
    let (code, out, err) = cuasm_out(&d, &["disasm", "--cpu", "z80u", "--org", "0x8000", "--json", "z.bin"]);
    assert_eq!(code, 0, "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "[",
            r#"{"addr": 32768, "len": 3, "bytes": [195, 5, 128], "text": "jp 0x8005", "mnem": "jp", "ops": ["0x8005"], "flow": "jump", "target": 32773, "undoc": false, "data": false},"#,
            r#"{"addr": 32771, "len": 2, "bytes": [237, 76], "text": ".db 0xED, 0x4C ; neg", "mnem": "neg", "ops": [], "flow": "none", "target": null, "undoc": true, "data": true},"#,
            r#"{"addr": 32773, "len": 2, "bytes": [221, 124], "text": "ld a, ixh", "mnem": "ld", "ops": ["a", "ixh"], "flow": "none", "target": null, "undoc": true, "data": false},"#,
            r#"{"addr": 32775, "len": 2, "bytes": [205, 0], "text": ".db 0xCD, 0x00", "mnem": "", "ops": [], "flow": "none", "target": null, "undoc": false, "data": true}"#,
            "]",
        ]
    );
    // --at: only there, by name when a name is given; past the end as the bytes left.
    std::fs::write(d.join("n.sym"), ".SYMBOLS:\n8005 THERE\n").unwrap();
    let (code, out, err) = cuasm_out(
        &d,
        &["disasm", "--cpu", "z80", "--org", "0x8000", "--json", "--names", "n.sym", "--at", "0x8000,32775", "z.bin"],
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("[\n{\"addr\": 32768, \"len\": 3, \"bytes\": [195, 5, 128], \"text\": \"jp THERE\", \"mnem\": \"jp\", \"ops\": [\"THERE\"]"), "{out}");
    assert!(out.contains("{\"addr\": 32775, \"len\": 2, \"bytes\": [205, 0], \"text\": \".db 0xCD, 0x00\""), "{out}");
    assert_eq!(out.lines().count(), 4);
}

#[test]
fn disasm_usage_errors() {
    let d = workdir("disasm-usage");
    std::fs::write(d.join("x.bin"), [0u8; 4]).unwrap();
    for (args, msg) in [
        (&["disasm", "x.bin"][..], "--cpu NAME is needed"),
        (&["disasm", "--cpu", "z99", "x.bin"], "unknown cpu `z99`"),
        (&["disasm", "--cpu", "z80", "--at", "0", "x.bin"], "--at needs --json"),
        (&["disasm", "--cpu", "z80", "--org", "0xFFFE", "x.bin"], "run past 0xFFFF"),
        (&["disasm", "--cpu", "z80", "--from", "4", "x.bin"], "--from 0x0004 is outside the image"),
        (&["disasm", "--cpu", "z80", "--from", "3", "--to", "2", "x.bin"], "--to is before --from"),
        (&["disasm", "--cpu", "z80", "--data", "3", "x.bin"], "write a range as A-B"),
        (&["disasm", "--cpu", "z80", "--org", "0x10000", "x.bin"], "not an address"),
        (&["disasm", "--cpu", "z80"], "no image given"),
    ] {
        let (code, err) = cuasm(&d, args);
        assert_eq!(code, 2, "{args:?}");
        assert!(err.contains(msg), "{args:?}: {err}");
    }
    // --from/--to are inclusive; an instruction cut by --to is .db.
    std::fs::write(d.join("y.bin"), [0x00, 0x3E, 0x12, 0xC9]).unwrap();
    let (code, out, _) = cuasm_out(&d, &["disasm", "--cpu", "z80", "--from", "1", "--to", "2", "y.bin"]);
    assert_eq!(code, 0);
    assert!(out.ends_with("\t.org 0x0001\n\tld a, 0x12                      ; 0001  3e12\n"), "{out}");
    let (_, out, _) = cuasm_out(&d, &["disasm", "--cpu", "z80", "--from", "1", "--to", "1", "y.bin"]);
    assert!(out.ends_with("\t.db 0x3E                        ; 0001  3e\n"), "{out}");
}

/// One real ROM image per CPU (the corpus of `oracle/dumps.py`), disassembled and reassembled byte-identically.
/// Skipped when the dumps are not there (CUASM_SHARP, default ~/Development/sharp).
#[test]
fn disasm_round_trips_real_images() {
    let sharp = std::env::var_os("CUASM_SHARP")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Development/sharp"));
    let images = [
        ("sc61860", "0x0000", "PC-1403/PC-1403-ROM-Dev/roms/pc1403/introm.bin"),
        ("sc61860", "0x4000", "PC-1403/PC-1403-ROM-Dev/roms/pc1403/extrom08.bin"),
        ("lh5801", "0xC000", "PC-1600/PC-1500-ROM/dumps/a03/PC-1500-A03.BIN"),
        ("lh5803", "0xC000", "PC-1600/PC-1600-ROM/dumps/new/PC1600-LH5803-C000-FFFF.BIN"),
        ("z80", "0x8000", "PC-1600/PC-1600-ROM/dumps/new/PC1600-P2-B6.BIN"),
        ("z80u", "0x8000", "PC-1600/PC-1600-ROM/dumps/new/PC1600-P2-B6.BIN"),
        ("z80u", "0x0000", "PC-1600/PC-1600-ROM/dumps/new/PC1600-P0-B0.BIN"),
    ];
    let d = workdir("disasm-real");
    for (cpu, org, rel) in images {
        let Ok(image) = std::fs::read(sharp.join(rel)) else {
            eprintln!("skipped: {rel} not found");
            continue;
        };
        disasm_round_trip(&d, cpu, org, &image, &[]);
    }
}

#[test]
fn builtin_includes() {
    let d = workdir("builtin");
    // Assembles without the SDK; the debug info names the built-in file as it is.
    std::fs::write(d.join("p.asm"), ".cpu z80\n.machine pc1600\n.include \"PC1600.inc\"\n.org 0xC0C5\ncall CLS\n")
        .unwrap();
    let (code, err) = cuasm(&d, &["--debug", "p.asm"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read(d.join("p.bin")).unwrap(), [0xCD, 0x12, 0x01]);
    let dbg = std::fs::read_to_string(d.join("p.dbg.json")).unwrap();
    assert!(dbg.contains("\"path\": \"<cuasm>/PC1600.inc\""), "{dbg}");
    // `cuasm include` lists them, writes one, exports all in the SDK's layout.
    let (code, list, _) = cuasm_out(&d, &["include"]);
    assert_eq!((code, list.lines().count()), (0, cuasm::builtin_includes().len()), "{list}");
    assert!(list.lines().any(|l| l.starts_with("pc1600   PC1600.inc ")), "{list}");
    let (code, text, _) = cuasm_out(&d, &["include", "PC1403.inc"]);
    assert_eq!(code, 0);
    assert_eq!(text, cuasm::builtin_include("PC1403.inc").unwrap().text);
    let (code, _, err) = cuasm_out(&d, &["include", "--export", "sdk"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        std::fs::read_to_string(d.join("sdk/pc1600/include/PC1600-NEW.inc")).unwrap(),
        cuasm::builtin_include("PC1600-NEW.inc").unwrap().text
    );
    assert_eq!(
        std::fs::read_to_string(d.join("sdk/pc1360/include/PC1360.inc")).unwrap(),
        cuasm::builtin_include("PC1360.inc").unwrap().text
    );
    let (code, _, err) = cuasm_out(&d, &["include", "PC9999.inc"]);
    assert_eq!(code, 2, "{err}");
}
