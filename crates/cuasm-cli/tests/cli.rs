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
    assert_eq!(cuasm(&d, &["-D", "X", "a.asm"]).0, 2);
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

    std::fs::write(d.join("bad.asm"), "        ORG $8000\n        IF X\n").unwrap();
    let (code, err) = cuasm(&d, &["convert", "--from", "sc61", "bad.asm", "-o", "bad2.asm"]);
    assert_eq!(code, 1);
    assert!(err.starts_with("bad.asm:2:9: error: sc61 `IF` is not converted"), "{err}");
    assert!(!d.join("bad2.asm").exists());
    let (code, err) = cuasm(&d, &["convert", "--from", "zasm", "old.asm"]);
    assert_eq!((code, err.trim()), (1, "cuasm: error: converting from zasm arrives with milestone M3"));
}
