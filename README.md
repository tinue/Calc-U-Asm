# cuasm

**cuasm** is the assembler for Sharp's pocket computers of the 1980s: one syntax for their three CPUs, from a
source file to the bytes, a listing, symbols and debug info for the [Calc-U](https://calc-u.org) debugger. It also
disassembles machine code back into that syntax and converts sources written for other assemblers.

| CPU (`.cpu`) | Machines (`.machine`) |
|---|---|
| `sc61860` | PC-1401 (`pc1401`), PC-1402 (`pc1402`), PC-1403 (`pc1403`), PC-1403H (`pc1403h`), PC-1421 (`pc1421`) |
| `lh5801` (`lh5803`) | PC-1500 (`pc1500`), PC-1500A (`pc1500a`); the PC-1600's second CPU (`pc1600`) |
| `z80`, `z80u` (with the undocumented instructions) | PC-1600 (`pc1600`) |

cuasm is part of the [Calc-U-SDK](https://github.com/tinue/Calc-U-SDK), which brings it with the machines' include
files, ROM disassemblies and a VS Code debugger. cuasm writes plain binaries; [sde](https://github.com/tinue/Sharp-Data-Exchange)
sends a program to a real machine, as a tape or with the header the machine loads.

## An example

A PC-1600 program, `hello.asm`. The names of the ROM routines come from `PC1600.inc`, built into cuasm:

```asm
; HELLO, WORLD! on the PC-1600's display, until a key is pressed.
        .cpu     z80
        .machine pc1600
        .include "PC1600.inc"   ; the ROM's names: CLS, CRSRSET, PRTASTR, KEYGET, …

        .org     0xC0C5
        .entry   start          ; the run address, for sde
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
cuasm --list hello.asm
```

```mermaid
flowchart LR
    src[hello.asm] --> cuasm
    inc[PC1600.inc] --> cuasm
    cuasm --> bin["hello.bin<br/>the program's bytes"]
    cuasm --> lst["hello.lst<br/>the listing"]
```

`hello.bin` holds the program's 34 bytes and nothing else. To run it on a PC-1600, sde sends the source:

```sh
sde put hello.asm
```

sde assembles it with the cuasm library and sends it as a PC-1600 file, load address C0C5 from `.org`, run address
from `.entry`, so the machine starts it once loaded; then sde shows the `.usage` line, `CALL &C0C5`.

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

`--debug` adds `hello.dbg.json`, with which Calc-U's debugger steps through the source.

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
