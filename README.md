# cuasm

**cuasm** is the assembler for Sharp's pocket computers of the 1980s: one syntax for their three CPUs, from a
source file to the bytes, a listing, symbols, debug info for the [Calc-U](https://calc-u.org) debugger and the file
the real machine loads. It also disassembles machine code back into that syntax and converts sources written for
other assemblers.

| CPU (`.cpu`) | Machines (`.machine`) | Loadable file |
|---|---|---|
| `sc61860` | PC-1403, PC-1403H (`pc1403`) | `X.tap`, a `CSAVE M` tape |
| `lh5801` (`lh5803`) | PC-1500, PC-1500A (`pc1500`); the PC-1600's second CPU (`pc1600`) | `X.ce158.bin`, a CE-158 file |
| `z80`, `z80u` (with the undocumented instructions) | PC-1600 (`pc1600`) | `X.pc1600.bin`, a PC-1600 file |

cuasm is part of the [Calc-U-SDK](https://github.com/tinue/Calc-U-SDK), which brings it with the machines' include
files, ROM disassemblies and a VS Code debugger; [sde](https://github.com/tinue/Sharp-Data-Exchange) sends its
files to a real machine.

## An example

A PC-1600 program, `hello.asm`. The names of the ROM routines come from the SDK's `PC1600.inc`:

```asm
; HELLO, WORLD! on the PC-1600's display, until a key is pressed.
        .cpu     z80
        .machine pc1600
        .include "PC1600.inc"   ; the ROM's names: CLS, CRSRSET, PRTASTR, KEYGET, …

        .org     0xC0C5
        .entry   start          ; the run address in the file's header
        .usage   "CALL &{start}"

start:  call CLS                ; clear the display
        ld   de, 0x0000         ; D = column, E = row: the top left
        call CRSRSET
        ld   de, hello
        xor  a                  ; the text ends at a 0 byte
        call PRTASTR
        call KEYGET             ; wait for a key
        ret

hello:  .db  "HELLO, WORLD!", 0
```

```sh
cuasm --list -I <SDK>/machines/pc1600/include hello.asm
```

```mermaid
flowchart LR
    src[hello.asm] --> cuasm
    inc[PC1600.inc] --> cuasm
    cuasm --> load["hello.pc1600.bin<br/>for the PC-1600"]
    cuasm --> lst["hello.lst<br/>the listing"]
```

`.machine pc1600` makes the output a PC-1600 file, `hello.pc1600.bin`: a 16-byte header, then the program's 34
bytes. `sde put hello.pc1600.bin` sends it; the machine loads it at C0C5 and, because of `.entry`, starts it.

```
FF 10 00 00  10  22 00 00  C5 C0 00  C5 C0 00  00 0F     header: machine code, 34 bytes, load C0C5, run C0C5 (bank 0)
CD 12 01 11 00 00 CD 15 01 11 D9 C0 AF CD EB 00 …       the program
```

The listing `hello.lst` shows each line with its address and bytes:

```
  Line  Addr  Bytes        Source
     6  C0C5                       .org     0xC0C5
    10  C0C5  CD 12 01     start:  call CLS                ; clear the display
    11  C0C8  11 00 00             ld   de, 0x0000         ; D = column, E = row: the top left
    12  C0CB  CD 15 01             call CRSRSET
    13  C0CE  11 D9 C0             ld   de, hello
    14  C0D1  AF                   xor  a                  ; the text ends at a 0 byte
    15  C0D2  CD EB 00             call PRTASTR
    16  C0D5  CD 66 01             call KEYGET             ; wait for a key
    17  C0D8  C9                   ret
    19  C0D9  48 45 4C 4C  hello:  .db  "HELLO, WORLD!", 0
        C0DD  4F 2C 20 57
        C0E1  4F 52 4C 44
        C0E5  21 00
```

`--debug` adds `hello.bin` (the bare bytes) and `hello.dbg.json`, with which Calc-U's debugger steps through the
source.

## Install

The SDK's `install.sh` puts a released `cuasm` into its `toolchain/bin`. The binaries of each release (macOS,
Linux, Windows) are on the [releases page](https://github.com/tinue/Calc-U-Asm/releases). From source:

```sh
cargo build --release           # target/release/cuasm
```

## Documentation

- [The manual](docs/manual.md): getting started, the command line, the language, the CPUs.
- [The syntax](docs/syntax.md): the normative rules.
- [CHANGELOG.md](CHANGELOG.md).
- [Developing cuasm](docs/development.md): layout, tests, releases.

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE).
