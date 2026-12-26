# Calc-U-Asm Manual

<!-- version -->

Calc-U-Asm is an assembler, a disassembler and a source converter for the Sharp pocket computers. You write one
syntax for their three CPUs, and Calc-U-Asm turns it into the bytes of the program, a listing, a symbol file and
debug info:

- SC61860, in the PC-1360, PC-1401, PC-1402, PC-1403, PC-1403H and PC-1421.
- LH5801 and LH5803, in the PC-1500 and PC-1500A, and as the second CPU of the PC-1600.
- Z80, in the PC-1600.

The command is `cuasm`. The language has a terse, normative description in the
[Calc-U-Asm Syntax Reference](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md). This manual covers
the same rules with examples, and links to the syntax reference where it leaves out a detail.

Calc-U-Asm writes plain bytes. The tools around it have their own manuals:

- [Calc-U-SDK](https://github.com/tinue/Calc-U-SDK) has the include files of the machines, the ROM sources, and the
  Calc-U Debugger, a VS Code extension that runs your program in an emulator.
- [Sharp-Data-Exchange](https://github.com/tinue/Sharp-Data-Exchange/blob/main/docs/manual.md) (`sde`) sends a
  program to a real machine or to an emulator, in the form that the machine loads.
- [Calc-U-1600](https://calc-u.org) is the emulator.

## Contents

- Part I: Getting started.
  [1 Install](#1-install) ·
  [2 Quick start](#2-quick-start) ·
  [3 Tutorial: count down on the PC-1403](#3-tutorial-count-down-on-the-pc-1403)
- Part II: How-to guides.
  [4 See what Calc-U-Asm assembled](#4-see-what-calc-u-asm-assembled) ·
  [5 Call ROM routines by name](#5-call-rom-routines-by-name) ·
  [6 Build variants of one source](#6-build-variants-of-one-source) ·
  [7 Assemble one source for several machines](#7-assemble-one-source-for-several-machines) ·
  [8 Put the program on the machine](#8-put-the-program-on-the-machine) ·
  [9 Debug the program in VS Code](#9-debug-the-program-in-vs-code) ·
  [10 Make a ROM image of a fixed size](#10-make-a-rom-image-of-a-fixed-size) ·
  [11 Run code in RAM that is stored in ROM](#11-run-code-in-ram-that-is-stored-in-rom) ·
  [12 Call a routine in another ROM bank of the PC-1600](#12-call-a-routine-in-another-rom-bank-of-the-pc-1600) ·
  [13 Disassemble a binary](#13-disassemble-a-binary) ·
  [14 Convert a source from another assembler](#14-convert-a-source-from-another-assembler) ·
  [15 Find the cause of an error](#15-find-the-cause-of-an-error)
- Part III: Reference.
  [16 The command line](#16-the-command-line) ·
  [17 Assembler options](#17-assembler-options) ·
  [18 Output files](#18-output-files) ·
  [19 `cuasm disasm`](#19-cuasm-disasm) ·
  [20 `cuasm convert`](#20-cuasm-convert) ·
  [21 `cuasm include`](#21-cuasm-include) ·
  [22 Source lines](#22-source-lines) ·
  [23 Symbols](#23-symbols) ·
  [24 Literals and expressions](#24-literals-and-expressions) ·
  [25 Directives](#25-directives) ·
  [26 Outputs, banks, and phases](#26-outputs-banks-and-phases) ·
  [27 Bank numbers of symbols](#27-bank-numbers-of-symbols) ·
  [28 Conditional assembly](#28-conditional-assembly) ·
  [29 Macros](#29-macros) ·
  [30 Diagnostics](#30-diagnostics) ·
  [31 Limits](#31-limits) ·
  [32 SC61860](#32-sc61860) ·
  [33 LH5801 and LH5803](#33-lh5801-and-lh5803) ·
  [34 Z80](#34-z80)
- Part IV: Explanation.
  [35 Why Calc-U-Asm assembles in three stages](#35-why-calc-u-asm-assembles-in-three-stages) ·
  [36 Why Calc-U-Asm writes no loadable files](#36-why-calc-u-asm-writes-no-loadable-files) ·
  [37 Why Calc-U-Asm never cuts a value](#37-why-calc-u-asm-never-cuts-a-value) ·
  [38 Why the disassembler writes some instructions as data](#38-why-the-disassembler-writes-some-instructions-as-data)
- Appendices.
  [A Troubleshooting](#a-troubleshooting) ·
  [B Coming from another assembler](#b-coming-from-another-assembler) ·
  [C Words used in this manual](#c-words-used-in-this-manual)

---

## Part I: Getting started

### 1 Install

Install Calc-U-Asm in one of these ways:

- **With Calc-U-SDK.** The `install.sh` of the SDK puts `cuasm` into the `toolchain/bin` folder of the SDK, next to
  the include files of each machine. It builds `cuasm` from source when Rust is installed, and downloads a release
  otherwise. The
  [Calc-U Debugger Manual](https://github.com/tinue/Calc-U-SDK/blob/main/docs/debugger/manual.md#1-install) has
  the steps.
- **From a release.** Each [release](https://github.com/tinue/Calc-U-Asm/releases) has `cuasm` for macOS 15.8 or
  later on Apple silicon, as a signed `.pkg` and as a tarball, and for Linux and Windows, each for x86-64 and for
  ARM. The `.pkg` installs `cuasm` into `/usr/local/bin` for all users, or into `~/.local/bin` for you
  alone. From a tarball or a zip file, put `cuasm` into a folder on your `PATH`.
- **From source.** Install [Rust](https://rustup.rs). In a clone of the
  [repository](https://github.com/tinue/Calc-U-Asm), run `cargo build --release`. The program is
  `target/release/cuasm`.

Check the installation:

```sh
cuasm --version
```

```text
cuasm 1.0.0
```

`cuasm --help` lists every option.

### 2 Quick start

This program shows HELLO, WORLD! on the display of a PC-1600 until you press a key.

1. **Save the source.** Save this as `hello.asm`:

   ```asm
   ; HELLO, WORLD! on the PC-1600's display, until a key is pressed.
           .cpu     z80
           .machine pc1600
           .include "PC1600.inc"   ; the ROM's names: CLS, PRTASTR, …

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

2. **Assemble it.** Run:

   ```sh
   cuasm --list hello.asm
   ```

   `cuasm` prints nothing. Beside the source, you find `hello.bin` with the 34 bytes of the program, and the
   listing `hello.lst`.

3. **Look at the result.** Search `hello.lst` for `start:`. These lines show the address and the bytes of each
   source line:

   ```text
       10  C0C5  CD 12 01     start:  call CLS                ; clear the display
       11  C0C8  11 00 00             ld   de, 0x0000         ; D = column, E = row: the top left
       12  C0CB  CD 15 01             call CRSRSET
       13  C0CE  11 D9 C0             ld   de, hello
   ```

To run the program on a PC-1600 or in Calc-U-1600, see
[Put the program on the machine](#8-put-the-program-on-the-machine). To learn the language step by step, go on with
the [tutorial](#3-tutorial-count-down-on-the-pc-1403).

### 3 Tutorial: count down on the PC-1403

In this tutorial, you write a PC-1403 program that counts down from 10. You assemble it, read its listing, change a
value from the command line, and make Calc-U-Asm report an error. You need `cuasm` on your `PATH`
([Install](#1-install)).

```mermaid
flowchart LR
    src[count.asm] --> cuasm
    cuasm --> bin["count.bin<br/>the program's bytes"]
    cuasm --> lst["count.lst<br/>the listing (--list)"]
```

#### Step 1: write the source

Save this source as `count.asm`:

```asm
        .cpu     sc61860        ; the CPU, which chooses the mnemonics
        .machine pc1403         ; the machine, for sde
        .org     0x8030         ; the address of the program
COUNT   ?= 10                   ; a constant that -D COUNT=… replaces
START:  lia     COUNT           ; A = COUNT
.loop:  deca                    ; A = A - 1
        jrnz    .loop           ; until A is 0
        rtn
```

#### Step 2: assemble the source

Run `cuasm` with `--list`:

```sh
cuasm --list count.asm
```

`cuasm` prints nothing, because the source has no errors. Beside the source you now find `count.bin` and
`count.lst`. `count.bin` holds the 6 bytes of the program and nothing else: no header and no tape format.

#### Step 3: read the listing

Open `count.lst`:

```text
cuasm 1.0.0   count.asm   cpu sc61860

  Line  Addr  Bytes        Source
     1                             .cpu     sc61860        ; the CPU, which chooses the mnemonics
     2                             .machine pc1403         ; the machine, for sde
     3  8030                       .org     0x8030         ; the address of the program
     4        =000A        COUNT   ?= 10                   ; a constant that -D COUNT=… replaces
     5  8030  02 0A        START:  lia     COUNT           ; A = COUNT
     6  8032  43           .loop:  deca                    ; A = A - 1
     7  8033  29 02                jrnz    .loop           ; until A is 0
     8  8035  37                   rtn

Symbols by name
  COUNT       000A  const  count.asm:4
  START       8030  label  count.asm:5
  START.loop  8032  local  count.asm:6

Symbols by value
  COUNT       000A  const  count.asm:4
  START       8030  label  count.asm:5
  START.loop  8032  local  count.asm:6
```

Line 4 shows `=000A`, the value of the constant `COUNT`. Line 5 shows the address `8030` and the bytes `02 0A`: the
opcode of `lia` and the value 10. The local label `.loop` belongs to `START`, so the symbols list it as
`START.loop`.

#### Step 4: change the count from the command line

`COUNT` is defined with `?=`, so `-D` can replace its value. Assemble the program with a count of 200:

```sh
cuasm -D COUNT=200 --list count.asm
```

Line 5 of `count.lst` now holds the new value, 0xC8:

```text
     4        =00C8        COUNT   ?= 10                   ; a constant that -D COUNT=… replaces
     5  8030  02 C8        START:  lia     COUNT           ; A = COUNT
```

#### Step 5: make a mistake on purpose

In line 7, change `.loop` to `.lop`, and assemble again:

```sh
cuasm --list count.asm
```

You see this error:

```text
count.asm:7:17: error: undefined symbol `START.lop`
    7 |         jrnz    .lop            ; until A is 0
      |                 ^~~~
cuasm: 1 error; nothing written
```

The message names the file, the line 7 and the column 17, and the carets mark the name. `.lop` is a local label, so
Calc-U-Asm looks for `START.lop`, which doesn't exist. Because of the error, `cuasm` writes no file and exits with
code 1. The `count.bin` of step 4 stays as it was.

Change `.lop` back to `.loop`.

#### Next steps

- To run the program on a PC-1403, see [Put the program on the machine](#8-put-the-program-on-the-machine). The
  PC-1403 loads it with `CLOAD M`, and `CALL &8030` runs it.
- To step through the source in an emulator, see [Debug the program in VS Code](#9-debug-the-program-in-vs-code).
- To use the names of the ROM routines, see [Call ROM routines by name](#5-call-rom-routines-by-name).

---

## Part II: How-to guides

### 4 See what Calc-U-Asm assembled

Add `--list` for the listing `X.lst`, and `--sym` for the symbol file `X.sym`:

```sh
cuasm --list --sym count.asm
```

`count.sym` holds each symbol with its value, in the format that the Calc-U emulators read:

```text
.SYMBOLS:
000A COUNT
8030 START
8032 START.loop
```

The listing shows each source line with its address and its bytes ([The listing](#182-the-listing-xlst)). Add
`--debug` for the debug info `X.dbg.json`, which the Calc-U Debugger reads ([The debug info](#184-the-debug-info-xdbgjson)).

### 5 Call ROM routines by name

Calc-U-Asm has an include file for each machine built in. The file names the ROM routines, the system RAM and the
I/O of the machine. Include the file for your machine. `cuasm` finds it without `-I`:

```asm
        .cpu     z80
        .include "PC1600.inc"           ; or PC1403.inc, PC1500.inc, ...
        .org     0xC0C5
        call     CLS                    ; a ROM routine, by name
        ret
```

- On the PC-1403 and PC-1403H, include `PC1403.inc`; on the PC-1401 and PC-1402 `PC1401.inc`; on the PC-1421
  `PC1421.inc`; on the PC-1360 `PC1360.inc` (for both of its ROM versions); on the PC-1460 `PC1460.inc`; on the
  PC-1260, PC-1261 and PC-1262 `PC1261.inc`. Each with `.cpu sc61860`.
- On the PC-1350, the file depends on the ROM version. Type `PEEK &FFF0`: for 3, include `PC1350.inc`; for 206,
  include `PC1350-V0.inc`. Both need `.cpu sc61860`.
- For a program that runs on any of these SC61860 machines, include `SC61860.inc` below `.machine`. It includes the file
  of the machine that `.machine` names. It also defines `PROG_START`, the start of the program area for that machine and
  for the RAM card in `.mem1`, and the macros `clear_screen`, `show_text`, and `wait_key`:

```asm
        .cpu     sc61860
        .machine pc1403h                ; to change the machine, change this line only
        .include "SC61860.inc"
        .org     PROG_START
        .entry   START
START:  clear_screen
        show_text TEXT, TEXTEND-TEXT
        wait_key
        rtn
TEXT:   .db      "HELLO"
TEXTEND:
```

  The addresses are those of one machine. With several names in `.machine`, choose one with `--machine`. The header of
  the file (`cuasm include SC61860.inc`) describes each name.
- On the PC-1500 and PC-1500A, include `PC1500.inc`, with `.cpu lh5801`. `CE150.inc` and `CE158.inc` add the
  names of those interfaces.
- On the PC-1600, include `PC1600.inc` for the Z80, or `PC1600-LH5803.inc` for the LH5803.

To list the built-in include files, run `cuasm include`. To read one, or to change it, write a copy into the folder
of your source:

```sh
cuasm include PC1600.inc > PC1600.inc
```

A copy beside your source takes precedence over the built-in file ([`.include`](#258-include-and-incbin)). The
commented ROM sources in the SDK, in `machines/<machine>/disasm/`, say what each routine expects and returns.

### 6 Build variants of one source

1. Define the value with `?=` in the source:

   ```asm
           .cpu    sc61860
   BAUD    ?= 1200                 ; cuasm -D BAUD=2400 …
           .org    0x8030
           .dw     BAUD
   ```

2. Assemble each variant with `-D`:

   ```sh
   cuasm prog.asm                          # BAUD = 1200
   cuasm -D BAUD=2400 -o prog-2400.bin prog.asm
   ```

`-D` also reaches `.if` and `.ifdef`, without a `?=` line ([Conditional assembly](#28-conditional-assembly)). To
choose the code by machine, see [Assemble one source for several machines](#7-assemble-one-source-for-several-machines).

### 7 Assemble one source for several machines

1. Name every machine and module that the program supports, with `.machine` and `.mem`.
2. Choose the address or the code with `machine()` and `mem()`:

   ```asm
           .cpu     lh5801
           .machine pc1500             ; or pc1500a
           .mem     ce161              ; leave this line out without a module
           .if      machine(pc1500a)
           .org     0x7C01
           .elif    mem(ce161)
           .org     0x00C5
           .else
           .org     0x40C5
           .endif
   START:  rtn
   ```

3. Assemble it for the setting that the source names, or replace the setting for one build:

   ```sh
   cuasm prog.asm                          # START = 0x00C5: a PC-1500 with a CE-161
   cuasm --machine pc1500a prog.asm        # START = 0x7C01
   cuasm --mem none prog.asm               # START = 0x40C5: no module
   ```

`--machine`, `--mem`, `--mem1` and `--mem2` replace the lines of the source ([Assembler options](#17-assembler-options)).
An emulator or a preset uses them to assemble the same file for its own setting.

### 8 Put the program on the machine

Calc-U-Asm writes the bytes of the program. The machine loads a tape, or a file with a header. Sharp-Data-Exchange
(`sde`) makes that form and sends it, from the source or from a `.bin` file:

```mermaid
flowchart TD
    asm[X.asm] -- cuasm --> bin["X.bin<br/>the bytes"]
    asm -- "sde put X.asm" --> load["a tape · a CE-158 file ·<br/>a PC-1600 file"]
    bin -- "sde put --start-address …" --> load
    load --> pc[the pocket computer]
```

**If you have the source:**

1. Make sure that the source has a `.machine` line. Add `.entry` if the program starts after it loads, and `.usage`
   for the line that tells you how to start it.
2. Send it:

   ```sh
   sde put count.asm
   ```

   `sde` assembles the source with the Calc-U-Asm library. The load address comes from `.org`, and the run address
   from `.entry`. After sending, `sde` shows the `.usage` lines.

**If you have only a `.bin` file:** give `sde` the machine with `-d` and the load address with `--start-address`.
For a program that starts after it loads, add `--run-address`:

```sh
sde put -d pc1500 --start-address 40C5 --run-address 40C5 prog.bin
```

To keep the file instead of sending it, use `sde convert`. It writes the file beside the input:

```sh
sde convert count.asm                                   # writes count.ce140f.bin
sde convert -d pc1600 --start-address C0C5 hello.bin    # writes hello.pc1600.bin
```

What `sde` makes depends on the `.machine` of the source:

| `.machine` | `sde` makes | The machine loads it |
|---|---|---|
| `pc1360` … `pc1421` | `sde put`: a `CSAVE M` tape, played through the audio output | with `CLOAD M` |
| | `sde convert`: a CE-140F disk file, `X.ce140f.bin`, with the run address of `.entry`; for `pc1401`, `pc1402` and `pc1421` a tape image, `X.tap`, or with `-f binary` the disk file | the disk file: PC-1360 and PC-1403 with `LOAD M`, and Calc-U-1600 for every machine |
| `pc1260`, `pc1261`, `pc1262`, `pc1460`; `pc1350` (from sde 1.4.0 on) | the same tape; `sde convert`: a tape image, for `pc1460` a CE-140F disk file | with `CLOAD M`, the PC-1460's disk file with `LOAD M` |
| `pc1500`, `pc1500a` | a CE-158 file, `X.ce158.bin` | through the CE-158 |
| `pc1600`, `.cpu lh5801` or `lh5803` | a CE-158 file | on the PC-1500 side of the PC-1600 |
| `pc1600`, `.cpu z80` | a PC-1600 file, `X.pc1600.bin` | over the serial port |

To start the program, type its address after `CALL`: `CALL &8030` on the PC-1403, `CALL &40C5` on the PC-1500,
`CALL &C0C5` on the PC-1600 (see [CALL on the PC-1403](https://github.com/tinue/Sharp-BASIC-Ref/blob/main/PC-1403-BASIC-Reference.md#call),
[on the PC-1500](https://github.com/tinue/Sharp-BASIC-Ref/blob/main/PC-1500-BASIC-Reference.md#call) and
[on the PC-1600](https://github.com/tinue/Sharp-BASIC-Ref/blob/main/PC-1600-BASIC-Reference.md#call)). On the
PC-1600, a program for the LH5803 starts with
[XCALL](https://github.com/tinue/Sharp-BASIC-Ref/blob/main/PC-1600-BASIC-Reference.md#xcall--lh-5803).

A PC-1600 address holds its bank number in the top byte: `--start-address 1C000` is bank 1, address C000. A source
gets the bank from the `number=` of its `.bank` ([Outputs, banks, and phases](#26-outputs-banks-and-phases)). The
[Sharp-Data-Exchange manual](https://github.com/tinue/Sharp-Data-Exchange/blob/main/docs/manual.md#214-assembly-sources)
describes the ports, the emulators and the other options.

### 9 Debug the program in VS Code

The Calc-U Debugger, a VS Code extension of Calc-U-SDK, runs the program in Calc-U-1600 and steps through its
source. It assembles the source itself. The
[Calc-U Debugger Manual](https://github.com/tinue/Calc-U-SDK/blob/main/docs/debugger/manual.md#2-quick-start) has
the setup.

1. If the program starts after it loads, put its address in `.entry`. The debugger starts it there.
2. If the program needs more than a jump to start, such as a value in a variable, leave `.entry` out. Add `.usage`
   for the line that says how to start it, and `.breakpoint` where the debugger stops:

   ```asm
           .cpu     lh5801
           .machine pc1500
           .org     0x40C5
           .usage   "X=[number of passes]: CALL &{START},X"
           .breakpoint START
   START:  rtn
   ```

   The debugger loads the program, shows the `.usage` line, and stops at `START` once you start the program.
3. To use the debug info with another tool, assemble with `--debug`. `cuasm` writes `X.dbg.json` beside the
   `.bin` file ([The debug info](#184-the-debug-info-xdbgjson)).

### 10 Make a ROM image of a fixed size

1. Put the code into a `.bank` with `base=` and `size=`:

   ```asm
           .cpu    z80
           .bank   ROM, base=0x8000, size=0x2000   ; an 8 KB image: rom-ROM.bin
           .org    0x8000
           .db     0x55, 0xAA                      ; a module header
   ```

2. Assemble it:

   ```sh
   cuasm rom.asm                   # writes rom-ROM.bin, 8192 bytes
   cuasm -o ROM=module.rom rom.asm # the same image as module.rom
   ```

The image has exactly `size=` bytes. The fill byte, 0xFF unless `fill=` sets another, fills the gaps. A byte beyond
the end is an error, so the image never grows past the ROM ([`.bank`](#262-bank-adds-outputs)).

### 11 Run code in RAM that is stored in ROM

Wrap the code that runs in RAM in `.phase` and `.dephase`. Its labels then take the RAM address, while its bytes
stay in the ROM. Copy it to RAM before you jump to it:

```asm
        .cpu    z80
        .bank   ROM, base=0x8000, size=0x40     ; a 64-byte ROM image
        .org    0x8000
        jp      COPY
        .org    0x8010
COPY:   ld      hl, RAMCODE             ; copy the routine to RAM
        ld      de, 0xC000
        ld      bc, RAMEND - RAMCODE
        ldir
        jp      0xC000
RAMCODE:
        .phase  0xC000                  ; runs at C000
INRAM:  ld      a, 1
        jr      INRAM
        .dephase
RAMEND:
```

The picture shows where the bytes are and where they run:

![The bytes of INRAM are stored at 801E in the ROM image and run at C000 in RAM](img/phase.svg)

The listing shows both addresses as `load>run`:

```text
  Line  Addr       Bytes        Source
    11  801E                    RAMCODE:
    12  801E>C000                       .phase  0xC000                  ; runs at C000
    13  801E>C000  3E 01        INRAM:  ld      a, 1
    14  8020>C002  18 FC                jr      INRAM
    15  8022                            .dephase
    16  8022                    RAMEND:
```

The rules of a phase are in [`.phase`](#263-phase-and-dephase).

### 12 Call a routine in another ROM bank of the PC-1600

The PC-1600 calls a routine in another ROM bank with `rst 0x20`, followed by the bank number and the address.
`PC1600.inc` names each banked routine as a constant with a bank number, and defines the macro `farcall` for the
call.

1. Include `PC1600.inc`.
2. Call the routine with `farcall`:

   ```asm
           .cpu     z80
           .machine pc1600
           .include "PC1600.inc"
           .org     0xC0C5
           farcall  B3RDSK                 ; a routine in ROM bank 3
           ret
   ```

The listing shows the expansion: `E7` is `rst 0x20`, then the bank 3 and the address 0x4008. The `.assert` line
of the expansion, which writes no bytes, is left out here:

```text
     5  C0C5                       farcall  B3RDSK                 ; a routine in ROM bank 3
        C0C5  E7           + rst     0x20
        C0C6  03           + .db     hasbank(B3RDSK) ? bank(B3RDSK) : 0      ; one error, not two
        C0C7  08 40        + .dw     B3RDSK
```

A routine without a bank number takes a plain `call`. `farcall` of such a routine fails its `.assert`. See
[Bank numbers of symbols](#27-bank-numbers-of-symbols).

### 13 Disassemble a binary

1. Run `cuasm disasm` with the CPU and the address of the first byte:

   ```sh
   cuasm disasm --cpu z80 --org 0xC0C5 hello.bin
   ```

2. To give the addresses names, add `--names` with a `.sym` file, a `.dbg.json` file, or an include file. For an
   include file, write a copy first: `--names` reads only files on disk.

   ```sh
   cuasm include PC1600.inc > PC1600.inc
   cuasm disasm --cpu z80 --org 0xC0C5 --names PC1600.inc --data 0xC0D9-0xC0E6 hello.bin
   ```

3. Mark tables and texts with `--data`, as above. A linear sweep can't tell data from code.
4. To write a file instead of stdout, add `-o prog.asm`.

The output assembles to the same bytes:

```asm
; cuasm disasm --cpu z80 --org 0xC0C5 --names PC1600.inc --data 0xC0D9-0xC0E6 hello.bin
; Image: hello.bin  (34 bytes at C0C5), MD5 426988183caf350fbb0b22bfc6e79a70
	.cpu z80
RESET            = 0x0000
PRTASTR          = 0x00EB
CLS              = 0x0112
CRSRSET          = 0x0115
KEYGET           = 0x0166
	.org 0xC0C5
	call CLS                        ; C0C5  cd1201
	ld de, RESET                    ; C0C8  110000
	call CRSRSET                    ; C0CB  cd1501
	ld de, 0xC0D9                   ; C0CE  11d9c0
	xor a                           ; C0D1  af
	call PRTASTR                    ; C0D2  cdeb00
	call KEYGET                     ; C0D5  cd6601
	ret                             ; C0D8  c9
	.db 0x48, 0x45, 0x4C, 0x4C, 0x4F, 0x2C, 0x20, 0x57 ; C0D9  48454c4c4f2c2057
	.db 0x4F, 0x52, 0x4C, 0x44, 0x21, 0x00 ; C0E1  4f524c442100
```

The include names 0x0000 `RESET`, so `ld de, 0x0000` prints as `ld de, RESET`: a word immediate takes a name when
one fits ([Names](#193-names)).

If you assembled the program yourself, its `.sym` or `.dbg.json` file gives the names of your labels. On the
PC-1403:

```sh
cuasm --sym count.asm
cuasm disasm --cpu sc61860 --org 0x8030 --names count.sym count.bin
```

```asm
; cuasm disasm --cpu sc61860 --org 0x8030 --names count.sym count.bin
; Image: count.bin  (6 bytes at 8030), MD5 a70b2e200f4950fa9c59e350bbff6180
	.cpu sc61860
	.org 0x8030
START:
	lia 0x0A                        ; 8030  020a
	deca                            ; 8032  43
	jrnzm 0x8032                    ; 8033  2902
	rtn                             ; 8035  37
```

The jump to `.loop` prints its address, because the names leave out local labels. Every option is in
[`cuasm disasm`](#19-cuasm-disasm).

### 14 Convert a source from another assembler

1. Run `cuasm convert` with the dialect of the source:

   ```sh
   cuasm convert --from zasm old.asm -o new.asm
   ```

   The dialects are `sc61`, `sdas`, `tasm` and `zasm` ([`cuasm convert`](#20-cuasm-convert)).

2. If the converter refuses a line, it names the line and the column, and writes nothing. Change the line in the
   old source, and run the converter again.
3. Assemble the result, and compare its bytes with those of the old assembler.
4. Add `.machine`, so that `sde` knows which file the machine loads.
5. Add `.entry` where the program has a start address.
6. Replace the addresses of ROM routines with the names from the include file
   ([Call ROM routines by name](#5-call-rom-routines-by-name)).

For example, this zasm source, `old.asm`:

<!-- check: skip -->
```asm
; a zasm source
PUTCHAR equ 0050H
        org 8000H
start   ld  hl,text
loop    ld  a,(hl)
        and a,a
        ret z
        call PUTCHAR
        inc hl
        jr  loop
text    defm "HI",0
```

becomes:

```asm
; a zasm source
PUTCHAR =   0x0050
	.cpu z80
        .org 0x8000
start:   ld hl,text
loop:    ld a,(hl)
        and a
        ret z
        call PUTCHAR
        inc hl
        jr  loop
text:    .db "HI",0
```

`equ` became `=`, `0050H` became `0x0050`, and the labels got their colon. The first `org` brought `.cpu z80` with
it. The Zilog form of `and a,a` is `and a`, and `defm` became `.db`.

### 15 Find the cause of an error

1. Read the first line of the message. It names the file, the line and the column, then the kind and the text:

   ```text
   dup.asm:5:1: error: `START` is already defined
       5 | START:  ret
         | ^~~~~
   dup.asm:3:1: note: first defined here
       3 | START:  ld      a, COUNTER
         | ^~~~~
   cuasm: 1 error; nothing written
   ```

2. Read the notes below it. A note points at the other place that takes part: here, the first definition.
3. If the error lies in a macro, the message points at the call, and a note points into the body:

   ```text
   mac.asm:13:9: error: undefined symbol `SPACE`
      13 |         fill16  0xC010, SPACE
         |         ^~~~~~~~~~~~~~~~~~~~~
   mac.asm:7:1: note: in macro `fill16`
       7 | .loop:  ld      (hl), value
         | ^~~~~~~~~~~~~~~~~~~~~~~~~~~
   ```

4. Look the message up in [Troubleshooting](#a-troubleshooting).

`cuasm` reports up to 100 errors in one run, in the order of the source, and writes no file while there is one
([Diagnostics](#30-diagnostics)).

---

## Part III: Reference

### 16 The command line

```text
cuasm [options] SOURCE.asm                                  assemble
cuasm disasm --cpu CPU IN.bin [options] [-o OUT.asm]        disassemble
cuasm convert --from DIALECT IN.asm [-o OUT.asm]            convert from another assembler
cuasm include [NAME | --export DIR]                         list or write the built-in includes
cuasm --help | --version
```

The first word chooses the command. Each command reads one input file.

```mermaid
flowchart LR
    other["a source for<br/>sc61, sdas, TASM, zasm"] -- "cuasm convert" --> asm[Calc-U-Asm source]
    asm -- cuasm --> files["bytes,<br/>listing, symbols, debug info"]
    bin[binary image] -- "cuasm disasm" --> asm
```

**Values.** Every long option that takes a value also takes it attached: `--cpu=z80`, `--max-errors=5`. Numbers
on the command line use the forms of the source: `0x8000` or `32768`. `-D` and the addresses
of `cuasm disasm` also take an expression, such as `0x4000 + 2`.

**Exit codes**, the same for every command (`cuasm`, `cuasm disasm`, `cuasm convert`, `cuasm include`):

| Code | Meaning |
|---|---|
| 0 | Done. Warnings may have been printed. |
| 1 | The input (source, image, `--names` file) has errors or can't be read. `cuasm` wrote no file. |
| 2 | The command line is wrong, or a file can't be written. For an unknown option, a missing value or a missing source name, the usage text follows the message. |

### 17 Assembler options

```text
cuasm [options] SOURCE.asm
```

`cuasm` assembles one source file per run. That file includes the others with `.include`. The options can stand
before or after the source name.

| Option | Meaning |
|---|---|
| `--cpu NAME` | The CPU, when the source has no `.cpu`: `sc61860`, `lh5801`, `lh5803`, `z80`, `z80u` or `none`. When the source has a `.cpu` too, the two must agree. |
| `--machine LIST` | The machines, in place of every `.machine` line of the source: `--machine pc1500a`, `--machine pc1500,pc1500a`. `machine()` tests these names. |
| `--mem LIST` | The modules of the PC-1500 slot, in place of `.mem`: `--mem ce155`. `none` means no module. |
| `--mem1 LIST`, `--mem2 LIST` | The same for slot 1 and slot 2, in place of `.mem1` and `.mem2` ([the slots of each machine](#252-machine-and-mem)). |
| `-I DIR` | Also look for `.include` and `.incbin` files in DIR, after the folder of the including file and before the built-in includes. Repeatable, searched in order. Also `-IDIR`. |
| `-D NAME=VALUE` | Gives VALUE to `NAME ?= default`, and NAME to `.if`, `.ifdef` and `defined()`. `-D NAME` is `NAME=1`. Repeatable. Also `-DNAME=VALUE`. |
| `-o FILE` | The file of the main output. The default is `SOURCE.bin`, beside the source. The listing, the symbol file and the debug info then go beside FILE. Also `-oFILE`. |
| `-o BANK=FILE` | The file of the output of `.bank BANK`. The default is `SOURCE-BANK.bin`, beside the source. |
| `--list` | Also write the listing `SOURCE.lst`. |
| `--sym` | Also write the symbol file `SOURCE.sym`. |
| `--debug` | Also write the debug info `SOURCE.dbg.json`. |
| `-Wno-cross-bank` | No warning for a reference to a label of another bank at the same addresses. `-Wcross-bank`, the default, turns it back on. Also `-W no-cross-bank`. |
| `--max-errors N` | Stop reporting after N errors. The default is 100. 0 counts as 1. |
| `--raw`, `-f bin` | Accepted for older scripts. They change nothing. |
| `-f load`, `--name` | Errors: `cuasm` writes no loadable files ([Why](#36-why-calc-u-asm-writes-no-loadable-files)). |
| `-h`, `--help` | Print the usage text and exit. |
| `-V`, `--version` | Print the version and exit. |

A relative `-o` path counts from the current folder. Its folder must exist.

### 18 Output files

#### 18.1 Which files `cuasm` writes

| File | Option | Content |
|---|---|---|
| `X.bin` | always | The bytes of the main output. |
| `X-BANK.bin` | always, one per `.bank` | The bytes of the output of that bank. |
| `X.lst` | `--list` | The listing. |
| `X.sym` | `--sym` | The symbol file. |
| `X.dbg.json` | `--debug` | The debug info. |

X is the name of the source without its extension. `-o` changes the names ([Assembler options](#17-assembler-options)):

```sh
cuasm --list -o out/w.bin count.asm         # writes out/w.bin and out/w.lst
cuasm -o ROM=rom.img banks.asm              # writes the output of bank ROM into rom.img
```

- An output with no bytes and no `size=` is not written. If no output has bytes, `cuasm` warns.
- On any error, `cuasm` writes no file. Files of an earlier run stay as they are.

#### 18.2 The listing, `X.lst`

The listing has a header line, then every source line with its line number, address and bytes, 4 bytes per row.
The symbols follow, sorted by name and then by value. [The tutorial](#step-3-read-the-listing) shows a whole
listing.

| In the address column | Meaning |
|---|---|
| `8030` | The address of the statement. |
| `=000A` | The value of a constant, without its bank number. |
| `801E>C000` | The load address and the run address in a `.phase`. |
| `skip` | A line in a branch that is not taken. |

- An included file starts with `; ---- <cuasm>/PC1600.inc (included at line 4)` and ends with
  `; ---- back in hello.asm`. Its lines carry their own line numbers.
- A bank starts with `; ==== bank ROM`.
- A condition line shows its value, `=1` or `=0`, in the bytes column.
- A `.ds` line shows one row of its fill byte, then how many bytes follow: `… 16 more`.
- The lines of a macro expansion follow the call without a line number, each marked with `+`, one `+` per level.
- In the symbol tables, each symbol has its value, its kind (`label`, `local` or `const`) and its place. A value
  with a bank number shows as `3:4008`. The table by value lists the symbols without a bank number first, then those
  of each bank.

#### 18.3 The symbol file, `X.sym`

The symbol file starts with `.SYMBOLS:`. One line follows for each label, local label and constant whose value is
0..0xFFFF: the value in 4 hex digits and the full name. The lines are sorted by value, then by name. The Calc-U
emulators read this format. It has no bank numbers.

```text
.SYMBOLS:
000A COUNT
8030 START
8032 START.loop
```

#### 18.4 The debug info, `X.dbg.json`

The debug info is JSON in the format `calcu-asm-debug`, version 1. The Calc-U Debugger reads it, and so does
`cuasm disasm --names`. It holds:

- the sources, each with its MD5;
- the outputs and their files;
- a line table from addresses to source lines;
- the phases;
- the symbols, each with its kind, bank number and place;
- the metadata of the program: `.machine`, `.mem`, `.entry`, `.usage` and `.breakpoint`.

Every path in the file is relative to the folder of the `.dbg.json` file. The metadata of the `.usage` example in
[`.usage`](#254-usage) reads:

```json
  "entry": 32816,
  "entry_bank": null,
  "usage": ["CALL &8030", "It needs 1 bytes."],
  "breakpoints": [{"value": 32816, "bank": null}],
```

[Syntax §9.1](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#91-the-debug-info) specifies every
field.

#### 18.5 The plain file, `X.bin`

The file holds the bytes of the output from its start to its end, with the gaps filled. It has no header and no
tape format, whatever the `.machine`. `sde` adds the header ([Put the program on the machine](#8-put-the-program-on-the-machine)).

### 19 `cuasm disasm`

```text
cuasm disasm --cpu CPU IN.bin [--org A] [--from A] [--to B] [--names FILE]… [--data A-B]…
             [--json [--at A,B,…]] [-o OUT.asm]
```

`cuasm disasm` decodes a binary image from its first byte to its last, one instruction after the other: a *linear
sweep*. The output is Calc-U-Asm source, and it assembles to the same bytes under the same `.cpu`. An instruction
that would not assemble to the same bytes becomes `.db`, with the instruction in a comment
([Why](#38-why-the-disassembler-writes-some-instructions-as-data)).

#### 19.1 Options

| Option | Meaning |
|---|---|
| `--cpu CPU` | `sc61860`, `lh5801`, `lh5803`, `z80`, `z80u` or `none`. `none` writes every byte as `.db`. Required. |
| `--org A` | The address of the first byte of the image. The default is 0. |
| `--from A`, `--to B` | Only the addresses A to B, both included. The default is the whole image. |
| `--names FILE` | Names for addresses, from a `.sym` file, a `.dbg.json` file or a Calc-U-Asm source such as an `.inc` file. Repeatable. |
| `--data A-B` | The bytes A to B, both included, are data: `.db` lines of 8 bytes. Repeatable. |
| `--json` | Write a JSON array instead of source, one object per instruction. |
| `--at A,B,…` | With `--json`: decode only at these addresses. Repeatable. |
| `-o FILE` | The output file. The default is stdout. |

Every option except `-o` also takes the form `--option=VALUE`. The image must fit below 0x10000 from `--org` on, and
`--from`, `--to` and `--at` must lie inside it.

#### 19.2 The output

```asm
; cuasm disasm --cpu z80 --org 0x8000 --names hi.dbg.json --data 0x800C-0x800E hi.bin
; Image: hi.bin  (15 bytes at 8000), MD5 4bfa02f44a2e704b1851ad2caca8ce0b
	.cpu z80
PUTCHAR          = 0x0050
	.org 0x8000
START:
	ld hl, TEXT                     ; 8000  210c80
	ld a, (hl)                      ; 8003  7e
	or a                            ; 8004  b7
	ret z                           ; 8005  c8
	call PUTCHAR                    ; 8006  cd5000
	inc hl                          ; 8009  23
	jr 0x8003                       ; 800A  18f7
TEXT:
	.db 0x48, 0x49, 0x00            ; 800C  484900
```

- The first lines repeat the command line, and name the image with its size, address and MD5.
- Each instruction line ends with a comment that holds the address and the bytes.
- A name inside the decoded range becomes a `NAME:` line.
- A name outside the range, or inside an instruction, becomes a constant at the top. The output defines only the
  names that it uses.
- The jump to `.next` prints the address `0x8003`, because the names leave out local labels.

[Syntax §12](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#12-disassembler) gives the spelling of
numbers and operands, and the byte sequences that become `.db` on each CPU.

#### 19.3 Names

`--names` reads three kinds of file:

- A `.sym` file. Its names count as labels.
- A `.dbg.json` file. It gives labels and constants, without local labels.
- A Calc-U-Asm source, such as an `.inc` file. `cuasm` assembles it for its labels and constants, and leaves out
  local labels and register names. The source also shows how the value of each constant is written. That form
  decides between names of the same value.

These operands can take a name: jump and call targets, 16-bit immediates, addresses, `.case` addresses, and Z80
ports. A byte immediate and an LH5801 ME1 address never take one. When a value has several names, words and Z80
ports choose differently:

| A word takes, in this order | A Z80 port takes, in this order |
|---|---|
| a label | a constant written as a byte (`0x15`) |
| a constant written as a word (`0x0015`) | a constant written without a width (decimal, an expression) |
| a constant written without a width | a constant written as a word |
| a constant written as a byte | never a label |

Among equal names, the first one read wins, in the order of the `--names` files. With `EXROMCAL = 0x0015` and
`P_SERU = 0x15` in an include, `call 0x0015` becomes `call EXROMCAL`, and `out (0x15), a` becomes
`out (P_SERU), a`. Only a source names ports, because a `.sym` file and a `.dbg.json` file don't say how a value is
written.

#### 19.4 JSON

`--json` writes one object per instruction, on one line each. The example below wraps the line:

```sh
cuasm disasm --cpu z80 --org 0x8000 --json --at 0x8006 hi.bin
```

```json
[
{"addr": 32774, "len": 3, "bytes": [205, 80, 0], "text": "call 0x0050", "mnem": "call",
 "ops": ["0x0050"], "flow": "call", "target": 80, "undoc": false, "data": false}
]
```

| Field | Content |
|---|---|
| `addr`, `len`, `bytes` | The address, the length and the bytes, as numbers. |
| `text` | The line as source. `mnem` and `ops` are its parts. |
| `flow` | How the program goes on after the instruction (below). |
| `target` | The static target of a jump or a call, or `null`. For an LH5801 vector call, the address of the vector. |
| `undoc` | `true` for an undocumented instruction or opcode of any CPU, also when it became `.db`. |
| `data` | `true` when the bytes became `.db`, because they would not reassemble as an instruction. |

| `flow` | Meaning |
|---|---|
| `none` | The next instruction follows. |
| `jump`, `cond_jump` | A jump, or a conditional jump. |
| `call`, `cond_call` | A call, or a conditional call, such as the LH5801 `vcr`. |
| `vector` | An LH5801 `vej` or `vmj`. |
| `return`, `cond_return` | A return, or a conditional return. |
| `halt` | The CPU stops. |
| `indirect` | A jump without a static target, such as `jp (hl)` or `dtc`. |

### 20 `cuasm convert`

```text
cuasm convert --from sc61|sdas|tasm|zasm IN.asm [-o OUT.asm]
```

`cuasm convert` rewrites a source for another assembler in Calc-U-Asm syntax. The result assembles to the same
bytes.

| Option | Meaning |
|---|---|
| `--from DIALECT` | The assembler the source was written for. Required. Also `--from=DIALECT`. |
| `-o FILE` | The output file. The default is stdout. |

| `--from` | The assembler | Typical sources |
|---|---|---|
| `sc61` | sc61, for the SC61860 | PC-1403 programs |
| `sdas` | sdaslh5801, of the sdcc and ASxxxx family | PC-1500 programs, and programs for the LH5803 of the PC-1600 |
| `tasm` | TASM 3.2 with its `-5801` table | the CE-158 and PC-1500 sources of Jeff Birt |
| `zasm` | zasm 4, for the Z80 | PC-1600 programs |

- Each converter covers what real sources of its dialect use. It refuses the rest instead of guessing.
- For each refused line, the converter reports the line and the column. `cuasm` then writes nothing, prints
  `cuasm: N lines refused; nothing written`, and exits with code 1.
- Comments stay as written, and in their column where the code still fits.
- The sc61 and sdas converters write one line out per line in. The tasm and zasm converters can split a line, so
  line numbers can move.
- The tasm converter reads the `#define`s of the files that the source includes, and the sdas and zasm converters
  the names of their macros. All three look for those files beside the source. The tasm converter warns about a
  file it can't read. The other two name the file when they refuse a line that may call one of its macros.
- An included file is not converted with the source. Convert it in a run of its own, before or after the source.

The main rules of each converter follow. The source of each converter, in `crates/cuasm/src/convert/`, has the full
list.

**sc61**

- A file with an `ORG` is a program and gets `.cpu sc61860`. Without an `ORG`, the file is an include.
- The sc61 mnemonics become those of the PC-1403-Ref: `case` becomes `dtc`, `set` becomes `ptc`, and `read` becomes
  `ldpc`.
- sc61 assembles `cpid` to D6. The converter writes `tsid`, which has the same bytes.
- Operands are names, numbers (`$hex`, `&hex`, `&Bbin`) and characters, joined by `+` and `-`. `.H` and `.L` give
  the high byte and the low byte.

**sdas**

- `.area NAME (ABS)` gives `.cpu lh5801`.
- `.ascii`, `.asciz` and the other text directives become `.db`.
- `.ds` and `.blkb` become `.org $ + n`, because sdas leaves a gap where the Calc-U-Asm `.ds` writes bytes.
- `<x` and `>x` become `lo(x)` and `hi(x)`.
- Local labels of the form `n$` become `.Ln`.
- `.macro N, a, ?b` becomes a macro with a local label `.b`.
- The converter refuses `.rept`, `.irp`, `.define`, `.incbin`, `.even` and `.radix`, among others.

**tasm**

- The converter handles `#INCLUDE` and `#IFDEF`.
- A `#DEFINE` flag becomes a `?=` constant, so `-D` can set it.
- A `#DEFINE` with a body becomes a macro, or the converter inlines it as TASM does.
- Statements joined with a backslash (`a \ b`) go on separate lines.
- The converter handles `.TEXT`, `.FILL`, `.MSFIRST` and `.LSFIRST`.
- `VEJ (C4)` becomes `vej 0xC4`.
- TASM groups an expression from left to right. Where C groups it differently, as in `a + b * c`, the converter
  refuses the line.
- The converter refuses the TASM `SCF`.

**zasm**

- `equ` and `defl` become `=`.
- `#define NAME value` becomes `NAME ?= value`, so `-D` can set it.
- `defb` and `defm` become `.db`, `defw` becomes `.dw`, and `defs` becomes `.ds`.
- `#target` and `#code` become `.cpu`, `.org` and `.bank`. A `#code` in each branch of an `#if` is converted too.
- The converter writes the zasm fill byte out. The fill byte is 0x00 under `#target bin` and `#target ram`.
- A far-call macro of the PC-1600 includes becomes a constant with a bank number. Its calls become `farcall NAME`
  ([Bank numbers of symbols](#27-bank-numbers-of-symbols)).
- The operator precedence of zasm differs from that of C. The converter refuses an ambiguous chain of operators.

### 21 `cuasm include`

```text
cuasm include                   list the built-in includes
cuasm include NAME              write one of them to stdout
cuasm include --export DIR      write all of them as DIR/MACHINE/include/NAME
```

`NAME` is compared without regard to case. The list has one line per file, with the machine, the name and the
size:

```text
pc1261   PC1261.inc               79099 bytes
pc1350   PC1350.inc               87853 bytes
pc1350   PC1350-V0.inc            88107 bytes
pc1360   PC1360.inc               41020 bytes
pc1401   PC1401.inc               69084 bytes
pc1403   PC1403.inc               53813 bytes
pc1421   PC1421.inc               82299 bytes
pc1460   PC1460.inc               53410 bytes
pc1475   PC1475.inc               53713 bytes
pc1500   CE150.inc                17879 bytes
pc1500   CE158.inc                37000 bytes
pc1500   PC1500.inc               45347 bytes
pc1500   PC1500-A01.inc           45348 bytes
pc1500   PC1500-A03.inc           45356 bytes
pc1500   PC1500-A04.inc           45273 bytes
pc1600   PC1600.inc               90396 bytes
pc1600   PC1600-NEW.inc          236017 bytes
pc1600   PC1600-OLD.inc          231362 bytes
pc1600   PC1600-LH5803.inc        43126 bytes
pc1600   PC1600-LH5803-NEW.inc    43429 bytes
pc1600   PC1600-LH5803-OLD.inc    42957 bytes
sc61860  SC61860.inc              11046 bytes
```

`--export` writes the layout of Calc-U-SDK, `machines/<machine>/include/`. These are the files that the SDK has. An
unknown NAME is an error with exit code 2.

### 22 Source lines

A line holds at most one statement and at most one comment:

```text
[label:]… [mnemonic operands | .directive arguments | macro arguments] [; comment]
NAME = expression [@ bank]     [; comment]
NAME ?= expression             [; comment]
```

<!-- check: cpu z80 -->
```asm
; a comment line
START:                          ; a label alone
        ld      a, 1            ; an instruction
LOOP:   dec     a               ; a label and an instruction
        jr      nz, LOOP
COUNT = 10                      ; a constant
        .db     COUNT, "TEXT", 0
```

- A **label** ends in a colon. A mnemonic can therefore start in column 0, and indentation has no meaning.
- A **comment** runs from `;` to the end of the line. A `;` inside a string or a character does not start a
  comment.
- A **constant** stands alone on its line, with no label.
- An **identifier** is letters, digits and `_`, and does not start with a digit. It has any length and holds at
  most one dot: `.loop`, `COPY.loop` ([Local labels](#232-local-labels)).
- **Case.** Mnemonics, register names, directives, functions, `.bank` options, CPU names, machine names and
  module names take any case. `LD A,1` is `ld a,1`. Lower case is the convention.
- **Symbols and macro names are case-sensitive.** `Loop` and `loop` are two names.
- A source is UTF-8 text. Characters outside ASCII can stand only in comments.
- A register name of the current CPU cannot be a symbol, in any case. Under `.cpu z80`, neither `a` nor `A` can be
  a label, and neither can `l` or `m`, the condition.

Normative rules: [syntax §1](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#1-lines).

### 23 Symbols

#### 23.1 Labels and constants

A **label** is a name for the address where it stands. A **constant** is a name for a value: `NAME = expression`.
Both can be used above their definition, wherever the value is needed only in pass 2: a *forward reference*
([Why three stages](#35-why-calc-u-asm-assembles-in-three-stages)).

- Each name is defined once. A second label with the same name is an error, and so is a label with the name of a
  constant.
- A constant can be defined again, but only with the same value, so that an include can be read twice.
  Calc-U-Asm compares the values after it evaluates them.

#### 23.2 Local labels

A name that starts with a dot is **local**. It belongs to the global label above it. After `COPY:`, the name
`.loop` is `COPY.loop`. After `FILL:`, the same `.loop` is another name, `FILL.loop`. The full name refers to a
local label from anywhere.

```mermaid
flowchart LR
    subgraph COPY["scope COPY"]
        c1[".loop → COPY.loop"]
        c2[".done → COPY.done"]
    end
    subgraph FILL["scope FILL"]
        f1[".loop → FILL.loop"]
    end
    COPY --> FILL
```

<!-- check: cpu z80 -->
```asm
COPY:   ld      b, 8
.loop:  ldi                     ; COPY.loop
        djnz    .loop
        ret
FILL:   ld      b, 8
.loop:  ld      (hl), a         ; FILL.loop
        inc     hl
        djnz    .loop
        jp      COPY.loop       ; the other scope, by its full name
```

- A local label above the first global label is an error.
- A constant does not open a scope. `.x = 3` after `FILL:` is `FILL.x`.
- The name of a directive, such as `.org`, cannot be a local name. `.mem`, `.mem1` and `.mem2` can.
- Listings, the symbol file and the debug info show full names.
- In a macro body, local labels belong to each expansion ([Macros](#29-macros)).

Normative rules: [syntax §2](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#2-local-labels).

#### 23.3 Constants with a default: `?=` and `-D`

`NAME ?= expression` defines a constant whose value `-D NAME=value` replaces.

- `-D` for a constant defined with `=` is an error.
- A `-D` that no `?=` line and no condition uses gives a warning: `` -D FOO: the source has no `FOO ?= …` ``.
- `?=` takes no `@ bank`.
- `-D` also reaches `.if` and `.ifdef` without a `?=` line ([Conditional assembly](#28-conditional-assembly)).

### 24 Literals and expressions

#### 24.1 Literals

| Form | Examples | Rule |
|---|---|---|
| decimal | `23`, `1_000` | |
| hex | `0x7C01`, `0xFF` | The only hex form. |
| binary | `0b1010_0101` | The only binary form. |
| character | `'A'`, `'\n'`, `'\x1B'` | One byte, 0..255. |
| string | `"COUNT\0"` | Only as a whole `.db` item. |
| `$` | `$`, `$ + 3` | The address of the start of the statement. |

- `_` can stand between two digits in every form.
- The escapes are `\\`, `\"`, `\'`, `\0`, `\n`, `\r`, `\t` and `\xNN`. `\xNN` takes exactly two hex digits.
- Characters and strings are printable ASCII. Write any other byte with an escape.
- The forms of other assemblers are errors, and the message names the Calc-U-Asm form: `$7C01`, `7C01H`, `%1010`,
  `&7C`, `<x`, `>x`, `EQU`, `ORG`, `DB`, `defb`, `.ascii` ([Coming from another assembler](#b-coming-from-another-assembler)).

Normative rules: [syntax §3](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#3-literals).

#### 24.2 Operators and functions

Values are 64-bit signed integers. The operators are those of C, with the precedence of C. The table goes from the
highest precedence to the lowest:

| Level | Operators | Note |
|---|---|---|
| 1 | `-x` `+x` `~x` `!x` | unary |
| 2 | `*` `/` `%` | Division truncates toward zero. |
| 3 | `+` `-` | |
| 4 | `<<` `>>` | The count is 0..63. `>>` keeps the sign. |
| 5 | `<` `<=` `>` `>=` | 0 or 1 |
| 6 | `==` `!=` | 0 or 1 |
| 7 | `&` | |
| 8 | `^` | |
| 9 | `\|` | |
| 10 | `&&` | Evaluates the right side only when the left side is not 0. |
| 11 | `\|\|` | Evaluates the right side only when the left side is 0. |
| 12 | `c ? a : b` | |

| Function | Value |
|---|---|
| `lo(x)` | `x & 0xFF` |
| `hi(x)` | `(x >> 8) & 0xFF` |
| `bank(sym)` | The bank number of a symbol ([Bank numbers](#27-bank-numbers-of-symbols)). |
| `hasbank(sym)` | 1 when the symbol has a bank number, else 0. |
| `defined(NAME)` | 1 when NAME is defined above the line or given with `-D`. Only in conditions. |
| `machine(NAME)` | 1 when a `.machine` above the line names NAME. Only in conditions. |
| `mem(M)`, `mem1(M)`, `mem2(M)` | 1 when the directive of the slot above the line names the module M. Only in conditions. |

<!-- check: cpu lh5801 -->
```asm
TABLE   = 0x7A00
        .org    0x40C5
        ldi     a, hi(TABLE)            ; 0x7A
        ldi     a, lo(TABLE + 0x10)     ; 0x10
LEN     = END - START                   ; a forward reference
START:  .db     LEN
END:
```

Normative rules: [syntax §4](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#4-expressions).

#### 24.3 Range checks

A value that does not fit its field is an error. Calc-U-Asm never cuts it
([Why](#37-why-calc-u-asm-never-cuts-a-value)).

- A **byte** field takes −128..255. Byte fields are `.db` items, the fill value of `.ds`, and byte operands.
- A **word** field takes −32768..65535. Word fields are `.dw` items and word operands.
- Some fields have the range of their encoding: the distance of a relative jump, a Z80 `(ix + d)` (−128..127), a
  bit number (0..7), and the SC61860 `lp` (0..63). The CPU sections list them.
- Overflow of the 64-bit arithmetic is an error. Division by zero is an error.

To cut a value on purpose, write `lo(x)`, `x & 0xFF` or `x & 0xFFFF`.

### 25 Directives

| Directive | Purpose | Section |
|---|---|---|
| `.cpu NAME` | The CPU. | [25.1](#251-cpu) |
| `.machine NAME [, NAME…]` | The machines the program is for. | [25.2](#252-machine-and-mem) |
| `.mem`, `.mem1`, `.mem2 MODULE [, …]` | The memory module that a slot needs. | [25.2](#252-machine-and-mem) |
| `.entry ADDR` | The run address. | [25.3](#253-entry) |
| `.usage "TEXT"` | How to start the program. | [25.4](#254-usage) |
| `.breakpoint ADDR [, ADDR…]` | Where a debugger stops once. | [25.5](#255-breakpoint) |
| `.org ADDR` | The location counter. | [25.6](#256-org) |
| `.db`, `.byte`, `.dw`, `.word`, `.ds` | Bytes, words and fill. | [25.7](#257-db-dw-and-ds) |
| `.include "file"`, `.incbin "file"` | Another source, the bytes of a file. | [25.8](#258-include-and-incbin) |
| `.assert expr [, "message"]` | An error when expr is 0. | [25.9](#259-assert) |
| `.case K, ADDR` | An SC61860 jump-table entry. | [32](#32-sc61860) |
| `.bank`, `.phase`, `.dephase` | Outputs and run addresses. | [26](#26-outputs-banks-and-phases) |
| `.if`, `.elif`, `.else`, `.endif`, `.ifdef`, `.ifndef` | Conditional assembly. | [28](#28-conditional-assembly) |
| `.macro`, `.endm` | Macros. | [29](#29-macros) |
| `NAME = expr [@ bank]`, `NAME ?= expr` | Constants. | [23](#23-symbols), [27](#27-bank-numbers-of-symbols) |

These directives and features do not exist: `.rept`, `.irp`, `.area`, `.globl`, relocation, `.end`, `.list`,
`.nolist` and `.align`. Normative rules:
[syntax §5](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#5-directives).

#### 25.1 `.cpu`

`.cpu NAME` chooses the mnemonics, the register names and the byte order. It comes once, before the first byte.
`.org`, `.bank` and `.phase` can come before it. `--cpu` stands in for it. When the source and the command line both
name a CPU, the names must agree.

| `.cpu` | Instruction set | Byte order |
|---|---|---|
| `sc61860` | SC61860 (PC-1403) | big-endian |
| `lh5801`, `lh5803` | LH5801 and LH5803, which share one instruction set | big-endian |
| `z80` | Z80, the documented instructions in the Zilog spelling (PC-1600) | little-endian |
| `z80u` | Z80 with the undocumented instructions, such as `ld a, ixh` and `sll b` | little-endian |
| `none` | No instructions. Data only. | little-endian |

#### 25.2 `.machine` and `.mem`

`.machine` names the machines that the program is for. Each name is one model. The list can stand on one line or
on several lines. A name given twice is an error.

| `.machine` | `.cpu` |
|---|---|
| `pc1260`, `pc1261`, `pc1262`, `pc1350`, `pc1360`, `pc1401`, `pc1402`, `pc1403`, `pc1403h`, `pc1421`, `pc1460`, `pc1475` | `sc61860` |
| `pc1500`, `pc1500a` | `lh5801` |
| `pc1600` | `z80` or `z80u`. For the PC-1500 side, `lh5801` or `lh5803`. `lh5803` says that the program needs the PC-1600. |

`.mem`, `.mem1` and `.mem2` name the memory module that the program needs. The table gives the slots of
each machine:

| Directive | Machine | Modules |
|---|---|---|
| `.mem` | PC-1500, PC-1500A | `ce151`, `ce155`, `ce161`, `ce1638`, `ce163f` |
| `.mem1` | PC-1600 | the `.mem` modules and `ce1600m` |
| `.mem2` | PC-1600 | `ce161`, `ce1638`, `ce163f`, `ce1600m`, `ce1601m`, `superramr4`, `cus256` (the 256K custom module) |
| `.mem1` | PC-1350 | the RAM cards `card8k` and `card16k` |
| `.mem1`, `.mem2` | PC-1360, PC-1475 | the RAM cards by size: `card2k`, `card4k`, `card8k`, `card16k`, `card32k`; on the PC-1475 also `card64k` |
| `.mem1` | PC-1460 | the RAM cards of the PC-1360 |

- A module name has no dash, and takes any case. A RAM card is named by its size alone, whatever Sharp's
  number of the card.
- Several modules for one slot mean that any of them is enough.
- Without a directive for a slot, the program needs no module in that slot.
- A slot directive needs a `.machine` that has the slot, and each module must fit the slot in one of the machines.

Calc-U-Asm checks only that the names exist and fit together, and writes the plain bytes as always. `sde` reads
`.machine` to choose the form that the machine loads. An emulator or a debugger checks its model and its modules
against the names. A condition tests them with `machine()` and `mem()`
([Assemble one source for several machines](#7-assemble-one-source-for-several-machines)). `--machine`, `--mem`,
`--mem1` and `--mem2` replace the lines of the source.

#### 25.3 `.entry`

`.entry ADDR` is the address where the program starts, 0..0xFFFF. It comes once, and Calc-U-Asm writes no byte for
it.

- `sde` puts the address into the header of a CE-158 file or a PC-1600 file as the run address. The machine then
  starts the program after it loads it. Without `.entry`, the header says *no auto-start*.
- A PC-1403 tape has no run address. For the PC-1403, `sde` names the address in its hint instead.
- The debug info holds the address, and `bank()` of the `.entry` symbol.
- Without `.machine`, `.entry` gives a warning.

#### 25.4 `.usage`

`.usage "TEXT"` is one line that tells a person how to start the program after it is loaded. `sde` and the Calc-U
Debugger show it. No `.bin` file holds it, and the debug info does. `.usage` can repeat, one line per directive, in
order.

- `{expr}` writes a value in upper-case hex with at least 4 digits and no prefix.
- `{expr:d}` writes a value in decimal.
- `{{` and `}}` write a literal brace.
- The values are computed in pass 2, so forward references work.
- Without `.machine`, `.usage` gives a warning.

```asm
        .cpu     sc61860
        .machine pc1403
        .org     0x8030
        .entry   START
        .usage   "CALL &{START}"                    ; CALL &8030
        .usage   "It needs {END - START:d} bytes."  ; It needs 1 bytes.
        .breakpoint START
START:  rtn
END:
```

#### 25.5 `.breakpoint`

`.breakpoint ADDR [, ADDR…]` names addresses where a debugger stops once. The Calc-U Debugger sets the breakpoints
when it loads the program, and removes each one when the program reaches it.

- Each address is 0..0xFFFF. Forward references work.
- `.breakpoint` can repeat.
- The debug info holds the addresses in source order. For a symbol with a bank number, it also holds `bank()` of the
  symbol. No `.bin` file holds them.

#### 25.6 `.org`

`.org ADDR` sets the location counter, 0..0xFFFF.

- A forward `.org` leaves a gap. The fill byte of the output fills it: 0xFF unless `fill=` sets another value.
- A backward `.org` can go into a gap. Bytes that it puts onto a written byte are an error.
- The value must be known when Calc-U-Asm reads the line: only constants and labels defined above the line.

<!-- check: cpu z80 -->
```asm
        .org    0x8000
        jp      MAIN
        .org    0x8010                  ; 8003..800F: the gap, 0xFF
MAIN:   ret
```

#### 25.7 `.db`, `.dw` and `.ds`

<!-- check: cpu z80 -->
```asm
        .db     1, 2, 0xFF, -1, 'A'     ; bytes: -128..255 each
        .db     "HELLO", 0              ; a string is a whole item
        .dw     0x1234, START           ; words, in the byte order of the CPU (Z80: 34 12)
        .ds     16                      ; 16 bytes of the fill byte of the output
        .ds     4, 0                    ; 4 zero bytes
START:  ret
```

- `.byte` is the same as `.db`, and `.word` the same as `.dw`.
- `.db` and `.dw` take a list of at least one item.
- A string is a `.db` item on its own. `"A" + 1` and `.dw "AB"` are errors.
- `.ds N [, fill]` writes N bytes, 0..0x10000. The bytes count as written, so a later `.org` cannot put other bytes
  there.

#### 25.8 `.include` and `.incbin`

`.include "file"` reads another source file in place of the line. Calc-U-Asm looks for the file in this order:

```mermaid
flowchart LR
    a["1. the folder of<br/>the including file"] --> b["2. the -I folders,<br/>in order"] --> c["3. the built-in<br/>includes"]
```

The built-in includes are the include files of the machines, the files that `cuasm include` lists. A program that
includes one therefore assembles wherever Calc-U-Asm runs, also in `sde` and in the Calc-U Debugger.

- A file with the same name beside the source or in an `-I` folder takes precedence over the built-in file.
- The name of a built-in file is compared without regard to case.
- Messages and the debug info name a built-in file `<cuasm>/PC1600.inc`. That is not a path on the disk.
- Includes nest, up to 32 deep. A file that is included twice is read twice: its constants can repeat with the
  same value, and its macros with the same text.
- A file that includes itself is an error.

`.incbin "file" [, offset [, length]]` writes the bytes of a file, all of them or a part. It searches the folder of
the including file and the `-I` folders, but not the built-in includes:

<!-- check: skip -->
```asm
FONT:   .incbin "font.bin"              ; the whole file
        .incbin "rom.bin", 0x100, 0x40  ; 64 bytes from offset 0x100
```

The offset and the length must be known when Calc-U-Asm reads the line.

#### 25.9 `.assert`

`.assert expr [, "message"]` is an error when `expr` is 0. Calc-U-Asm checks it in pass 2, when every address is
known, so an assertion can test addresses:

<!-- check: cpu z80 -->
```asm
        .org    0x8000
CODE:   ret
        .assert $ <= 0x8100, "the code runs into the buffer at 8100"
```

When the assertion fails, the message is `assertion failed: ` and the text, or the expression when there is no
text.

### 26 Outputs, banks, and phases

#### 26.1 The main output

All bytes go to the **main output** unless a `.bank` says otherwise. `cuasm X.asm` writes it to `X.bin`.

- Instructions, `.db`, `.dw`, `.ds`, `.incbin` and `.case` write bytes. These are the *written* bytes.
- An output starts at its lowest written byte and ends after its highest written byte.
- The fill byte, 0xFF, fills the gaps between.

#### 26.2 `.bank` adds outputs

```text
.bank NAME [, size=N] [, base=A] [, fill=B] [, number=K]
```

`.bank NAME` starts an output with its own address space. `cuasm` writes it to `X-NAME.bin`, or to the file that
`-o NAME=file` names. A later `.bank NAME` continues the output. Options given again must have the same values.

| Option | Meaning |
|---|---|
| `base=A` | The output starts at A, and so does the location counter of a new bank. Without `base=`, the counter starts at 0, and the output at its lowest written byte. |
| `size=N` | The output has exactly N bytes from its start, as a ROM image does. A byte below `base` or at `base + size` and above is an error. |
| `fill=B` | The byte that fills the gaps, −0x80..0xFF. The default is 0xFF. |
| `number=K` | The bank number. Labels in the bank get it as `bank(label)`, and `sde` loads a PC-1600 program into this bank. |

This source has two banks for the same address range, as on a machine that switches banks:

```asm
        .cpu    z80
        .bank   B1, base=0x4000, size=0x4000, number=1      ; X-B1.bin
ONE:    ret
        .bank   B2, base=0x4000, size=0x4000, number=2      ; X-B2.bin
TWO:    ret
```

The picture shows the two outputs. Each has its own file, and both cover 0x4000..0x7FFF:

![Two banks, B1 and B2, cover the same addresses 4000 to 7FFF and go to two files](img/banks.svg)

#### 26.3 `.phase` and `.dephase`

`.phase RUN` … `.dephase` assembles code for the run address RUN. The bytes of the code stay at the load address,
and labels and `$` take the run address. The listing shows both addresses as `load>run`, and the debug info records
the phase. [Run code in RAM that is stored in ROM](#11-run-code-in-ram-that-is-stored-in-rom) has an example.

These are errors:

- `.org`, `.bank` or another `.phase` inside a phase. A phase therefore lies in one output and does not nest.
- `.dephase` without `.phase`.
- A `.phase` that is still open at the end of the source.

#### 26.4 Bytes must lie inside their output

- `.org` can set any address 0..0xFFFF, also inside a bank. The bytes must lie inside the output. Calc-U-Asm
  reports the error at the statement that writes outside:

  ```text
  bank.asm:4:2: error: bytes at 0x8002 lie beyond the size of bank ROM (0x8000..0x8002)
  ```

- A backward `.org` can fill a gap. It can never overwrite a written byte.
- These values are needed while Calc-U-Asm places the bytes: the `.org` address, the `.ds` count, the `.bank`
  options, the `.phase` address, and the offset and length of `.incbin`. They must come from constants and labels
  defined **above** the line.

#### 26.5 References between banks

An instruction that names a label of another output gets a warning when the address ranges of the two outputs
overlap. On the machine, the other bank is probably not switched in at that moment. If `TWO` in the example of
[`.bank`](#262-bank-adds-outputs) were `call ONE`, the warning would read `bank B2 refers to B1:ONE directly, and the
two banks share addresses; use the slot or stub`.

- Only labels cause the warning. Constants, data and `bank(…)` do not.
- The main output takes part under the name `main`.
- `-Wno-cross-bank` turns the warning off.

Normative rules: [syntax §6](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#6-outputs-banks-and-phases).

### 27 Bank numbers of symbols

A symbol can carry a bank number.

- A constant gets one with `@`: `B3RDSK = 0x4008 @ 3`. The bank is an expression, not a `.bank` name.
- A label gets the `number=` of its `.bank`.
- `bank(sym)` gives the number. `hasbank(sym)` tells whether there is one.
- `bank()` of a symbol without a bank number is an error, and so is `hasbank()` of an undefined symbol.
- The symbol tables of the listing show a value with a bank number as `3:4008`, but the `.sym` file has no bank
  numbers.

`PC1600.inc` uses bank numbers for the banked ROM routines of the PC-1600, and its macro `farcall` builds the call
from them:

```asm
        .cpu    z80
        .macro  farcall target
        .assert hasbank(target), "farcall needs a constant with a bank: use call"
        rst     0x20
        .db     hasbank(target) ? bank(target) : 0      ; one error, not two
        .dw     target
        .endm

B3RDSK  = 0x4008 @ 3
        farcall B3RDSK          ; E7 03 08 40
```

Normative rules: [syntax §7](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#7-bank-numbers-of-symbols).

### 28 Conditional assembly

```text
        .if     EXPR            ; or .ifdef NAME, .ifndef NAME
        …
        .elif   EXPR            ; any number
        …
        .else                   ; at most one, last
        …
        .endif
```

```asm
        .cpu    sc61860
MODEL   ?= 1403                 ; cuasm -D MODEL=1401 …
        .org    0x8030
        .if MODEL == 1403
        lia     1
        .elif MODEL == 1401
        lia     2
        .else
        .assert 0, "unknown MODEL"
        .endif
        rtn
```

Calc-U-Asm decides each condition while it reads the source, before any address is known
([Why](#35-why-calc-u-asm-assembles-in-three-stages)). A line in a branch that is not taken is a *skipped line*. It
has no bytes, no symbols, no include, no macro and no message.

A condition can use:

- numbers and characters;
- constants defined **above** the line, and `bank()` of a constant;
- names given with `-D`;
- the operators and functions of [Operators and functions](#242-operators-and-functions).

A value that is not 0 is true. A condition cannot use a label, `$`, or a name defined further down. Such a use is an
error, and no branch of its `.if` is taken.

`.ifdef NAME` and `.ifndef NAME` test whether NAME is a symbol defined above the line or a `-D` name.
`defined(NAME)` gives the same test as a value: `.if defined(A) && !defined(B)`. Macro names are not symbols.

- `.elif` is evaluated only when no branch above it was taken.
- A condition line takes no label.
- Nesting has no limit.
- An `.if` is closed in the file that opens it, and in a macro in the same body.
- Any line can be conditional, including `.cpu`, `.machine`, `.include`, `?=` and macro definitions. Two branches
  can define the same name.

In the listing, a condition line shows its value, and a skipped line shows `skip`:

```text
     4        =1                   .if MODEL == 1403
     5  8030  02 01                lia     1
     6                             .elif MODEL == 1401
     7  skip                       lia     2
```

Normative rules: [syntax §10](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#10-conditional-assembly).

### 29 Macros

```text
        .macro  NAME [param, …]
        …body…
        .endm

        NAME    [arg, …]
```

```asm
        .cpu    z80
        .org    0x8000

        .macro  fill16 addr, value      ; 16 bytes at addr := value
        ld      hl, addr
        ld      b, 16
.loop:  ld      (hl), value
        inc     hl
        djnz    .loop
        .endm

START:  fill16  0xC000, 0x20
        fill16  0xC010, 0
        ret
```

Calc-U-Asm replaces every parameter in each body line with its argument, and reads the lines in place of the call.
The listing shows the expanded lines after the call, each marked with `+`:

```text
    12  8000               START:  fill16  0xC000, 0x20
        8000  21 00 C0     + ld      hl, 0xC000
        8003  06 10        + ld      b, 16
        8005  36 20        + .loop:  ld      (hl), 0x20
        8007  23           + inc     hl
        8008  10 FB        + djnz    .loop
```

**Definition**

- The name has no dot. It cannot be a mnemonic or a register name of the current CPU, in any case.
- Parameters are distinct names without a dot. They cannot be mnemonics or register names either: under `.cpu z80`,
  `a` and `b` are not parameters.
- A macro exists from its definition on, in every file. It can be defined again, but only with the same text.
- Macro names are case-sensitive, and separate from symbols.
- A body cannot hold a macro definition or an `.include`. Its conditions must balance within the body.

**Call**

- The arguments are split at the commas outside `( )`, strings and characters, and trimmed.
- A call needs one argument per parameter, and no argument can be empty.
- A label on the call line gets the address of the expansion.
- A local label passed as an argument arrives with the scope of the caller: `.x`, passed after `COPY:`, arrives as
  `COPY.x`.

**Expansion**

- Replacement is text, by whole names, outside strings and comments. Write `(n)` in the body where precedence
  matters: `.db (n) * 2`. Inside a `.usage` text, the names in the `{…}` values are replaced too.
- Local labels in the body, such as `.loop`, belong to each expansion. They become `fill16#1.loop`,
  `fill16#2.loop`, and so on, in the order of assembly.
- Any other label in a body is an ordinary label. A second expansion that defines it is an error.
- Conditions in the body are decided at each expansion.
- A body can call other macros, up to 32 levels deep. A macro that calls itself is an error.
- An error in an expansion is reported at the call, with a note per level that points into the body
  ([Find the cause of an error](#15-find-the-cause-of-an-error)).
- The debug info maps the whole expansion to the call line, so a debugger steps over a call as one line.

Normative rules: [syntax §11](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#11-macros).

### 30 Diagnostics

```text
file:line:col: error|warning|note: message
  line | the source line
       |        ^~~~ the place
```

- `cuasm` writes diagnostics to stderr. Line and column count from 1.
- **Errors** stop `cuasm` from writing files, but not from going on. It reports up to `--max-errors` of them, 100
  by default, then the note `cuasm: note: too many errors; stopped reporting after N`.
- The last line counts the errors shown: `cuasm: 1 error; nothing written`. The exit code is 1.
- **Warnings** are printed, and the files are written.
- **Notes** follow an error or a warning, and point at a second place: the first definition, the body of a macro.
- Diagnostics are sorted by their place in the source as assembled. The lines of an included file stand where the
  file is included. Diagnostics without a place, such as an unused `-D`, come last and start with `cuasm:`.
- A problem with the command line is one line, `cuasm: error: …`, with exit code 2.
- An input that can't be read gives `cuasm: error: cannot read X: …`, with exit code 1. The last line is
  `cuasm: 1 error; nothing written`, or `cuasm: nothing written` for `cuasm disasm` and `cuasm convert`.

[Troubleshooting](#a-troubleshooting) lists the common messages and their fixes. Normative rules:
[syntax §8](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#8-diagnostics).

### 31 Limits

| What | Limit |
|---|---|
| Addresses, `.org`, `.phase`, `base=`, `.entry`, `.breakpoint` | 0..0xFFFF |
| `size=` | 1..0x10000 |
| `number=` | 0 or more |
| Values in expressions | 64-bit signed |
| Byte fields, word fields | −128..255, −32768..65535 |
| Shift count | 0..63 |
| `.ds` count | 0..0x10000 |
| `fill=` and the fill of `.ds` | −0x80..0xFF |
| Nested includes | 32 |
| Nested macro calls | 32 |
| Lines from macro expansions, in total | 1,000,000 |
| Nested conditions, identifier length | no limit |
| Errors reported | 100, or `--max-errors` |
| Bytes per row in the listing | 4 |
| Source files per run | 1, which includes the others |

### 32 SC61860

`.cpu sc61860`. Words are big-endian. The mnemonics are those of the PC-1403-Ref, such as `lii`, `lia`, `lp`,
`film`, `cal` and `jrnzp`. Operands have no register names. The registers are addresses in the internal RAM, and
`PC1403.inc` names them, for example `XREG`. Any name can therefore be a symbol.

```asm
        .cpu    sc61860
        .org    0x8030
START:  lp      10              ; P = 10: internal RAM address
        lii     5
        lia     0x20
        film                    ; 6 bytes at P := A
        cal     0x1234          ; a 2-byte call, 0..0x1FFF
        call    0x4567
        jrz     START           ; backward: jrzm
        jrnzp   .fwd            ; or explicitly
.fwd:   lidp    0x7A00
        rtn
```

```text
     3  8030  8A           START:  lp      10              ; P = 10: internal RAM address
     7  8036  F2 34                cal     0x1234          ; a 2-byte call, 0..0x1FFF
     9  803B  39 0C                jrz     START           ; backward: jrzm
    10  803D  28 01                jrnzp   .fwd            ; or explicitly
```

- **Relative jumps** have a forward form (`…p`) and a backward form (`…m`). Without the letter, `jr`, `jrnz`,
  `jrnc`, `jrz` and `jrc` take the direction from the target. The distance is one byte. `loop` only jumps backward.
- **Ranges.** `lp` takes 0..63, which is folded into the opcode. `cal` takes 0..0x1FFF.
- **Jump tables.** `ptc K, ADDR` gives the number of entries and the address of the default. `dtc` follows. Then
  come K `.case KEY, ADDR` lines, each a byte and a big-endian word, and the default as `.dw`. `.case` exists only
  under this CPU.

```asm
        .cpu    sc61860
        .org    0x8030
DISPATCH:
        ptc     2, .default     ; 2 entries
        dtc
        .case   'A', DO_A
        .case   'B', DO_B
        .dw     .default
.default:
DO_A:
DO_B:   rtn
```

- **One opcode per mnemonic.** The CPU runs some mnemonics from several opcodes, such as `nopw`, `nopt` and `liih`.
  Calc-U-Asm writes the documented opcode. Write the others as `.db`.
- **Machines.** `sde put` sends the program as a `CSAVE M` tape, whichever SC61860 machine `.machine` names
  ([Put the program on the machine](#8-put-the-program-on-the-machine)).

### 33 LH5801 and LH5803

`.cpu lh5801`. `lh5803` has the same instruction set. Words are big-endian. The mnemonics are those of Sharp, such
as `lda`, `sta`, `ldi`, `sjp`, `bch` and `vej`.

```asm
        .cpu    lh5801
        .org    0x40C5
START:  ldi     a, 0x41         ; a byte
        lda     (x)             ; memory at X
        sta     (0x7A00)        ; memory at an address
        sta     #(0xF00A)       ; ME1: the second address space
        lda     #(x)
        sjp     0xE33F          ; a call
        bch     .next           ; forward, from the target
.next:  vmj     0x54            ; a call through the vector at FF54
        vej     0xC0            ; a one-byte call through FFC0
        bzr     START           ; backwards
        rtn
```

```text
     5  40C8  AE 7A 00             sta     (0x7A00)        ; memory at an address
     6  40CB  FD AE F0 0A          sta     #(0xF00A)       ; ME1: the second address space
     9  40D4  8E 00                bch     .next           ; forward, from the target
    12  40D9  99 16                bzr     START           ; backwards
```

- **Registers.** The registers are `a`, `x`, `y`, `u`, `v`, `s` and `p`. The halves are `xl`, `xh`, `yl`, `yh`,
  `ul`, `uh`, `vl` and `vh`. None of them can be a symbol.
- **Memory.** `(x)` and `(0x7A00)` address the memory, ME0. `#(x)` and `#(0xF00A)` address the second address
  space, ME1, where the PC-1500 has its I/O. A disassembly never prints an ME1 address by name.
- **Branches** such as `bch`, `bzr` and `bzs` have no direction in their name. Calc-U-Asm picks forward or backward
  from the target. The distance is one byte. `lop` only branches backward.
- **Vector calls.** `vej 0xC0` to `vej 0xFE` take an even value. The opcode is the vector itself, and the call goes
  through FFC0 to FFFE. `0xF8` to `0xFE` are undocumented. `vmj N` and the conditional `vcr` call through FFxx.
- **Machines.** `.machine pc1500` and `pc1500a` with `.cpu lh5801`, and `.machine pc1600` with `.cpu lh5801` or
  `lh5803`. `sde` sends the program as a CE-158 file, whose header carries `.entry`.

### 34 Z80

`.cpu z80` assembles the documented instructions in the Zilog spelling. `.cpu z80u` adds the undocumented
instructions. Words are little-endian.

```asm
        .cpu    z80u
        .org    0x8000
        ld      a, (ix + 0x12)  ; an index and a displacement, -128..127
        ld      (iy - 1), b
        ld      a, (ix)         ; the same as (ix + 0)
        ex      af, af'
        in      a, (0x40)       ; a port
        out     (c), a
        bit     3, (hl)
        rst     0x38            ; 0x00, 0x08 … 0x38
        im      1               ; 0..2
        ld      a, ixh          ; z80u only
        sll     b               ; z80u only
```

- **Spelling.** Calc-U-Asm uses the Zilog spelling, with a comma and a space: `ld a, (hl)`, `jr nz, .loop`,
  `ex de, hl`, `(ix + d)`. The conditions are `nz`, `z`, `nc`, `c`, `po`, `pe`, `p` and `m`.
- **Undocumented instructions** assemble under `z80u`. They include `ixh`, `ixl`, `iyh`, `iyl`, `sll`, `in (c)`,
  `out (c), 0`, and the DD CB register copies such as `rlc (ix + 2), b`. Under `.cpu z80`, the error names them:

  ```text
  undoc.asm:2:2: error: `ld a, ixh` is undocumented; `.cpu z80u` assembles it
  ```

  `ixh`, `ixl`, `iyh` and `iyl` are register names under both CPUs, so they cannot be symbols.
- **Ranges.** `(ix + d)` takes −128..127, `rst` a multiple of 8 in 0x00..0x38, and `im` 0..2.
- **One opcode per instruction.** The CPU runs some instructions from several opcodes. For example, `neg` is ED 44
  and ED 4C. Only the documented opcode assembles.
- **Far calls.** The banked ROM routines of the PC-1600 are constants with a bank number. Call them with `farcall`
  ([Call a routine in another ROM bank](#12-call-a-routine-in-another-rom-bank-of-the-pc-1600)).
- **Machine.** `.machine pc1600`. `sde` sends the program as a PC-1600 file, with a 24-bit load address and a
  24-bit run address. The load bank is the `number=` of the output.

---

## Part IV: Explanation

### 35 Why Calc-U-Asm assembles in three stages

Calc-U-Asm reads the source, then runs pass 1, then pass 2. Each stage knows more than the stage before it, and
most rules about what you can write where follow from that order.

```mermaid
flowchart LR
    F["files<br/>.include, -I"] --> L["read and lex<br/>decide .if<br/>expand macros"]
    L --> P1["pass 1<br/>sizes and addresses:<br/>every label gets its value"]
    P1 --> P2["pass 2<br/>operands, .db/.dw,<br/>.assert, range checks"]
    P2 --> O["outputs<br/>.bin · .lst<br/>.sym · .dbg.json"]
```

1. **Reading.** Calc-U-Asm reads the source and its includes line by line. It decides the conditions and expands
   the macros on the way. At this stage, a line knows only what stands above it.
2. **Pass 1** places every statement. It needs the size of each instruction, and each `.org` address, `.ds` count,
   `.bank` option and `.phase` address. At the end of pass 1, every label has its address.
3. **Pass 2** computes the operands and the data, checks every range and every `.assert`, and writes the bytes.
   Forward references work here, because every label has its address.

**Why a condition sees only the lines above it.** A condition that could test a label would create a loop. The
condition could remove code above the label, which would move the label, and the move could change the condition.
An assembler that allows this needs extra passes, and some sources never settle. Calc-U-Asm avoids the loop: a
condition is decided when its line is read, from values that are already fixed. To check an address, `.assert`
runs in pass 2 and changes no bytes.

**Why pass 1 needs names defined above.** Pass 1 cannot place the bytes after an `.org` without its address. A name
defined further down has no value yet at that point, so the values that pass 1 needs come from names defined above.
All other values wait for pass 2.

**Why an error writes no file.** A partial `.bin` file looks like a valid program, and it fails on the machine. A
build that stops with exit code 1 and no file is the safer failure.

### 36 Why Calc-U-Asm writes no loadable files

A *loadable file* is a program in the form that its machine loads: a `CSAVE M` tape for the PC-1403, a CE-158 file
for the PC-1500, a PC-1600 file with a 24-bit load address. Calc-U-Asm writes none of them. It writes the plain
bytes, and Sharp-Data-Exchange adds the header.

```mermaid
flowchart LR
    asm[X.asm] --> lib["the Calc-U-Asm library:<br/>the plain bytes"]
    lib --> bin["cuasm: X.bin"]
    lib --> sde["sde: the header<br/>of .machine"]
    sde --> load["X.ce140f.bin · X.ce158.bin ·<br/>X.pc1600.bin"]
```

The header is about the transfer, not about the program. It holds a file name, a run address and, on the PC-1600, a
bank, and each machine has its own layout. `sde` already needs all of that to send a file, and it reads the same
`.machine`, `.org` and `.entry` through the Calc-U-Asm library. Keeping the header code in one program means that a `.bin`
from `cuasm` and an `.asm` sent by `sde` can't drift apart. The plain bytes are also what a ROM image, the debugger and
`cuasm disasm` need.

The cost is one more command when you want a file to keep: `sde convert X.asm`. That is why `-f load` and `--name`
are errors that name the `sde` command, instead of options that quietly do nothing. Earlier versions wrote the
files themselves. [Syntax §9.3](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md#93-loadable-files-not-supported-at-present)
keeps their description.

### 37 Why Calc-U-Asm never cuts a value

Many assemblers keep the low byte of a value that doesn't fit and go on. A program built that way assembles
without a message and does something else on the machine. In the tutorial, `-D COUNT=300` would make the loop count
from 44, because 300 is 0x12C and its low byte is 0x2C.

Calc-U-Asm stops instead, with `300 (0x12C) does not fit in a byte operand (-128..255); write lo(x) or x & 0xFF to
truncate`. The range admits both signed and unsigned bytes, because both are common in real sources: `-1` and
`0xFF` are the same byte. When you want the low byte, `lo(x)` says so in the source, and the next reader sees it.

### 38 Why the disassembler writes some instructions as data

`cuasm disasm` promises one thing: its output assembles to the same bytes under the same `.cpu`. Every choice in
the output follows from that promise.

- **Two opcodes, one mnemonic.** The Z80 runs `neg` from ED 44 and from ED 4C. The assembler writes ED 44 for
  `neg`, so ED 4C can't come back as `neg`. It becomes `.db 0xED, 0x4C`, with `neg` in the comment.
- **Undocumented instructions** under `.cpu z80` become `.db` with the instruction in the comment, because only
  `z80u` assembles them. Disassemble with `--cpu z80u` to see them as instructions.
- **Data.** A linear sweep decodes every byte as code, because it can't know where a table starts. Text then turns
  into strange instructions, and an instruction can swallow the first byte of the code after the table. `--data`
  tells the sweep where the data is.
- **Local labels.** The names leave out local labels, because their scope is gone in a binary. A jump to one prints
  its address.

A tracer that follows jumps could tell code from data by itself. The sweep is simpler and never guesses: where it
is wrong, you see it, and `--data` corrects it.

---

## Appendices

### A Troubleshooting

The messages are shown as `cuasm` prints them, after `file:line:col:` or `cuasm:`.

**Command line**

| Message | What to do |
|---|---|
| `error: unknown option --bogus` | A misspelled option: check it against [Assembler options](#17-assembler-options). |
| `error: no source file given` | No source name: add it. |
| `error: one source file only` | Two names: `cuasm` assembles one file, which includes the others. |
| `error: --cpu needs a value` | The value is missing: write `--cpu z80`. |
| `error: cannot read nofile.asm: not found (tried nofile.asm)` | The source does not exist at that path: check the name and the current folder. |
| `error: cannot write nodir/x.bin: No such file or directory (os error 2)` | The folder of `-o` does not exist: create it. |
| `error: -o NOPE=…: the source has no bank NOPE with bytes` | `-o BANK=FILE` names a bank that is missing or empty: check the name in `.bank`. |
| `error: -f load: cuasm writes no loadable files …` | Loadable files come from `sde`: run `sde convert X.asm` ([Why](#36-why-calc-u-asm-writes-no-loadable-files)). |
| `error: unknown warning -Wfoo; known: cross-bank, no-cross-bank` | Use `-Wno-cross-bank` or `-Wcross-bank`. `-W size` no longer exists and gives this error too. |
| `` error: include: write `cuasm include`, `cuasm include NAME` or `cuasm include --export DIR` `` | `cuasm include` takes one name at most: run it once per file. |
| `error: -D X=y+: expected a value` | The `-D` value is not a number or an expression: fix it. |
| `` warning: -D NOTUSED: the source has no `NOTUSED ?= …` `` | No `?=` line and no condition uses the name: check the spelling, or add `NOTUSED ?= …`. |
| `` error: unknown cpu `foo`; known: none, sc61860, … `` | Use one of the names listed. |

**Source**

| Message | What to do |
|---|---|
| `` error: no cpu: start the source with `.cpu NAME` or pass --cpu `` | No CPU: add `.cpu` at the top. |
| `` error: undefined symbol `COUNTER` `` | A typo, or a missing include: fix the name, or add the `.include` that defines it. |
| `` error: undefined symbol `START.lop` `` | A local label that the scope lacks: fix the name, or write the full name `OTHER.lop`. |
| `error: cannot include nope.inc: not found (tried nope.inc)` | The file is not beside the source or in an `-I` folder: add `-I DIR`, or check `cuasm include`. |
| `` error: `START` is already defined `` | Two labels with one name: rename one. The note shows the first. |
| `` error: `b` is a register of cpu z80; it cannot be a symbol `` | A register name as a label: rename it. Under `z80`, `l` and `m` are taken too. |
| `` error: unknown instruction `mov` for cpu z80 `` | Not a mnemonic of this CPU: check the `.cpu` and the CPU section. |
| `` error: no form of `ld` takes these operands; the forms with this first operand: … `` (or `its forms: …`) | The operands don't fit: pick one of the listed forms. Without a match on the first operand, the list shows at most 12 forms and ends with `and N more`. |
| `` error: `ld a, ixh` is undocumented; `.cpu z80u` assembles it `` | Write `.cpu z80u`. |
| `error: 300 (0x12C) does not fit in a byte operand (-128..255); …` | The value is too large: fix it, or write `lo(x)` for the low byte ([Range checks](#243-range-checks)). |
| `error: 70000 (0x11170) does not fit in a word (-32768..65535); …` | Write `x & 0xFFFF` if you mean the low word. |
| `error: jump target out of range: 4094 bytes from the next instruction, -128..127` | A relative jump is too far: use the absolute jump of the CPU. |
| `` error: the value of `Y` is needed in pass 1 but is defined later (line 4) `` | An `.org`, a `.ds` count or a `.bank` option uses a name defined further down: move the definition up. |
| `` error: `X` is not defined above this line; `.ifdef X` tests whether it is `` | A condition uses a name defined further down: move the definition up. |
| `` error: `START` is a label: its address is known only after the conditions are decided; … `` | A condition tests a label: use `.assert` for addresses. |
| `error: bytes at 0x8002 lie beyond the size of bank ROM (0x8000..0x8002)` | The code grew past `size=`: shorten it, or raise `size=`. |
| `error: bytes at 0x8001 overwrite bytes already written (line 3)` | A backward `.org` lands on written bytes: check the addresses. |
| `` error: local label `.x` has no global label before it `` | Add a global label above it. |
| `` error: -D X cannot override `X = …`; declare it with `?=` `` | Write `X ?= …` in the source. |
| `` error: hex is written 0x7C here (not `7CH`) `` | The form of another assembler: see [Coming from another assembler](#b-coming-from-another-assembler). The same holds for `binary is written …`, `` a constant is written `X = value` `` and `` `org` is `.org` here ``. |
| `` error: `.machine pc1403` needs cpu sc61860 `` | The machine and the CPU disagree: fix `.cpu` or `.machine`. |
| `` error: `.cpu sc61860` disagrees with --cpu z80 `` | Drop `--cpu`, or make it match. |
| `` error: `.cpu` must come before the first byte `` | Move `.cpu` to the top. |
| `` error: `.phase` without `.dephase` `` | Close the phase with `.dephase`. |
| `` error: `.if` is not closed in ifopen.asm `` | Add the `.endif` in the same file. |
| `` error: macro `MAC` calls itself: MAC → MAC `` | Remove the recursion. |
| `error: assertion failed: too low` | Your own `.assert` failed: its text says why. |
| `` warning: `.entry` without `.machine`: the run address is for the file a loader (sde) makes for a machine, and none is named `` | Add `.machine` or pass `--machine`, or drop `.entry`. |
| `` warning: `.usage` without `.machine`: the text is for the file a loader (sde) makes for a machine, and none is named `` | Add `.machine` or pass `--machine`, or drop `.usage`. |
| `warning: the source produced no bytes; no binary written` | Only constants or skipped lines: check the conditions. |
| `warning: bank B2 refers to B1:ONE directly, and the two banks share addresses; …` | Switch the bank in before the call, or call through a stub. Turn it off with `-Wno-cross-bank`. |
| `note: too many errors; stopped reporting after 100` | Fix the first errors and assemble again, or raise `--max-errors`. |

**`cuasm disasm` and `cuasm convert`**

| Message | What to do |
|---|---|
| `error: cannot read PC1600.inc: No such file or directory (os error 2)` | `--names` needs a file: write a copy with `cuasm include PC1600.inc > PC1600.inc`. |
| `error: disasm: empty.bin is empty` | The image has no bytes: check the file name, or the step that made the file. |
| `error: disasm: --cpu NAME is needed (none, sc61860, …)` | Add `--cpu`. |
| `error: disasm: --at needs --json` | Add `--json`, or drop `--at`. |
| `` error: TASM reads `a + b * c` left to right, C and cuasm as `a + (b * c)`: … `` | Add parentheses in the TASM source, and convert again. |
| `cuasm: 1 line refused; nothing written` | Each refused line has its message above: change those lines in the old source. |
| `` error: unknown dialect `foo`; known: sc61, sdas, tasm, zasm `` | Use one of the names listed. |

**Symptoms**

| What you see | What to do |
|---|---|
| A `.bin` file with old bytes after an error | `cuasm` writes nothing on an error. The file is from an earlier run. |
| The program crashes on the machine, and the listing looks right | Check `.org` against the free memory of the machine, and the `.machine` that `sde` used. |
| The disassembly shows nonsense in the middle of the code | A table or a text: mark it with `--data A-B`. |

### B Coming from another assembler

Calc-U-Asm has one spelling for each thing. For most spellings of other assemblers, the error message names the
Calc-U-Asm spelling. `cuasm convert` rewrites sc61, sdas, TASM and zasm sources
([Convert a source](#14-convert-a-source-from-another-assembler)).

| Other assemblers | Calc-U-Asm |
|---|---|
| `$7C01`, `7C01H`, `&7C01` | `0x7C01` |
| `%1010`, `1010B` | `0b1010` |
| `NAME EQU 5`, `NAME .equ 5` | `NAME = 5` |
| `ORG 0x8000`, `. = 0x8000` | `.org 0x8000` |
| `DB`, `DEFB`, `.BYTE`, `.FCB` | `.db` |
| `DW`, `DEFW`, `.WORD`, `.FDB` | `.dw` |
| `DS 10`, `DEFS 10`, `.BLKB 10`, `.RMB 10` | `.ds 10`, which writes fill bytes. To leave a gap, write `.org $ + 10`. |
| `.ASCII "AB"`, `DEFM "AB"`, `.TEXT "AB"` | `.db "AB"` |
| `.ASCIZ "AB"` | `.db "AB", 0` |
| `<x`, `>x`, `x.L`, `x.H` | `lo(x)`, `hi(x)` |
| `.` or `*` for the current address | `$` |
| `label` in column 1 without a colon | `label:` |
| `#INCLUDE`, `INCLUDE` | `.include "file"` |
| `#IFDEF X` | `.ifdef X` |
| `MACRO` … `ENDM`, `#DEFINE F(a)` | `.macro F a` … `.endm` |
| `END` | Nothing. The source ends at the end of the file. |

These features do not exist:

- `.rept` and `.irp`. Write the lines out, or write a macro for each case.
- `.align`. Write `.org (($ + 15) / 16) * 16`.
- `.area`, `.globl`, `.module` and relocation. Calc-U-Asm writes absolute code.
- `.list` and `.nolist`.

### C Words used in this manual

| Word | Meaning |
|---|---|
| **bank** | An output of its own, started by `.bank`. |
| **bank number** | The number of a bank, set with `number=`. The machine uses it to switch the bank in. A constant can carry a bank number with `@`. |
| **built-in include** | An include file of a machine that Calc-U-Asm holds: `cuasm include` lists them. |
| **constant** | A name for a value: `NAME = expr`. |
| **debug info** | The file `X.dbg.json`: lines, symbols and metadata for a debugger. |
| **fill byte** | The byte that fills the gaps of an output. 0xFF unless `fill=` sets another value. |
| **forward reference** | A use of a symbol above its definition. It works wherever the value is needed only in pass 2. |
| **label** | A name for the address where it stands: `NAME:`. |
| **linear sweep** | Disassembly from the first byte to the last, one instruction after the other. |
| **load address** | The address where the bytes are stored. In a `.phase`, it differs from the run address. |
| **loadable file** | A program in the form that its machine loads: a tape, a CE-158 file or a PC-1600 file. `sde` makes it. |
| **local label** | A `.name` label, which belongs to the global label above it. |
| **ME0, ME1** | The two address spaces of the LH5801. ME0 is the memory. ME1 is the I/O space, written `#(…)`. |
| **output** | A range of bytes that `cuasm` writes to one file. The main output is one output, and each bank is another. |
| **pass 1, pass 2** | Pass 1 places every byte. Pass 2 computes the bytes. |
| **phase** | Code that is assembled for another address than the one where it is stored (`.phase`). |
| **run address** | The address where code runs, which is the value of its labels. `.entry` sets the run address of a program. |
| **skipped line** | A line in a branch of a condition that is not taken. |
| **written byte** | A byte that a statement put into an output, as opposed to a gap. |
