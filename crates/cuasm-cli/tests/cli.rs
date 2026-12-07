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
fn usage_errors_exit_2() {
    let d = workdir("usage");
    assert_eq!(cuasm(&d, &["--bogus"]).0, 2);
    assert_eq!(cuasm(&d, &[]).0, 2);
    assert_eq!(cuasm(&d, &["-D", "X=)", "a.asm"]).0, 2);
    assert_eq!(cuasm(&d, &["--version"]).0, 0);
    let (code, err) = cuasm(&d, &["missing.asm"]);
    assert_eq!(code, 1);
    assert!(err.contains("cannot read missing.asm"), "{err}");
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
    assert_eq!((code, err.trim()), (1, "cuasm: error: unknown dialect `masm`; known: sc61, sdas, tasm, zasm"));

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
fn machine_pc1403_writes_a_tape() {
    let d = workdir("tape");
    let src = ".cpu sc61860\n.machine pc1403\n.org 0x8030\nlia 1\nrtn\n.bank ROM, base=0x4000, size=2\n.db 1\n";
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
    // Default: the tape; the ROM image (size=) stays plain.
    let (code, err) = cuasm(&d, &["count.asm"]);
    assert_eq!((code, err.as_str()), (0, ""));
    let tap = std::fs::read(d.join("count.tap")).unwrap();
    assert_eq!(ls(&d), ["count-ROM.bin", "count.tap"]);
    assert_eq!(tap[0], 0x76, "a CSAVE M image starts with its type");
    assert_eq!(cuasm(&d, &["--raw", "count.asm"]).0, 0);
    assert_eq!(ls(&d), ["count-ROM.bin", "count.bin"]);
    assert_eq!(cuasm(&d, &["-f", "bin,load", "count.asm"]).0, 0);
    assert_eq!(ls(&d), ["count-ROM.bin", "count-ROM.tap", "count.bin", "count.tap"]);
    // --debug also writes the plain file, which the debug info names beside the tape.
    assert_eq!(cuasm(&d, &["-o", "x.tap", "--debug", "count.asm"]).0, 0);
    let dbg = std::fs::read_to_string(d.join("x.dbg.json")).unwrap();
    assert!(
        dbg.contains("\"file\": \"x.bin\", \"start\": 32816, \"size\": 3, \"md5\": \"")
            && dbg.contains("\"loadable\": {\"file\": \"x.tap\", \"format\": \"pc1403-tap\", \"header_len\": null}"),
        "{dbg}"
    );
    assert_eq!(ls(&d), ["count-ROM.bin", "x.bin", "x.dbg.json", "x.tap"]);
    // -o chooses the name; the tape keeps its extension.
    assert_eq!(cuasm(&d, &["-o", "w.bin", "count.asm"]).0, 0);
    assert_eq!(ls(&d), ["count-ROM.bin", "w.tap"]);
    let (code, err) = cuasm(&d, &["--name", "toolongname", "count.asm"]);
    assert_eq!(code, 0);
    // The warning points at the output's `.org`.
    assert_eq!(
        err,
        "count.asm:3:1: warning: the tape name is `TOOLONG`: a PC-1403 tape name has at most 7 characters\n    3 | .org 0x8030\n      | ^~~~\n"
    );
    ls(&d);

    std::fs::write(d.join("plain.asm"), ".cpu sc61860\n.org 0\nrtn\n").unwrap();
    let (code, err) = cuasm(&d, &["-f", "load", "plain.asm"]);
    assert_eq!(code, 2);
    assert!(err.starts_with("cuasm: error: -f load: the source has no `.machine`"), "{err}");
}
