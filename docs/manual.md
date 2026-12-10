# cuasm — the manual

<!-- version -->

An assembler, disassembler and source converter for Sharp's pocket computers: SC61860 (PC-1403),
LH5801/LH5803 (PC-1500, the PC-1600's second CPU) and Z80 (PC-1600), in one syntax.

This manual has two halves. **Getting started** (Part I) is short: install, a first program, the tasks that come up
every day. **The reference** (Parts II–IV) says everything: the command line, the language, the output files and
the CPUs, each with examples. The normative rules, terse and complete, are in [syntax.md](syntax.md); the
reference links to its sections (*syntax §5*) where the fine print lives.

Not covered here: the [Calc-U-SDK](https://github.com/tinue/Calc-U-SDK) (the machines' include files, the ROM
disassemblies, the VS Code debugger), [sde](https://github.com/tinue/Sharp-Data-Exchange) (sending files to a real
machine) and [Calc-U](https://calc-u.org) (the emulators). They are mentioned where cuasm's files go to them.

**Contents**

- Part I — Getting started
  [1 Install](#1-install) ·
  [2 A first program](#2-a-first-program) ·
  [3 Everyday tasks](#3-everyday-tasks)
- Part II — The command line
  [4 Overview](#4-overview) ·
  [5 Assembling](#5-assembling) ·
  [6 Disassembling: cuasm disasm](#6-disassembling-cuasm-disasm) ·
  [7 Converting: cuasm convert](#7-converting-cuasm-convert)
- Part III — The language
  [8 Source lines](#8-source-lines) ·
  [9 Symbols](#9-symbols) ·
  [10 Literals and expressions](#10-literals-and-expressions) ·
  [11 Directives](#11-directives) ·
  [12 Memory: outputs, banks and phases](#12-memory-outputs-banks-and-phases) ·
  [13 Banks of symbols](#13-banks-of-symbols) ·
  [14 Conditional assembly](#14-conditional-assembly) ·
  [15 Macros](#15-macros) ·
  [16 How cuasm assembles](#16-how-cuasm-assembles) ·
  [17 Output files](#17-output-files) ·
  [18 Diagnostics](#18-diagnostics)
- Part IV — CPUs and machines
  [19 SC61860](#19-sc61860) ·
  [20 LH5801 and LH5803](#20-lh5801-and-lh5803) ·
  [21 Z80](#21-z80)
- Appendices
  [A Coming from another assembler](#a-coming-from-another-assembler) ·
  [B Glossary](#b-glossary)

---

# Part I — Getting started

## 1 Install

- **With the SDK:** the Calc-U-SDK's `install.sh` puts a released `cuasm` into the SDK's `toolchain/bin`, next to
  the include files of each machine. See the SDK's
  [getting started](https://github.com/tinue/Calc-U-SDK/blob/main/docs/getting-started.md).
- **A release:** each [release](https://github.com/tinue/Calc-U-Asm/releases) has `cuasm` for macOS (a signed
  `.pkg` and a tarball), Linux and Windows (x86-64 and ARM). Put it on your `PATH`.
- **From source:** with Rust installed, `cargo build --release` in a clone of this repository writes
  `target/release/cuasm`.

```sh
cuasm --version         # e.g. cuasm 0.9.0
cuasm --help            # every option, in brief
```

## 2 A first program

A PC-1403 program that counts down from 10. Save it as `count.asm`:

```asm
        .cpu     sc61860        ; the CPU: chooses the mnemonics
        .machine pc1403         ; the machine: for sde, which sends it
        .org     0x8030         ; where the program goes
COUNT   ?= 10                   ; a constant; -D COUNT=… replaces it
START:  lia     COUNT           ; A = COUNT
.loop:  deca                    ; A = A - 1
        jrnz    .loop           ; until it is 0
        rtn
```

```sh
cuasm --list count.asm
```

cuasm writes, beside the source:

```mermaid
flowchart LR
    src[count.asm] --> cuasm
    cuasm --> bin["count.bin<br/>the program's bytes"]
    cuasm --> lst["count.lst<br/>the listing (--list)"]
    src -. "sde put: a tape, CLOAD M" .-> pc[PC-1403]
```

`count.lst` shows what each line became:

```text
  Line  Addr  Bytes        Source
     1                             .cpu     sc61860        ; the CPU: chooses the mnemonics
     2                             .machine pc1403         ; the machine: for sde, which sends it
     3  8030                       .org     0x8030         ; where the program goes
     4        =000A        COUNT   ?= 10                   ; a constant; -D COUNT=… replaces it
     5  8030  02 0A        START:  lia     COUNT           ; A = COUNT
     6  8032  43           .loop:  deca                    ; A = A - 1
     7  8033  29 02                jrnz    .loop           ; until it is 0
     8  8035  37                   rtn
```

`count.bin` holds the program's 6 bytes and nothing else: no header, no tape. To run the program on a PC-1403,
let [sde](https://github.com/tinue/Sharp-Data-Exchange) send the source: `sde put count.asm` assembles it and
plays it as a tape, which the machine loads with `CLOAD M`; `CALL &8030` runs it (§5.3).

To debug the program in [Calc-U](https://calc-u.org), add `--debug`: it writes `count.dbg.json`, which the
debugger reads, with `count.bin`, to step through the source. The SDK's VS Code extension does this for you.

## 3 Everyday tasks

**See what was assembled.** `--list` writes the listing `X.lst`; `--sym` the symbol table `X.sym`
(`.SYMBOLS:`, address and name per line, the format Calc-U reads).

```sh
cuasm --list --sym count.asm
```

**Use a machine's ROM routines by name.** cuasm holds an include file per machine with the names of the ROM's
routines, system RAM and I/O (the SDK's `machines/*/include/`). Include it; cuasm finds it without `-I`:

<!-- check: skip -->
```asm
        .include "PC1600.inc"           ; or PC1403.inc, PC1500.inc
        call    CLS                     ; a ROM routine, by name
```

```sh
cuasm hello.asm
cuasm include                                   # the built-in include files
cuasm include PC1600.inc > PC1600.inc           # a copy to read, or to change for this program
```

**Build variants from one source.** A constant written with `?=` has a default that `-D` replaces; `-D` also
reaches `.if`:

```sh
cuasm count.asm                 # COUNT = 10
cuasm -D COUNT=200 count.asm    # COUNT = 200
```

**Put the program on the machine.** sde sends the source, assembled, in the form the machine loads, or adds
the header to cuasm's `.bin` (§5.3):

```sh
sde put count.asm                                   # assembled and sent
sde put -d pc1500 --start-address 40C5 prog.bin     # a header added, then sent
```

**Make a ROM image of a fixed size.** A `.bank` with `size=` is an image of exactly that size, its gaps filled:

<!-- check: cpu z80 -->
```asm
        .bank   ROM, base=0x8000, size=0x2000, fill=0xFF    ; an 8 KB image: X-ROM.bin
        .org    0x8000
        .db     0x55, 0xAA                                  ; a module header
```

**Disassemble a binary.** `cuasm disasm` turns bytes back into source that reassembles to the same bytes; names
from a `.sym`, a `.dbg.json` or an include make it readable:

```sh
cuasm disasm --cpu z80 --org 0x8000 --names PC1600.inc prog.bin -o prog.asm
```

**Convert a source written for another assembler.** `cuasm convert` rewrites sc61, sdas, TASM and zasm sources
into cuasm syntax:

```sh
cuasm convert --from zasm old.asm -o new.asm
```

**Read an error.** Every message names the file, line and column, shows the line and points at the place. On any
error, cuasm writes nothing and exits with 1:

```text
count.asm:5:17: error: 300 (0x12C) does not fit in a byte operand (-128..255); write lo(x) or x & 0xFF to truncate
    5 | START:  lia     COUNT           ; A = COUNT
      |                 ^~~~~
cuasm: 1 error; nothing written
```

---

# Part II — The command line

## 4 Overview

```text
cuasm [options] SOURCE.asm                                  assemble
cuasm disasm --cpu CPU IN.bin [options] [-o OUT.asm]        disassemble
cuasm convert --from DIALECT IN.asm [-o OUT.asm]            convert from another assembler
cuasm --help | --version
```

```mermaid
flowchart LR
    other["a source for<br/>sc61, sdas, TASM, zasm"] -- "cuasm convert" --> asm[cuasm source]
    asm -- cuasm --> files["bytes,<br/>listing, symbols, debug info"]
    bin[binary image] -- "cuasm disasm" --> asm
```

An option takes its value as the next argument or attached: `-I dir` or `-Idir`, `--cpu z80` or `--cpu=z80`.
Numbers on the command line are written as in the source: `0x8000` or `32768`.

**Exit codes.** 0: done (warnings may have been printed). 1: the source has errors, nothing was written. 2: the
command line is wrong (an unknown option, a missing value or file); the usage text follows the message.

## 5 Assembling

```text
cuasm [options] SOURCE.asm
```

One source file per run; it includes the others (`.include`). The output files go beside the source unless `-o`
says otherwise.

### 5.1 Options

| Option | Meaning |
|---|---|
| `--cpu NAME` | The CPU, when the source has no `.cpu`: `sc61860`, `lh5801`, `lh5803`, `z80`, `z80u`, `none`. When both are given they must agree. |
| `--machine LIST` | The machines in place of every `.machine` of the source: `--machine pc1500a`, `--machine pc1500,pc1500a`. The source's `.machine` lines are then left aside, and `machine()` asks for these (§11.2). |
| `--mem LIST`, `--mem1 LIST`, `--mem2 LIST` | The module in place of that slot's directives: `--mem ce155`; `--mem none`, no module. The emulators and presets set a source's machine and memory this way. |
| `-I DIR` | Look for `.include` and `.incbin` files in DIR as well, after the including file's own directory and before the built-in includes (§11.7). Repeatable; searched in order. |
| `-D NAME=VALUE` | Give `NAME ?= default` the value VALUE, and NAME to `.if`/`.ifdef`. `-D NAME` is `NAME=1`. Repeatable. |
| `-o FILE` | The main output's file (default: `SOURCE.bin`, beside the source). |
| `-o BANK=FILE` | The file of the output of `.bank BANK` (default: `SOURCE-BANK.bin`). |
| `--list` | Also write the listing `SOURCE.lst`. |
| `--sym` | Also write the symbol table `SOURCE.sym`. |
| `--debug` | Also write the debug info `SOURCE.dbg.json`. |
| `--raw`, `-f bin` | Accepted, for older scripts; they change nothing. `-f load` and `--name` are errors: the machine's file is sde's (§5.3). |
| `-Wno-cross-bank` | No warning when code names a label of another bank that shares its addresses (§12.5). `-Wcross-bank` turns it back on. |
| `-W size` | Reserved for notes where a shorter instruction would do; this version gives none. |
| `--max-errors N` | Stop reporting after N errors (default 100). |
| `-h`, `--help` | The usage text. |
| `-V`, `--version` | The version. |

### 5.2 Which files are written

Every source has one **main output**, written to `X.bin`, and one output per `.bank`, written to `X-BANK.bin`
(§12). Each file holds the output's bytes from its start to its end, gaps filled, and nothing else: no header, no
tape format, whatever the `.machine`. An output with no bytes (and no `size=`) is not written. Besides, `--list`
writes `X.lst`, `--sym` `X.sym` and `--debug` `X.dbg.json`.

`-o` names the files:

```sh
cuasm -o out/w.bin count.asm                # out/w.bin
cuasm -o ROM=rom.img banks.asm              # bank ROM's output into rom.img
```

The folder of an `-o` must exist.

### 5.3 Onto the machine: sde

cuasm writes the program's bytes; a pocket computer loads a file with a header (the PC-1500's CE-158 file, the
PC-1600's file) or a tape. [sde](https://github.com/tinue/Sharp-Data-Exchange) makes that form and sends it,
in one of two ways:

```mermaid
flowchart LR
    asm[X.asm] -- cuasm --> bin["X.bin<br/>the bytes"]
    asm -- "sde put X.asm" --> load["a tape · a CE-158 file ·<br/>a PC-1600 file"]
    bin -- "sde put --start-address …" --> load
    load --> pc[the pocket computer]
```

**Send the source.** `sde put` assembles a `.asm` itself, with the cuasm library, and sends it in the form its
`.machine` loads: the load address comes from `.org`, the run address from `.entry`, and after sending, sde shows
the `.usage` lines, how to start the program. `-I` reaches the assembler as with cuasm. `sde convert` does the
same into a file, to send later or keep:

```sh
sde put hello.asm               # assembled, then sent
sde convert game.asm            # game.tap
```

**Send the binary.** For a `.bin`, give sde the machine (`-d`), the load address and, for a program that should
start once loaded, the run address; sde adds the header:

```sh
sde put -d pc1500 --start-address 40C5 --run-address 40C5 prog.bin     # header added, then sent
sde convert -d pc1600 --start-address C0C5 prog.bin                    # prog.pc1600.bin
sde convert -d pc1403 --start-address 8030 prog.bin                    # prog.tap
```

| `.machine` | sde makes | The machine loads it |
|---|---|---|
| `pc1403` | a `CSAVE M` tape, played through the audio output (`.tap` as a file) | `CLOAD M` |
| `pc1500`, `pc1500a` | a CE-158 file (`.ce158.bin`): name, load and run address | through the CE-158 |
| `pc1600`, `.cpu lh5801` or `lh5803` | a CE-158 file | on the PC-1600's PC-1500 side |
| `pc1600`, `.cpu z80` | a PC-1600 file (`.pc1600.bin`): load and run address of 24 bits, the bank in the top byte | over the serial port |

A PC-1600 address names its bank in the top byte: `--start-address 1C000` is bank 1, C000. Ports, emulators and
the other options: sde's [README](https://github.com/tinue/Sharp-Data-Exchange#readme).

### 5.4 Messages

Errors, warnings and notes go to stderr, one per place, as `file:line:col: kind: message`, then the line and a
caret under the place (§18). Errors do not stop the run: cuasm reports up to `--max-errors` of them, sorted by
their place in the source, and then writes nothing.

## 6 Disassembling: cuasm disasm

```text
cuasm disasm --cpu CPU IN.bin [--org A] [--from A] [--to B] [--names FILE]… [--data A-B]…
             [--json [--at A,B,…]] [-o OUT.asm]
```

`cuasm disasm` decodes a binary image from its first byte to its last, one instruction after the other (a *linear
sweep*), and writes cuasm source. **The guarantee:** the text assembles, under the same `.cpu`, to the same bytes.
Whatever would not (an unknown opcode, a duplicate encoding) is written as `.db` with the instruction in a comment.

| Option | Meaning |
|---|---|
| `--cpu CPU` | `sc61860`, `lh5801`, `lh5803`, `z80`, `z80u`, or `none` (every byte `.db`). Required. |
| `--org A` | The address of the image's first byte (default 0). |
| `--from A`, `--to B` | Only the addresses A to B, both included (default: the whole image). |
| `--names FILE` | Names for addresses, from a `.sym`, a `.dbg.json` or a cuasm source such as an `.inc`. Repeatable. |
| `--data A-B` | The bytes A to B (both included) are data: `.db` lines of 8 bytes. Repeatable. |
| `--json` | A JSON array instead of source, one object per instruction. |
| `--at A,B,…` | With `--json`: decode only at these addresses. Repeatable. |
| `-o FILE` | The output file (default: stdout). |

### 6.1 An example

This program, assembled with `--debug`:

```asm
        .cpu    z80
PUTCHAR = 0x0050
        .org    0x8000
START:  ld      hl, TEXT
.next:  ld      a, (hl)
        or      a
        ret     z
        call    PUTCHAR
        inc     hl
        jr      .next
TEXT:   .db     "HI", 0
```

```sh
cuasm --debug hello.asm                    # hello.bin, hello.dbg.json
cuasm disasm --cpu z80 --org 0x8000 --names hello.dbg.json --data 0x800C-0x800E hello.bin
```

```asm
; cuasm disasm --cpu z80 --org 0x8000 --names hello.dbg.json --data 0x800C-0x800E hello.bin
; Image: hello.bin  (15 bytes at 8000), MD5 4bfa02f44a2e704b1851ad2caca8ce0b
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

Each instruction line ends with its address and bytes as a comment. A name used outside the image (`PUTCHAR`) or
falling inside an instruction becomes a constant at the top; the others are `NAME:` lines. The local label
`.next` is not among the names (locals are left out), so its jump prints the address.

### 6.2 Names

`--names` reads:

- a **`.sym`** file: its names count as labels;
- a **`.dbg.json`**: labels and constants, without locals;
- a **cuasm source** (an `.inc` of the SDK, say): assembled for its labels and constants; it tells how each
  constant's value is written, which decides between names of the same value.

Names of words (jump and call targets, 16-bit immediates, addresses) and of Z80 ports are chosen differently when
a value has several:

| A word takes, in this order | A Z80 port takes, in this order |
|---|---|
| a label | a constant written as a byte (`0x15`) |
| a constant written as a word (`0x0015`) | a constant written without a width (decimal, an expression) |
| a constant written without a width | a constant written as a word |
| a constant written as a byte | never a label |

Among equals the first one read wins, in the order of the `--names` files. So with an include that has
`EXROMCAL = 0x0015` and `P_SERU = 0x15`, `call 0x0015` becomes `call EXROMCAL` and `out (0x15), a` becomes
`out (P_SERU), a`. A byte immediate is never named. Ports are named only from a source (a `.sym` and a
`.dbg.json` do not say how a value is written).

### 6.3 Data, ranges, JSON

A linear sweep cannot tell data from code: mark tables and texts with `--data A-B`. `--from`/`--to` decode a part
of the image; the bytes around it are left out, and names of addresses outside the part become constants.

`--json` writes one object per instruction, for tools:

```sh
cuasm disasm --cpu z80 --org 0x8000 --json --at 0x8006 hello.bin
```

```json
[
{"addr": 32774, "len": 3, "bytes": [205, 80, 0], "text": "call 0x0050", "mnem": "call",
 "ops": ["0x0050"], "flow": "call", "target": 80, "undoc": false, "data": false}
]
```

(One object per line; wrapped here.)

| Field | |
|---|---|
| `addr`, `len`, `bytes` | where, how long, the bytes (numbers) |
| `text` | the line as source, `mnem` and `ops` its parts |
| `flow` | how the instruction continues: `none` (the next one), `jump`, `cond_jump`, `call`, `cond_call`, `vector` (LH5801 `vej`/`vmj`), `return`, `cond_return`, `halt`, `indirect` (no static target: `jp (hl)`, `dtc`) |
| `target` | the static jump or call target (for `vector` the vector's address), or `null` |
| `undoc` | an undocumented instruction (it assembles under `z80u`, or is an LH5801 undocumented row) |
| `data` | written as `.db` (it would not reassemble as an instruction) |

How the decoder spells numbers and operands, and which byte sequences become `.db` on which CPU: *syntax §12*.

## 7 Converting: cuasm convert

```text
cuasm convert --from sc61|sdas|tasm|zasm IN.asm [-o OUT.asm]
```

`cuasm convert` rewrites a source written for another assembler in cuasm syntax, so that cuasm assembles it to the
same bytes. Each converter covers what real sources of its dialect use and **refuses the rest**, with a line and
column for each refused line, rather than guess; then nothing is written and the exit code is 1. Comments are kept
verbatim and in their column where the code still fits. The output goes to stdout without `-o`.

| `--from` | The assembler | Typical sources |
|---|---|---|
| `sc61` | sc61 (SC61860) | PC-1403 programs |
| `sdas` | sdaslh5801, of the sdcc/ASxxxx family | PC-1500 and the PC-1600's LH5803 |
| `tasm` | TASM 3.2 with its `-5801` table | Jeff Birt's CE-158 and PC-1500 sources |
| `zasm` | zasm 4 (Z80) | PC-1600 programs |

A zasm source:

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

```sh
cuasm convert --from zasm old.asm
```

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

What changed: `equ` became `=`, `0050H` became `0x0050`, labels got their colon, the first `org` brought
`.cpu z80` with it, `and a,a` became Zilog's `and a`, `defm` became `.db`.

**What each converter does, in short** (the full list is in each converter's source, `crates/cuasm/src/convert/`):

- **sc61:** a file with an `ORG` is a program and gets `.cpu sc61860`; one without is an include. sc61's own
  mnemonics become the Ref's (`case` → `dtc`, `set` → `ptc`, `read` → `ldpc`, …); `cpid`, which sc61 assembles to
  D6, becomes `tsid`, keeping the bytes. Operands are names, numbers (`$hex`, `&hex`, `&Bbin`) and characters
  joined by `+` and `-`, with `.H`/`.L` (high/low byte).
- **sdas:** `.area NAME (ABS)` gives `.cpu lh5801`; `.ascii`/`.asciz` and the like become `.db`; `.ds`/`.blkb`
  become `.org $ + n` (sdas leaves a gap where cuasm's `.ds` would write); `<x`/`>x` become `lo(x)`/`hi(x)`;
  `n$` local labels become `.Ln`; `.macro N, a, ?b` becomes a cuasm macro with a local `.b`. Refused: `.rept`,
  `.irp`, `.define`, `.incbin`, `.even`, `.radix`, …
- **tasm:** `#INCLUDE`, `#DEFINE` flags (they become `?=` constants that `-D` picks), `#IFDEF`; defines with a
  body become macros or are inlined, as TASM does; `a \ b` statements one per line; `.TEXT`, `.FILL`, `.MSFIRST`/
  `.LSFIRST`; TASM's `VEJ (C4)` becomes `vej 0xC4`. An expression that TASM groups left to right but C would not
  (`a + b * c`) is refused: add parentheses in the TASM source. TASM's `SCF` is refused.
- **zasm:** `equ`/`defl` become `=`, `#define NAME value` becomes `NAME ?= value` (so `-D` picks it);
  `defb`/`defm`/`defw`/`defs` become `.db`/`.dw`/`.ds`; `#target`/`#code` become `.cpu`/`.org`/`.bank` (a `#code`
  in each branch of an `#if` too); zasm's fill byte (0x00 under `#target bin|ram`) is written out; a far-call macro
  of the PC-1600 includes becomes a banked constant and its calls `farcall NAME` (§13). zasm's own operator
  precedence differs from C's: an ambiguous chain is refused.

**After converting**, make the source a cuasm source: add `.machine` (so cuasm writes the file the machine loads),
`.entry` where the program has a start, and replace the source's own addresses of ROM routines with the SDK
include's names.

The tasm and zasm converters may split a line into several, so line numbers can move; sc61 and sdas keep one line
out per line in.

---

# Part III — The language

One syntax serves every CPU: only the mnemonics and their operand forms differ (Part IV). The examples use
whichever CPU suits them.

## 8 Source lines

A line holds at most one statement, a comment, or nothing:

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

- A **label** ends in a colon. A mnemonic may therefore start in column 0, and indentation means nothing; the
  convention is mnemonics at a tab stop.
- A **comment** runs from `;` to the end of the line, except inside a string or character.
- A **constant** stands alone on its line: no label beside it.
- **Identifiers** are letters, digits and `_`, not starting with a digit, of any length, with at most one dot
  (`.loop`, `COPY.loop`: §9.2).
- **Case.** Mnemonics, registers, directives, `.bank` options and CPU and machine names may be written in any case
  (`LD A,1` is `ld a,1`); lower case is the convention. **Symbols and macro names are case-sensitive**: `Loop`
  and `loop` are two names.
- A register of the current CPU cannot be a symbol, in any case: under `.cpu z80`, neither `a` nor `A` can be a
  label.

*Syntax §1.*

## 9 Symbols

### 9.1 Labels and constants

A **label** is the address where it stands. A **constant** is a name for a value: `NAME = expression`. Both may be
used before they are defined (*forward references*), wherever their value is needed only in pass 2 (§16).

**A name is defined once.** A second label of the same name, or a label and a constant of the same name, is an
error; a constant may be defined again only with the same value (that lets an include be read twice). The message
points at the first definition too:

```text
err.asm:5:1: error: `START` is already defined
    5 | START:  ret
      | ^~~~~
err.asm:3:1: note: first defined here
    3 | START:  ld      a, COUNTER
      | ^~~~~
```

### 9.2 Local labels

A name starting with a dot is **local**: it belongs to the global label before it. `.loop` after `COPY:` is
`COPY.loop`; the same `.loop` after `FILL:` is another name, `FILL.loop`. From anywhere, the full name reaches it.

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

A local before the first global label is an error. A constant does not open a scope: `.x = 3` after `FILL:` is
`FILL.x`. Listings, `.sym` and debug info show full names. In a macro body, locals belong to each expansion (§15).
*Syntax §2.*

### 9.3 Constants with a default: `?=` and `-D`

`NAME ?= expression` is a constant whose value `-D NAME=value` on the command line replaces:

<!-- check: cpu sc61860 -->
```asm
BAUD    ?= 1200                 ; cuasm -D BAUD=2400 …
        .dw     BAUD
```

`-D` for a constant defined with `=` is an error; a `-D` that no `?=` and no condition uses is a warning
(`-D FOO: the source has no FOO ?= …`). `?=` takes no `@ bank`. `-D` also reaches `.if` and `.ifdef` without a
`?=` (§14).

## 10 Literals and expressions

### 10.1 Literals

| Form | Examples | |
|---|---|---|
| decimal | `23`, `1_000` | |
| hex | `0x7C01`, `0xFF` | the only hex form |
| binary | `0b1010_0101` | the only binary form |
| character | `'A'`, `'\n'`, `'\x1B'` | one byte, 0..255 |
| string | `"COUNT\0"` | only as a whole `.db` item |
| `$` | `$`, `$ + 3` | the address of the statement's start |

`_` may stand between two digits in every form. Escapes: `\\ \" \' \0 \n \r \t \xNN` (exactly two hex digits).
Characters and strings are printable ASCII; any other byte is written with an escape.

Other assemblers' forms are errors whose message names cuasm's: `$7C01`, `7C01H`, `%1010`, `&7C`, `<x`, `>x`,
`EQU`, `ORG`, `DB`, `defb`, `.ascii` (Appendix A). *Syntax §3.*

### 10.2 Operators and functions

Values are 64-bit signed integers. The operators are C's, with C's precedence, from high to low:

| | Operators | |
|---|---|---|
| 1 | `-x` `+x` `~x` `!x` | unary |
| 2 | `*` `/` `%` | division truncates toward zero |
| 3 | `+` `-` | |
| 4 | `<<` `>>` | count 0..63; `>>` keeps the sign |
| 5 | `<` `<=` `>` `>=` | 0 or 1 |
| 6 | `==` `!=` | 0 or 1 |
| 7 | `&` | |
| 8 | `^` | |
| 9 | `\|` | |
| 10 | `&&` | the right side only when the left is not 0 |
| 11 | `\|\|` | the right side only when the left is 0 |
| 12 | `c ? a : b` | |

| Function | Value |
|---|---|
| `lo(x)` | `x & 0xFF` |
| `hi(x)` | `(x >> 8) & 0xFF` |
| `bank(sym)` | the bank of a symbol (§13) |
| `hasbank(sym)` | 1 when the symbol has a bank, else 0 |
| `defined(NAME)` | 1 when NAME is defined above or given with `-D`; only in conditions (§14) |
| `machine(NAME)` | 1 when a `.machine` above names NAME; only in conditions (§11.2) |
| `mem(MODULE)`, `mem1(…)`, `mem2(…)` | 1 when the slot's directive above names MODULE; only in conditions (§11.2) |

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

### 10.3 No silent truncation

A value that does not fit its field is an error, never cut:

- a **byte** field (`.db` items, the `.ds` fill, byte operands) takes −128..255;
- a **word** field (`.dw` items, word operands) takes −32768..65535;
- fields a CPU encodes otherwise have their own range: relative jumps a distance, Z80 `(ix + d)` −128..127, a
  bit number 0..7, SC61860 `lp` 0..63, … (Part IV).

```text
count.asm:5:17: error: 300 (0x12C) does not fit in a byte operand (-128..255); write lo(x) or x & 0xFF to truncate
```

To cut on purpose, say so: `lo(x)`, `x & 0xFF`. Overflow of the 64-bit arithmetic and division by zero are
errors too. *Syntax §4.*

## 11 Directives

| Directive | | § |
|---|---|---|
| `.cpu NAME` | the CPU | 11.1 |
| `.machine NAME [, NAME…]` | the target machines, for the tools that load it | 11.2 |
| `.mem`, `.mem1`, `.mem2 MODULE [, …]` | the memory module a slot needs, for those tools | 11.2 |
| `.entry ADDR` | the run address, for sde | 11.3 |
| `.usage "TEXT"` | how to start the program, for tools | 11.4 |
| `.breakpoint ADDR [, ADDR…]` | where a debugger stops once, for the debugger | 11.4 |
| `.org ADDR` | the location counter | 11.5 |
| `.db`, `.byte` | bytes and strings | 11.6 |
| `.dw`, `.word` | words in the CPU's byte order | 11.6 |
| `.ds N [, fill]` | N bytes of fill | 11.6 |
| `.include "file"` | another source | 11.7 |
| `.incbin "file" [, offset [, len]]` | a file's bytes | 11.7 |
| `.assert expr [, "message"]` | an error when expr is 0 | 11.8 |
| `.case K, ADDR` | an SC61860 jump-table entry | 19 |
| `.bank`, `.phase`, `.dephase` | outputs and run addresses | 12 |
| `.if`, `.elif`, `.else`, `.endif`, `.ifdef`, `.ifndef` | conditional assembly | 14 |
| `.macro`, `.endm` | macros | 15 |
| `NAME = expr [@ bank]`, `NAME ?= expr` | constants | 9, 13 |

Not in the language: `.rept`, `.irp`, `.area`, `.globl`, relocation, `.end`, `.list`/`.nolist`, `.align`.
*Syntax §5.*

### 11.1 `.cpu`

`.cpu NAME` chooses the mnemonics, the registers and the byte order. It comes once, before the first byte;
`.org`, `.bank` and `.phase` may stand before it. `--cpu` on the command line stands in for it; when both are
given they must agree.

| `.cpu` | | Byte order |
|---|---|---|
| `sc61860` | SC61860 (PC-1403) | big-endian |
| `lh5801`, `lh5803` | LH5801 and LH5803, one instruction set (PC-1500, the PC-1600's second CPU) | big-endian |
| `z80` | Z80, the documented instructions in Zilog's spelling (PC-1600) | little-endian |
| `z80u` | Z80 with the undocumented instructions (`ld a, ixh`, `sll b`, …) | little-endian |
| `none` | no instructions: data only | little-endian |

### 11.2 `.machine` and `.mem`

`.machine` names the machines the program is for, each one model, in a list on one line or on several:

| `.machine` | `.cpu` |
|---|---|
| `pc1401`, `pc1402`, `pc1403`, `pc1403h`, `pc1421` | `sc61860` |
| `pc1500`, `pc1500a` | `lh5801` |
| `pc1600` | `z80`, `z80u`; `lh5801` or `lh5803` for its PC-1500 side (`lh5803`: the program needs the PC-1600) |

```asm
        .cpu     sc61860
        .machine pc1401, pc1402     ; the same code, at the same place, on both
        rtn
```

`.mem`, `.mem1` and `.mem2` name the memory module the program needs: `.mem` in the PC-1500's or PC-1500A's slot,
`.mem1` and `.mem2` in the PC-1600's slots. A module is written without its dash, in any case; several mean any
of them; no directive, no module needed.

| Directive | Modules |
|---|---|
| `.mem` | `ce151`, `ce155`, `ce161`, `ce1638`, `ce163f` |
| `.mem1` | the same and `ce1600m` |
| `.mem2` | `ce161`, `ce1638`, `ce163f`, `ce1600m`, `ce1601m`, `superramr4`, `cus256` (the 256K custom module) |

cuasm checks only that the names exist and go together, and writes the plain bytes as always. It passes them on:
sde reads `.machine` to choose the form the machine loads (§5.3); an emulator or a debugger may check its model and
modules against them. A condition can ask for them, so the program's place follows from the setting the source
names (§14):

```asm
        .cpu     lh5801
        .machine pc1500             ; or pc1500a
        .mem     ce161              ; leave out without a module
        .if      machine(pc1500a)
        .org     0x7C01
        .elif    mem(ce161)
        .org     0x00C5
        .else
        .org     0x40C5
        .endif
        rtn
```

The source's lines are the default. `--machine` and `--mem…` (§5) replace them for one build, so a preset or an
emulator assembles the same file for its own setting: `cuasm --machine pc1500a prog.asm` puts it at 0x7C01,
`cuasm --mem none prog.asm` at 0x40C5.

### 11.3 `.entry`

`.entry ADDR` is the address where the program starts, 0..0xFFFF, once. cuasm writes nothing for it: it is for
sde, which puts it into the header of a CE-158 or PC-1600 file as the run address, so the machine starts the
program after loading it; without `.entry` the header says *no auto-start*. A PC-1403 tape has no run address:
there sde shows `CALL &8030` instead. With several outputs, it belongs to the one that holds the address. A
warning without `.machine`.

### 11.4 `.usage` and `.breakpoint`

`.usage "TEXT"` is one line telling a person how to start the program once it is loaded; tools such as `sde` show
it after sending the file. No output file holds it. It may repeat: one line each, in order. In the text,
`{expr}` is a value in upper-case hex with at least 4 digits, `{expr:d}` one in decimal, `{{` and `}}` are braces:

```asm
        .cpu    sc61860
        .machine pc1403
        .org    0x8030
START:  rtn
        .usage  "X=[number of passes]: CALL &{START},X"     ; … CALL &8030,X
        .usage  "It needs {END - START:d} bytes."            ; … 1 bytes
END:
```

`.breakpoint ADDR [, ADDR…]` names addresses where a debugger stops, each once: Calc-U's debugger sets them when it
loads the program and removes each when it is hit. It may repeat; the debug info (`.dbg.json`) holds the addresses
in source order, with `bank()` of a symbol that has one. No output file holds them. A program without `.entry` is
not started by the debugger: it shows the `.usage` lines, the person starts it, and it stops at the breakpoint:

<!-- check: skip -->
```asm
        .usage  "X=[number of passes]: CALL &{START},X"
        .breakpoint START
```

### 11.5 `.org`

`.org ADDR` sets the location counter, 0..0xFFFF. Forward, it leaves a gap that the output's fill byte closes
(0xFF unless `fill=` says otherwise); backward, it may go into a gap, but never onto a byte already written.

<!-- check: cpu z80 -->
```asm
        .org    0x8000
        jp      MAIN
        .org    0x8010                  ; 8003..800F: the gap, 0xFF
MAIN:   ret
```

The value of `.org` must be known when the line is read: constants and labels defined above it (§16).

### 11.6 Data: `.db`, `.dw`, `.ds`

<!-- check: cpu z80 -->
```asm
        .db     1, 2, 0xFF, -1, 'A'     ; bytes: -128..255 each
        .db     "HELLO", 0              ; a string is a whole item
        .dw     0x1234, START           ; words, in the CPU's byte order (Z80: 34 12)
        .ds     16                      ; 16 bytes of the output's fill byte
        .ds     4, 0                    ; 4 zero bytes
START:  ret
```

`.byte` and `.word` are the same as `.db` and `.dw`. A string is a `.db` item on its own: `"A" + 1` and `.dw "AB"`
are errors. The bytes `.ds` writes count as written (a later `.org` cannot put other bytes there).

### 11.7 `.include` and `.incbin`

`.include "file"` reads another source in place of the line. It is looked for beside the including file, then in
the `-I` folders in order, then among the **built-in includes**: cuasm holds each machine's include file
(`PC1403.inc`; `PC1500.inc`, `PC1500-A01/-A03/-A04.inc`, `CE150.inc`, `CE158.inc`; `PC1600.inc`,
`PC1600-NEW/-OLD.inc`, `PC1600-LH5803.inc`, `PC1600-LH5803-NEW/-OLD.inc`), so a program that includes one assembles
wherever cuasm runs, in sde and in Calc-U too. A file of the same name beside the source or in a `-I` folder wins. A
built-in file is named `<cuasm>/PC1600.inc` in messages and the debug info. `cuasm include` lists them, `cuasm
include NAME` writes one to stdout, `cuasm include --export DIR` writes all as `DIR/MACHINE/include/NAME` (the SDK's
layout). Includes nest; a file included twice is read twice (its constants may repeat with
the same value, its macros with the same text); a file that includes itself is an error.

`.incbin "file" [, offset [, length]]` writes a file's bytes, all of them or a part:

<!-- check: skip -->
```asm
FONT:   .incbin "font.bin"              ; the whole file
        .incbin "rom.bin", 0x100, 0x40  ; 64 bytes from offset 0x100
```

### 11.8 `.assert`

`.assert expr [, "message"]` is an error when `expr` is 0, checked once every address is known (pass 2), so it
can test addresses:

<!-- check: cpu z80 -->
```asm
        .org    0x8000
CODE:   ret
        .assert $ <= 0x8100, "the code runs into the buffer at 8100"
```

## 12 Memory: outputs, banks and phases

### 12.1 The main output and `.org`

Everything goes to the **main output** unless a `.bank` says otherwise: `cuasm X.asm` writes `X.bin`. An output starts at its lowest written byte and ends after its highest; gaps between take the
fill byte, 0xFF. *Written* bytes are those of instructions, `.db`, `.dw`, `.ds`, `.incbin` and `.case`.

### 12.2 `.bank`: more outputs

```text
.bank NAME [, size=N] [, base=A] [, fill=B] [, number=K]
```

`.bank NAME` starts an output with its own address space, written to `X-NAME.bin` (or `-o NAME=file`). A later
`.bank NAME` continues it; the options, when repeated, must be the same.

| Option | |
|---|---|
| `base=A` | the output starts at A; the location counter of a new bank starts there (else at 0) |
| `size=N` | the output is exactly N bytes from its start: a ROM image. A byte below `base` or at `base + size` or beyond is an error |
| `fill=B` | the byte that fills gaps (default 0xFF) |
| `number=K` | the bank's number: `bank(label)` of its labels (§13), the bank sde loads a PC-1600 program into |

Two banks for the same address range, as on a machine that switches banks:

```asm
        .cpu    z80
        .bank   B1, base=0x4000, size=0x4000, number=1      ; X-B1.bin
ONE:    ret
        .bank   B2, base=0x4000, size=0x4000, number=2      ; X-B2.bin
TWO:    ret
```

### 12.3 `.phase`: code that runs elsewhere

`.phase RUN` … `.dephase` assembles code for the run address RUN while its bytes stay where they are, at the load
address: labels and `$` take the run address. The classic use is a routine kept in ROM and copied to RAM:

![load and run address of a phase](img/phase.svg)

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
        .phase  0xC000                  ; runs at C000, stored in the ROM
INRAM:  ld      a, 1
        jr      INRAM
        .dephase
RAMEND:
```

The listing shows both addresses, `load>run`:

```text
  Line  Addr       Bytes        Source
    11  801E                    RAMCODE:
    12  801E>C000                       .phase  0xC000                  ; runs at C000, stored in the ROM
    13  801E>C000  3E 01        INRAM:  ld      a, 1
    14  8020>C002  18 FC                jr      INRAM
    15  8022                            .dephase
    16  8022                    RAMEND:
```

Inside a phase, `.org`, `.bank` and another `.phase` are errors: a phase lies in one output and does not nest.

### 12.4 The edges

- `.org` may set any address 0..0xFFFF, also inside a bank; what must lie inside the output are the **bytes**. The
  error is reported at the statement that writes outside:

  ```text
  rom.asm:14:9: error: bytes at 0x8020 lie beyond the size of bank ROM (0x8000..0x8020)
  ```

- A backward `.org` may fill a gap, never overwrite a written byte.
- Values needed while the bytes are placed (`.org`, the `.ds` count, `.bank` options, `.phase`, `.incbin`'s offset
  and length) must come from constants and labels defined **above** the line (§16).

### 12.5 References between banks

An instruction that names a label of another output whose address range overlaps its own gets a warning: on the
machine, the other bank is probably not switched in at that moment.

```text
xb.asm:5:17: warning: bank B2 refers to B1:ONE directly, and the two banks share addresses; use the slot or stub
    5 | TWO:    call    ONE                     ; ONE is in another bank at the same addresses
      |                 ^~~
```

Only labels count; constants, data and `bank(…)` do not warn. The main output takes part as `main`.
`-Wno-cross-bank` turns the warning off. *Syntax §6.*

## 13 Banks of symbols

A symbol can carry a bank number. A constant gets one with `@`: `B3RDSK = 0x4008 @ 3`. A label has the
`number=` of its `.bank`. `bank(sym)` gives the number, `hasbank(sym)` whether there is one; `bank()` of a symbol
without one is an error. Listings show banked values as `3:4008`.

The PC-1600 calls a routine in another ROM bank through `rst 0x20`, followed by the bank and the address. The
SDK's `PC1600.inc` defines its banked routines this way and brings a macro for the call:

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

*Syntax §7.*

## 14 Conditional assembly

```text
        .if     EXPR            ; or .ifdef NAME, .ifndef NAME
        …
        .elif   EXPR            ; any number
        …
        .else                   ; at most one, last
        …
        .endif
```

<!-- check: cpu sc61860 -->
```asm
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

**Conditions are decided while the source is read**, before any address is known. A line in a branch not taken
does not exist for the rest of the assembler: no bytes, no symbols, no include, no macro, no message.

```mermaid
flowchart LR
    R["read the source<br/>decide .if"] --> P1["pass 1<br/>place every byte"] --> P2["pass 2<br/>write the bytes"]
    R -. "knows: numbers, constants above,<br/>-D names" .- R
```

So a condition may use numbers, constants defined **above** the line, `-D` names, and the operators and functions
of §10, `bank()` of a constant included. It may not use a label (its address is not known yet; test addresses
with `.assert`), `$`, or a name defined further down:

```text
error: `X` is not defined above this line; `.ifdef X` tests whether it is
```

`.ifdef NAME` / `.ifndef NAME` test whether NAME is a symbol defined above or a `-D` name; `defined(NAME)` is the
same as a value: `.if defined(A) && !defined(B)`. A condition line takes no label. Nesting has no limit; an `.if`
is closed in the same file (and the same macro body). Anything may be conditional, `.cpu`, `.include` and macro
definitions too.

In the listing, a skipped line shows `skip` and a condition its value:

```text
     4        =1                   .if MODEL == 1403
     5  8030  02 01                lia     1
     6                             .elif MODEL == 1401
     7  skip                       lia     2
```

*Syntax §10.*

## 15 Macros

```text
        .macro  NAME [param, …]
        …body…
        .endm

        NAME    [arg, …]
```

<!-- check: cpu z80 -->
```asm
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

**Expansion.** Each body line, with every parameter replaced by its argument, stands in place of the call. The
listing shows the expanded lines after the call, each marked `+`:

```text
    12  8000               START:  fill16  0xC000, 0x20
        8000  21 00 C0     + ld      hl, 0xC000
        8003  06 10        + ld      b, 16
        8005  36 20        + .loop:  ld      (hl), 0x20
        8007  23           + inc     hl
        8008  10 FB        + djnz    .loop
```

- **Replacement is text**, of whole names, outside strings and comments. Write `(n)` in the body where precedence
  matters: `.db (n) * 2`. Inside a `.usage` text the `{…}` values are replaced too.
- **Arguments** are split at commas outside `( )`, strings and characters, and trimmed; there must be one per
  parameter, none empty. A local `.x` passed as an argument arrives as the caller's `COPY.x`.
- **Locals in the body** (`.loop`) belong to each expansion: `fill16#1.loop`, `fill16#2.loop`, numbered in the
  order of assembly. Any other label in a body is an ordinary label: a second expansion defining it is an error.
- A label on the call line gets the expansion's address. Conditions in the body are decided at each expansion.
- A body may call other macros, up to 32 deep; recursion is an error. A macro exists from its definition on; it
  may be defined again only with the same text. Macro names are case-sensitive, may not be mnemonics or registers,
  and live apart from symbols.
- No nested definitions and no `.include` in a body.

**Errors in an expansion** are reported at the call, with a note per level pointing into the body:

```text
mac.asm:13:9: error: 768 (0x300) does not fit in a byte operand (-128..255); write lo(x) or x & 0xFF to truncate
   13 |         fill16  0xC010, 0x300
      |         ^~~~~~~~~~~~~~~~~~~~~
mac.asm:7:1: note: in macro `fill16`
    7 | .loop:  ld      (hl), value
      | ^~~~~~~~~~~~~~~~~~~~~~~~~~~
```

The debugger steps over a call as one line. *Syntax §11.*

## 16 How cuasm assembles

```mermaid
flowchart LR
    F["files<br/>.include, -I"] --> L["read and lex<br/>decide .if<br/>expand macros"]
    L --> P1["pass 1<br/>sizes and addresses:<br/>every label gets its value"]
    P1 --> P2["pass 2<br/>operands, .db/.dw,<br/>.assert, range checks"]
    P2 --> O["outputs<br/>.bin · .lst<br/>.sym · .dbg.json"]
```

1. **Reading.** The source and its includes are read line by line; conditions are decided and macros expanded
   on the way. A condition can only know what stands above it.
2. **Pass 1** places every statement: it needs each instruction's size and each `.org`, `.ds` count, `.bank`
   option and `.phase` address *now*, so those must come from names defined above. At its end every label has
   its address.
3. **Pass 2** computes operands and data, where forward references are fine, checks every range and every
   `.assert`, and writes the bytes.

Errors anywhere mean no file is written.

## 17 Output files

### 17.1 The listing, `X.lst` (`--list`)

A header, every source line with its line number, address and bytes (4 per row), then the symbols by name and by
value:

```text
cuasm 0.9.0   count.asm   cpu sc61860

  Line  Addr  Bytes        Source
     1                             .cpu    sc61860
     2  8030                       .org    0x8030
     3        =000A        COUNT   ?= 10                   ; -D COUNT=… replaces it
     4  8030  02 0A        START:  lia     COUNT
     5  8032  43           .loop:  deca
     6  8033  29 02                jrnz    .loop
     7  8035  37                   rtn

Symbols by name
  COUNT       000A  const  count.asm:3
  START       8030  label  count.asm:4
  START.loop  8032  local  count.asm:5
```

| In the address column | |
|---|---|
| `8030` | the statement's address |
| `=000A` | a constant's value (`3:4008` with a bank) |
| `801E>C000` | load and run address in a `.phase` |
| `skip` | a line in a branch not taken |

Included files are marked where they start and end (`; ---- PC1600.inc (included at line 4)` … `; ---- back in hello.asm`), banks where they start
(`; ==== bank ROM`), a condition's value shows as `=1`/`=0`, macro expansions follow their call with `+`.

### 17.2 The symbol table, `X.sym` (`--sym`)

`.SYMBOLS:`, then one line per label, local and constant whose value is 0..0xFFFF: the value in hex and the full
name, sorted by value. The format Calc-U reads; it has no banks.

```text
.SYMBOLS:
000A COUNT
8030 START
8032 START.loop
```

### 17.3 The debug info, `X.dbg.json` (`--debug`)

JSON in the format `calcu-asm-debug`, version 1, for debuggers: the sources (with MD5), the outputs and their
files, a line table from addresses to source lines, the phases and the symbols with kind, bank and place. Every
path in it is relative to the `.dbg.json` file. Calc-U's debugger reads it; its fields are specified in
*syntax §9*.

### 17.4 The plain file, `X.bin`

The output's bytes from its start to its end, gaps filled. No header: sde adds one when it sends the program
(§5.3).

## 18 Diagnostics

```text
file:line:col: error|warning|note: message
  line | the source line
       |        ^~~~ the place
```

- **Errors** stop the files from being written, not the run: cuasm reports up to `--max-errors` (100) of them, so
  one run shows them all.
- **Warnings** are printed and the files written.
- **Notes** follow an error or a warning: where a name was first defined, which macro an error lies in.
- They are sorted by their place in the source as assembled: an included file's lines stand where it is
  included.

Some messages and their fix:

| Message | Fix |
|---|---|
| ``undefined symbol `COUNTER` `` | a typo, or the include that defines it is missing (`-I`?) |
| ``… does not fit in a byte operand (-128..255)`` | the value is too large: `lo(x)` if you mean the low byte |
| ``the value of `Y` is needed in pass 1 but is defined later`` | an `.org`, `.ds` count, `.bank` option … uses a name defined further down: move the definition up |
| ``… is not defined above this line`` | a condition uses a name defined further down, or a label (§14) |
| ``bytes at 0x8020 lie beyond the size of bank ROM`` | the code grew past `size=` |
| ``hex is written 0x7C here (not `7CH`)`` (and the like) | another assembler's form: see Appendix A |

*Syntax §8.*

---

# Part IV — CPUs and machines

The instruction sets are not repeated here: each CPU's mnemonics come from its table in `tables/` (one row per
opcode) and are those of the manufacturer's or the reference documentation, in lower case. What follows is what
cuasm adds or settles: byte order, operand spellings, ranges, and short examples. Manuals for each instruction set
may follow.

| CPU | Machines | Include (Calc-U-SDK) | Load address of a program |
|---|---|---|---|
| SC61860 | PC-1403, PC-1403H | `machines/pc1403/include/PC1403.inc` | e.g. `0x8030`, kept free of BASIC |
| LH5801 | PC-1500, PC-1500A | `machines/pc1500/include/PC1500.inc` (and `CE150.inc`, `CE158.inc`) | e.g. `0x40C5` |
| LH5803 | the PC-1600's PC-1500 side | `machines/pc1600/include/PC1600-LH5803.inc` | |
| Z80 | PC-1600 | `machines/pc1600/include/PC1600.inc` | e.g. `0xC0C5` |

The SDK's `machines/<machine>/disasm/` holds the commented ROM sources, in cuasm syntax, with each routine's
interface: the place to look up what a ROM routine wants.

## 19 SC61860

`.cpu sc61860`. Big-endian words. The mnemonics are the PC-1403-Ref's (`lii`, `lia`, `lp`, `film`, `cal`, `jrnzp`,
…). The CPU has no register names in operands: its registers are internal RAM addresses, which `PC1403.inc`
names (`XREG`, …), so any name may be a symbol.

<!-- check: cpu sc61860 -->
```asm
        .org    0x8030
START:  lp      10              ; P = 10: internal RAM address
        lii     5
        lia     0x20
        film                    ; 6 bytes at P := A
        cal     0x1234          ; a 2-byte call, 0..0x1FFF
        call    0x4567
        jrz     START           ; the direction comes from the target: jrzm
        jrnzp   .fwd            ; or explicitly
.fwd:   lidp    0x7A00
        rtn
```

```text
     3  8030  8A           START:  lp      10              ; P = 10: internal RAM address
     7  8036  F2 34                cal     0x1234          ; a 2-byte call, 0..0x1FFF
     9  803B  39 0C                jrz     START           ; the direction comes from the target: jrzm
    10  803D  28 01                jrnzp   .fwd            ; or explicitly
```

- **Relative jumps** come in a forward (`…p`) and a backward (`…m`) form. `jr`, `jrnz`, `jrnc`, `jrz` and `jrc`
  without the letter choose it from the target. The distance is one byte.
- **Ranges:** `lp` 0..63 (folded into the opcode), `cal` 0..0x1FFF.
- **Jump tables:** `ptc K, ADDR` gives the number of entries and the default's address; `dtc` follows, then
  K `.case KEY, ADDR` lines (a byte and a big-endian word each) and the default as `.dw`. `.case` exists only
  under this CPU.

<!-- check: cpu sc61860 -->
```asm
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

- **One opcode per mnemonic.** Where the CPU runs a mnemonic from several opcodes (`nopw`, `nopt`, `liih`), cuasm
  writes the documented one; the others can only be written as `.db`.
- Machines: `.machine pc1401`, `pc1402`, `pc1403`, `pc1403h`, `pc1421`: sde sends the program as a `CSAVE M` tape (§5.3).

## 20 LH5801 and LH5803

`.cpu lh5801` (`lh5803` is the same instruction set). Big-endian words. The mnemonics are Sharp's (`lda`, `sta`,
`ldi`, `sjp`, `bch`, `vej`, …).

<!-- check: cpu lh5801 -->
```asm
        .org    0x40C5
START:  ldi     a, 0x41         ; a byte
        lda     (x)             ; memory at X
        sta     (0x7A00)        ; memory at an address
        sta     #(0xF00A)       ; ME1: the second address space
        lda     #(x)
        sjp     0xE33F          ; a call
        bch     .next           ; a branch: the direction comes from the target
.next:  vmj     0x54            ; a call through the vector at FF54
        vej     0xC0            ; a one-byte call through FFC0
        bzr     START           ; backwards
        rtn
```

```text
     5  40C8  AE 7A 00             sta     (0x7A00)        ; memory at an address
     6  40CB  FD AE F0 0A          sta     #(0xF00A)       ; ME1: the second address space
     9  40D4  8E 00                bch     .next           ; a branch: the direction comes from the target
    12  40D9  99 16                bzr     START           ; backwards
```

- **Registers:** `a`, `x`, `y`, `u`, `v`, `s`, `p` and the halves `xl`, `xh`, `yl`, `yh`, `ul`, `uh`, `vl`, `vh`;
  they cannot be symbols.
- **Memory:** `(x)` and `(0x7A00)` are memory (ME0); `#(x)` and `#(0xF00A)` the second address space, ME1, where
  the PC-1500 has its I/O. ME1 addresses are never printed by name in a disassembly.
- **Branches** (`bch`, `bzr`, `bzs`, …) are written without a direction: cuasm picks forward or backward from the
  target. The distance is one byte.
- **Vector calls:** `vej 0xC0` … `vej 0xFE` (even; the opcode is the vector itself, through FFC0 … FFFE;
  `0xF8` … `0xFE` are undocumented), `vmj N` and the conditional `vcr`, … through FFxx.
- Machines: `.machine pc1500`, `pc1500a` (`.cpu lh5801`) and `.machine pc1600` (`.cpu lh5803`): sde sends the program as a
  CE-158 file, whose header carries `.entry` (§5.3).

## 21 Z80

`.cpu z80` assembles the documented instructions in Zilog's spelling; `.cpu z80u` adds the undocumented ones.
Little-endian words.

<!-- check: cpu z80u -->
```asm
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

- **Spelling:** Zilog's, with a comma and a space: `ld a, (hl)`, `jr nz, .loop`, `ex de, hl`, `(ix + d)`.
  Conditions `nz z nc c po pe p m`.
- **Undocumented instructions** (`ixh`, `ixl`, `iyh`, `iyl`, `sll`, `in (c)`, `out (c), 0`, the DD CB register
  copies such as `rlc (ix + 2), b`) assemble under `z80u`; `.cpu z80` names them:

  ```text
  z.asm:12:9: error: `ld a, ixh` is undocumented; `.cpu z80u` assembles it
  ```

  `ixh`, `ixl`, `iyh`, `iyl` are registers under both, so they cannot be symbols.
- **One opcode per instruction.** Of an instruction the CPU runs from several opcodes (`neg` is ED 44 and ED 4C),
  only the documented one assembles.
- **Far calls:** the PC-1600's banked ROM routines are constants with a bank, called with `farcall` (§13).
- Machine: `.machine pc1600`: sde sends the program as a PC-1600 file, with a 24-bit load and run address; the
  load bank is the output's `number=` (§5.3).

---

# Appendices

## A Coming from another assembler

cuasm has one spelling for each thing, and an error that names it for the others'. `cuasm convert` (§7) does the
rewriting for sc61, sdas, TASM and zasm sources.

| Elsewhere | cuasm |
|---|---|
| `$7C01`, `7C01H`, `&7C01` | `0x7C01` |
| `%1010`, `1010B` | `0b1010` |
| `NAME EQU 5`, `NAME .equ 5` | `NAME = 5` |
| `ORG 0x8000`, `. = 0x8000` | `.org 0x8000` |
| `DB`, `DEFB`, `.BYTE`, `.FCB` | `.db` |
| `DW`, `DEFW`, `.WORD`, `.FDB` | `.dw` |
| `DS 10`, `DEFS 10`, `.BLKB 10` | `.ds 10` (writes fill bytes; to leave a gap, `.org $ + 10`) |
| `.ASCII "AB"`, `DEFM "AB"`, `.TEXT "AB"` | `.db "AB"` |
| `.ASCIZ "AB"` | `.db "AB", 0` |
| `<x`, `>x`, `x.L`, `x.H` | `lo(x)`, `hi(x)` |
| `.` or `*` for the current address | `$` |
| `label` in column 1 without a colon | `label:` |
| `#INCLUDE`, `INCLUDE` | `.include "file"` |
| `#IFDEF X` | `.ifdef X` |
| `MACRO` … `ENDM`, `#DEFINE F(a)` | `.macro F a` … `.endm` |
| `END` | (nothing: the source ends at its end) |

Not in cuasm: `.rept`/`.irp` (write the lines, or a macro per case), `.align` (`.org (($ + 15) / 16) * 16`),
`.area` and relocation (cuasm writes absolute code), `.list`/`.nolist`.

## B Glossary

| Term | |
|---|---|
| **bank** | an output of its own, started by `.bank`; also the number (`number=`) a machine switches it in by |
| **constant** | a name for a value: `NAME = expr` |
| **entry** | the run address of a program, `.entry` |
| **fill byte** | what fills the gaps of an output, 0xFF unless `fill=` |
| **label** | a name for the address where it stands: `NAME:` |
| **load address** | where the bytes are stored; in a `.phase` it differs from the run address |
| **loadable file** | a program in the form its machine loads (a tape, a CE-158 file, a PC-1600 file), made by sde (§5.3) |
| **local label** | `.name`, belonging to the global label before it |
| **ME0, ME1** | the LH5801's two address spaces: memory, and the I/O space written `#(…)` |
| **output** | a range of bytes written to one file: the main output and each bank |
| **pass 1, pass 2** | placing every byte, then computing them (§16) |
| **phase** | code assembled for another address than where it is stored (`.phase`) |
| **run address** | where code runs: its labels' values |
| **written byte** | a byte that a statement put there, as opposed to a gap |
