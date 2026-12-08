# Plan: one assembler for the Calc-U-SDK

*Draft for review, 2026-12-06; open questions answered the same day (§13). Plan only, no code written. The tool is
**`cuasm`**, in its own repository **`Calc-U-Asm`**.*

## 0. What the research found

These findings shape the plan. Paths are given so you can check them.

| Area | Finding |
|---|---|
| SC61860 corpus | **47 images in 13 machine folders** (PC-1403-ROM-Dev `disasm/tools/targets.py`), not 15: CPU ROMs 8 KB at 0000; BAS ROMs 16/32 KB; banked PC-1403/1425 (4 banks), PC-1360/1475 (8 banks), each bank its **own file** at `ORG $4000`. Syntax used: only `ORG`, `EQU` (5,292), `DB` (30,214 lines, hex only), `DL` (1,748), `DW` (244), labels ≤ 16 chars, `CASE1 k,ret`. No strings, expressions, includes, `IF` or macros. |
| sc61 | Two passes. Relative jumps: the **mnemonic names the direction** (`JRNZP`/`JRNZM`), never chosen by the tool. `JR`/`JP` and `CAL`/`CALL` are separate mnemonics; nothing is relaxed. Bug: `CPID` assembles to D6 (= TSID). Has `IF`, `INCLUDE`, `INCBIN`, `-D`-style `NAME=val`. |
| LH5801 corpus | 8 sources (A01/A03/A04, CE-150, CE-158 LOW/HIGH, LH5803 new/old), one `.area CODE (ABS)` + one `.org` each. `.db`/`.dw`/`.ascii`, `NAME = 0xNNNN`, `NAME = . - k`, `<SYM`/`>SYM` (426), `#(…)` ME1 forms (506), VEJ/VMJ/SJP inline parameters as `.db X-.-1` data lines (1,248). |
| sdas behaviour relied on | **sdas chooses the branch direction** (forward 8x / backward 9x opcode) from the sign of the displacement; 0 is forward. Big-endian words. Gaps between `.org`s are filled with FF (by `tools/check`). |
| Z80 corpus | 14 sources (PC-1600 new/old × P0-B0, P1-B0, P1-B3, P1-B3B, P2-B6; CE-1600P new/old × B4, B5), 16 KB each, one `org`, `end`. Only `org`, `equ`, `defb` (strings mixed with bytes), `defw`. `NNNNH` hex. No undocumented instructions. `jr`/`jp` written explicitly. |
| Hand-written code | 5 templates, about 40 user programs and fixtures. Needed: `include`, expressions, decimal, strings, several `.org`s with gaps, `ds`/`defs`, padding to a size (`#code ROM,4000H,4000H`). **Not needed:** `if`, macros, relocation. Two exceptions: memtest chooses its build by commenting lines in and out, and **the PC-1600 includes define about 2,500 far-call macros** (`rst 20H` / `defb bank` / `defw addr`), which AGENTS.md tells programs to use. |
| Debugger | The extension **parses nothing**. It runs the assembler as a POSIX-shell task, then passes `bin` and `listing` paths to the emulator over DAP. **The emulator (C++20) parses the listings** (`library/debugger/Listing.hpp`, `ZasmListing.cpp`, `SdasListing.cpp`, `Sc61Listing.cpp`) into `ListingLine{addr, bytes, file, line}` plus `symbols`. Banks are a qualifier on a listing binding, not part of the address. It already reads a plain `HHHH name` symbol file. `library/sessions/Json` gives it a JSON reader. |
| Loadable files | sharpdx (Sharp-Data-Exchange, crate `sharpdx` 0.4.2, public repo) builds them all from a headerless `.bin`: `header::build_header(BuildHeader{device, file_type: Machine, name, payload_len, start_addr, run_addr})` for the **CE-158** header (27 bytes, 16-bit addresses, name ≤ 16 chars) and the **PC-1600** serial header (16 bytes, **24-bit addresses, bank in the top byte**); `pc1403::machine_tape(payload, name, start, None)` for the PC-1403 **`CSAVE M` `.tap`** (name ≤ 7 chars, **no run address**). sde's names: `prog.ce158.bin`, `prog.pc1600.bin`, `prog.tap`; run address `0xFFFF` = no auto-start. Built with `--no-default-features` its only dependency is `anyhow`. Licence: GPL-3.0 from its next release (was Polyform Noncommercial up to 0.4.2), the same as cuasm. |
| Embedding | Calc-U already links a **Rust library through a C ABI**: `vendor/sharpdx` (cbindgen header, a C++ wrapper, prebuilt static libraries for macOS and for `wasm32-unknown-emscripten` used by the Web build; Linux and Windows fetched by SHA-256; "no file I/O, never panics across FFI"). The extension is plain CommonJS with no build step. Rust 1.99 is installed here. |

**Consequences.**

1. **Instruction sizes never depend on values.** No CPU in the corpus needs automatic short/long selection, so two passes are exact (§5).
2. **The corpora are generated.** The final conversion path is a second emitter in each generator, not a one-off text conversion (§8).
3. **The PC-1600 far calls were the one place where "no macros" bit**. Decided first: constants that carry a bank plus a built-in `farcall`; changed 2026-12-07: macros (§3.4) and one generic `farcall` macro in the include (§3.3).
4. **Rust is confirmed** (§10): the C-ABI and Emscripten-WASM route is already used by the emulators.
5. **Loadable files come from sharpdx** (§6.1): cuasm links the crate directly (it is Rust), so no header format is
   written twice.

---

## 1. Architecture

```
source text ──► lexer ──► parser ──► AST (statements with spans)
                                       │
                     pass 1: layout ───┤  sizes from the CPU table (operand *shape* only), addresses,
                                       │  symbol definitions, .org/.bank/.phase, includes expanded
                     pass 2: encode ───┤  evaluate expressions, CPU encoder + hooks, range checks
                                       ▼
                     Assembly { outputs, symbols, lines (source map), diagnostics }
                                       │
           ┌───────────────┬───────────┴──────────┬─────────────────┐
         .bin per output  listing (.lst)   debug info (.dbg.json)  symbols (.sym, Calc-U format)
```

**Shared core.** It holds the lexer, parser, expression evaluator, symbol table (scopes), directives, output segments, diagnostics, listing writer and JSON writer.

**CPU back-ends.** Each CPU implements one trait:

```rust
trait Cpu {
    fn name(&self) -> &'static str;
    fn word_order(&self) -> Endian;                  // SC61860 big, LH5801 big, Z80 little
    fn reserved(&self, ident: &str) -> bool;         // register names in operand position
    fn match_insn(&self, mnem: &str, ops: &[Operand]) -> Result<&InsnForm, MatchError>; // shape only → size
    fn encode(&self, form: &InsnForm, ops: &[Value], pc: u32, out: &mut Vec<u8>) -> Result<(), EncodeError>;
}
```

The generic part of `encode` walks the form's byte template. A template field names its kind: `imm8`, `imm16`, `rel8`, `lp6`, `cal13`, `vej` and so on. Kinds a table cannot express go to **per-CPU hooks**:

- **SC61860:** direction-free relative jumps pick the P/M opcode; `LP` folds n into 80+n with n < 64; `CAL` folds the address into E0+hi5 with a target < 2000H; the `case` table entry (below).
- **LH5801/LH5803:** the branch picks the forward or backward opcode from the sign of the displacement; `lop` is backward only; `vej` must be even, C0–F6, or the undocumented F8–FE (decided 2026-12-08: Jeff Birt's opcode tables, Calc-U-1600's core). The FD page and `#` ME1 forms are **only table rows** with a two-byte opcode `FD xx`; no hook is needed.
- **Z80:** the DD/FD/CB/ED prefixes are table bytes. The hook places the displacement in `DD CB d op` (before the opcode byte) and checks that `(ix+d)` fits in −128..127.

**Tables are data.** Each lives in the repo as one file per CPU (`tables/sc61860.toml`, `tables/lh5801.toml`, `tables/z80.toml`), and `build.rs` turns it into static Rust tables. Their provenance:

- **SC61860:** generated from PC-1403-Ref `CPU/data/sc61860-opcodes.csv`. That table lacks a direction column, the operands of `CASE1`/`CASE2`, and the bytes of the 16 rows marked `?`. These are added in the TOML with a note, and they go back to the Ref as facts with a status.
- **LH5801:** exported from the `PRI`/`FD` dictionaries of `romdis/lh5801.py`, which were checked against all 7,561 instructions of the A04 listing. `lh5803` is an **alias** of `lh5801` (decided): it uses the same table, and the name goes into the debug info for the emulator's CPU binding. If the Ref ever documents a difference, the table gets a variant then.
- **Z80:** no data table exists anywhere (`build.py` uses z80dasm; Calc-U decodes algorithmically). It is written fresh from the Zilog manual. The documented set comes first; undocumented forms (`ixh`, `sll`, …) come behind `.cpu z80u`, because the corpus uses none.

A test reads the Ref CSV and the `lh5801.py` table, when the sibling repos are present, and fails on any drift.

---

## 2. Syntax specification

One syntax for all CPUs; only mnemonics and operand forms differ.

### 2.1 Lines

```
[label:] [mnemonic operands | .directive args] [; comment]
NAME = expression                      [; comment]
```

- **Labels end in a colon.** That makes indentation meaningless: a mnemonic may start in column 0. A label may stand alone on its line.
- **Constants are `NAME = expr`**, without a colon. A constant cannot be reassigned. Defining it twice with the *same* value is allowed (an include read twice); with a different value it is an error.
- **Comments** start with `;` and run to the end of the line. No block comments.
- **Case.** Mnemonics, register names and directives are case-insensitive. Symbols are **case-sensitive** (as in sc61 and sdas). Generated sources and templates write mnemonics, registers and directives in **lower case** for every CPU (decided); symbols keep their case.
- **Identifiers** are `[A-Za-z_][A-Za-z0-9_]*`, with **no length limit**. An identifier that is a register name of the current CPU is an error where a symbol is defined.

### 2.2 Local labels

A name starting with `.` is local to the last global label before it:

```
COPY:   ...
.loop:  ...
        jrnzm .loop        ; COPY.loop
FILL:   ...
.loop:  ...                ; FILL.loop, a different label
```

From outside, the full name `COPY.loop` reaches it. The listing, symbols and debug info use the full name.

### 2.3 Literals

| Form | Example | Note |
|---|---|---|
| decimal | `23`, `1_000` | `_` separator allowed in all forms |
| hex | `0x7C01` | the only hex form |
| binary | `0b1010_0101` | the only binary form |
| char | `'A'`, `'\n'`, `'\x1B'` | the value of the byte |
| string | `"COUNT\0"` | only in `.db`; escapes `\\ \" \' \0 \n \r \t \xNN` |

**One literal form per base** (decided). `$7C01` and `%1010` are **not** accepted, and neither are `NNNNH` (zasm) and `&` hex (sc61). The converters rewrite all of them. The lexer never has to decide by position.

**Current address: `$`**, always and only (`$-TEXT`, `$+3`), as in zasm. sdas `.` becomes `$`.

### 2.4 Expressions

The arithmetic is 64-bit signed. Precedence follows C, from high to low:

1. Unary `-`, `+`, `~`, `!`
2. `*`, `/`, `%`
3. `+`, `-`
4. `<<`, `>>`
5. `<`, `<=`, `>`, `>=`
6. `==`, `!=`
7. `&`
8. `^`
9. `|`
10. `&&`
11. `||`
12. `?:`

Parentheses group. Functions:

- `lo(x)` and `hi(x)`, which replace sdas `<x` and `>x`.
- `bank(sym)`, the bank of a label or banked constant (§3.3).

**No silent truncation.** A byte field takes −128..255 and a word field −32768..65535; anything else is an error that names both the value and the field. Truncation must be written out: `lo(x)` or `x & 0xFF`. Division by zero is an error.

### 2.5 Examples per CPU

**SC61860 (PC-1403H template)**

```asm
        .cpu     sc61860
        .include "PC1403.inc"

        .org     0x8030
START:  lp       XREG              ; the text buffer: 24 spaces
        lii      23
        lia      ' '
        film
        lidp     TEXT
        lp       XREG
        lii      TEXT_LEN - 1
        mvwd
COUNT:  call     PROMPT_LCD
        call     WAIT_KEY_DISP
        lp       XREG + 23
        ldm
        inca
        exam
        cpia     '9' + 1
        jrcm     COUNT             ; Sharp's form, direction stated
        rtn

TEXT:   .db      "COUNT"
TEXT_LEN = $ - TEXT

; ROM style: jump tables (sc61 CASE1 / CASE2 / DL / DW)
        ptc      6, AFTER          ; = CASE1 6,AFTER
        dtc                        ; = CASE2
        .case    0x41, L1234       ; = DL $41,L1234: one table entry, byte + word
        .dw      L4A35             ; default
```

- **Mnemonics are the Ref CSV's names only** (decided): `data` (sc61 `MVWP`), `ptc`/`dtc` (sc61 `CASE1`/`CASE2`), `cpid` = D7 (sc61's D6 is its bug). There are no sc61 aliases; the converter rewrites them. Every opcode the CSV documents becomes a real instruction. The generator no longer writes `DB $xx` for opcodes sc61 lacked; only the 16 rows the CSV marks `?` stay `.db`.
- **`.case`** is the one SC61860-only directive. It writes a jump-table entry, a byte and then a big-endian word, and it replaces sc61's `DL`. It is a directive, not a mnemonic, so it does not compete with the CSV's names.

- **Relative jumps** come in two forms. Sharp's explicit form `jrnzp` / `jrnzm` is what the ROM sources use, and it reassembles exactly. The direction-free form `jrnz`, `jrz`, `jrc`, `jrnc`, `jr` picks P or M from the target. The size is the same either way, so the choice costs no pass.
- **Calls.** `cal` stays the short call and `call` the long one, as in the CPU (§5).

**LH5801 / LH5803**

```asm
        .cpu     lh5801
        .include "PC1500.inc"

        .org     0x8800
KW_TAB: .dw      0, 0
        .db      "RENUM"
ENTRY:  ldi      xh, hi(R_GROW)
        ldi      xl, lo(R_GROW)
        lda      (x)
        and      #(0x7800)         ; ME1: FD-page form
        ani      #(L), 0x0F
        lop      ul, ENTRY
        bch      DONE              ; forward/backward opcode chosen
        vej      0xC2              ; inline parameters follow as data
        .db      0x3D
        .db      BCMD_LET_7 - $ - 1
DONE:   rtn
OLDNAME = $ - 3                    ; sdas "= . - 3"
```

**Z80 (PC-1600)**

```asm
        .cpu     z80
        .machine pc1600
        .include "PC1600.inc"      ; B3RDSK = 0x4008 @ 3, and the farcall macro

        .org     0xC0C5
START:  farcall  B3RDSK            ; = rst 0x20 / .db 3 / .dw 0x4008
        ld       hl, MSG
        ld       a, (ix + 0x12)
        ex       af, af'
.wait:  in       a, (0x40)
        bit      7, a
        jr       nz, .wait
        rst      0x18              ; BANKJP
        .dw      K_PRINT_T
        ret
MSG:    .db      "Hello\r", 0
```

---

## 3. Directives

### 3.1 The minimal set

| Directive | Meaning | Why it is needed |
|---|---|---|
| `.cpu NAME` | `sc61860`, `lh5801`, `lh5803` (alias), `z80` (`z80u` later). Once, before the first instruction; the CLI's `--cpu` can stand in. | one syntax, several CPUs |
| `.machine NAME` | The target machine: `pc1403` (with `sc61860`), `pc1500` (with `lh5801`), `pc1600` (with `z80`, or with `lh5803` for the PC-1600's PC-1500 side). It chooses the loadable file format (§6.1). (Until 2026-12-07 it also switched on a built-in `farcall`; that is now a macro in `PC1600.inc`, §3.3.) | loadable files (§6.1) |
| `.entry EXPR` | The auto-start address written into the CE-158 or PC-1600 header. Without it: no auto-start (`0xFFFF`). An error under `pc1403`, whose tape has no run address. | loadable files (§6.1) |
| `.case K, ADDR` | SC61860 only: one jump-table entry (byte K, big-endian word ADDR) | sc61 `DL` |
| `.org ADDR` | Sets the location counter **and** the place in the current output. Moving forward leaves a gap that the output's fill byte fills; moving backward into bytes already written is an error. | every source |
| `.bank NAME [, size=N] [, fill=B]` | Starts (or returns to) an output with its own address space (§4) | banked ROMs, bus ROMs with padding |
| `.phase ADDR` / `.dephase` | Code assembled for run address ADDR while its bytes continue at the current load position (§4) | routines copied to RAM |
| `.include "file"` | Text include, nested, cycle-checked, resolved through the resolver | every SDK program |
| `.incbin "file" [, offset [, len]]` | Raw bytes | sc61 has it; fonts and tables. Can be dropped |
| `.db` (alias `.byte`) | Bytes, chars, strings | |
| `.dw` (alias `.word`) | 16-bit words in the **CPU's byte order** | |
| `.ds N [, fill]` | Reserves N bytes and fills them | `defs`, `.ds` |
| `NAME = expr` | Constant (not a directive word) | `EQU`, `.equ`, `=` |
| `NAME ?= expr` | A constant with a default that the CLI's `-D NAME=v` overrides | replaces memtest's commented-out lines and sc61's command-line `NAME=val`, without `if` |
| `.assert expr [, "message"]` | An error when expr is 0, checked in pass 2 | "fits below 0x8000", "table has 26 entries"; replaces most uses of `if` |

**Added 2026-12-07:** conditional assembly and macros (§3.2, §3.4), in M1b.

**Not included:** `.area`, `.globl`, relocation, `.end` (ignored by the converters), `.list`/`.nolist`, `.align` (add it when a source needs it).

### 3.2 Conditional assembly

**First answer (2026-12-06): not needed**, since no corpus source used it: memtest's variants became `?=` and `-D`,
build checks `.assert`.

**Changed 2026-12-07: added, in M1b.** Real sources need it: Jeff Birt's TASM sources build every variant from one
file, the CE-158 ROM (github.com/Jeff-Birt/Sharp_CE-158: about 100 `#IFDEF`/`#ELSE`/`#ENDIF` lines per bank choose
`BUGFIX`, `CE158V2`, `ENBPD`, `CE158_48` …) and the PC-1500 ROM (A01–A04 from one source). With conditions in cuasm,
the converters keep every variant and `-D` picks one.

Scope (the exact syntax: `docs/syntax.md` §10, specified and approved 2026-12-07; labels and `$` are refused in a
condition, `-D` reaches conditions without `?=`, `-D NAME` is `NAME=1`):

- `.if EXPR`, `.elif EXPR`, `.else`, `.endif`, and `.ifdef NAME` / `.ifndef NAME`; nested.
- Evaluated while the source is read (the loader), as TASM's and zasm's preprocessors do: a condition may only use
  names defined above it or given with `-D`; a forward reference is an error. The two passes stay as they are.
- Skipped lines give no bytes and no symbols; the listing marks them; `.dbg.json` maps nothing to them.
- `?=`, `-D` and `.assert` stay.

### 3.3 Banked constants and far calls (decided)

A constant can carry a bank: `B3RDSK = 0x4008 @ 3`. `bank(B3RDSK)` is then 3, and debug info and listings show `3:4008`. Labels get the bank of their `.bank` automatically. This is the sharp skill's rule "every symbol has a bank".

For the PC-1600, `export-inc-pc1600.py` writes the roughly 2,500 far-call macros of `PC1600*.inc` as banked
constants, and the include defines **one generic macro** (decided 2026-12-07, replacing the built-in pseudo-instruction):

```asm
        .macro  farcall target
        .assert hasbank(target), "farcall needs a constant with a bank: use call"
        rst     0x20
        .db     hasbank(target) ? bank(target) : 0      ; one error, not two
        .dw     target
        .endm
```

A program calls `farcall B3RDSK`. AGENTS.md keeps "use the include's `farcall`", now one macro instead of one per
routine. A constant without a bank is an error with that message, at the call line (M1b spec: `hasbank()` is 0 for
a symbol without a bank, where `bank()` fails).

### 3.4 Macros (added 2026-12-07, M1b)

Needed for the same TASM sources (`#define ABRF(n8) .BYTE n8 - $ - 1`, calls continued over lines with `\`) and
for `farcall`. Scope (the exact syntax: `docs/syntax.md` §11, approved 2026-12-07; `.macro NAME p1, p2`, `.x` in
a body is local to the expansion, full name `NAME#N.x`):

- `.macro NAME [params]` … `.endm`, called like an instruction: `NAME args`. Arguments are substituted as text.
- Defined before use; expanded by the loader; nested calls up to a fixed depth; recursion is an error.
- Labels local to one expansion, so a macro can be used twice.
- Diagnostics inside an expansion point at the call line, with a note naming the macro's line.
- Listing: the expansion's lines under the call. `.dbg.json`: an expansion's bytes map to the call line, so the
  debugger steps over a macro like one instruction.
- A macro name may not be a mnemonic or directive of the current CPU.

---

## 4. Banked output, org and phase

**One source, one or more outputs.**

- Without `.bank`, everything goes to one output named after the source. `cuasm X.asm` writes `X.bin`.
- `.bank B08` starts an output of its own with its own address space. A second `.bank B08` continues it.
- The CLI writes `X-B08.bin`, or `-o` names the files per bank: `-o B08=PC1403-BANK08.bin`.
- **Image start** is the lowest address written, or `base=` on `.bank`. **Size** is up to the highest byte written, or `size=`, which pads with the fill byte and makes overflow an error.
- The fill byte defaults to FF.

Two examples:

- A PC-1403 program for the internal ROM plus a bank: two `.bank`s, both with `.org 0x4000` where needed.
- The pc1600-bus-rom template: `.bank ROM, size=0x4000` replaces zasm's `#code ROM,4000H,4000H`.

**The corpus keeps one file per bank.** That is how the generators work, and every file is checked against its dump on its own. Multi-bank sources are for programs.

**Cross-bank references.** Every label belongs to a bank. Code that names a label of *another* bank whose address range overlaps its own gets a **warning** ("Bank B09 calls B08:PROMPT_LCD directly; use the slot or stub"). This is the skill's banked-ROM rule turned into a check. `bank(x)` and data (`.dw`) do not warn. **Decided:** a warning, on by default, switched off with `-Wno-cross-bank`.

**`org` vs. `phase`.**

- `.org` moves where the bytes go *and* the address they are assembled for. Load address equals run address.
- `.phase RUN` … `.dephase` keeps writing bytes where they are, but `$` and the labels use RUN. Example: a bus ROM at 0x8800 carries a routine that it copies to RAM at 0x7B00.
- In the listing a phased line shows both addresses (`8854>7B00`). In debug info a line has `load` and `run`, and the debugger maps the PC by `run`, with the qualifier `phase`.

**Code assembled for an address other than where it is loaded.** A `.bin` has no address of its own. Debug info records each output's start address, so the extension and the presets no longer read it out of an `.ihx` (today's `head -1 X.ihx | cut -c4-7`).

---

## 5. Passes and forward references

- **Sizes depend on the operand *shape*, never on a value.** The shape is the mnemonic, the registers, whether there is `(…)`, `#(…)` or `(ix+…)`. This holds for every CPU here:
  - SC61860: `jr`, `jp`, `cal` and `call` are distinct mnemonics; the direction does not change the size.
  - LH5801: the direction is a different opcode of the same length; there is no zero-page form.
  - Z80: `jr` and `jp` are written by the programmer.

  So **pass 1** fixes every address. **Pass 2** evaluates and encodes. There is no iteration and no relaxation.
- **Short vs. long is left to the programmer.** It changes timing and byte layout, and the corpora must keep their bytes. The tool helps with notes:
  - "`call PROMPT_LCD` could be `cal` (saves 1 byte)" (SC61860, target < 2000H).
  - "`jp` could be `jr`" (Z80).
  - "`jrnzp` target out of range (+300): use `jp`" as an error.

  The notes are off by default (`-W size`).
- **Values needed in pass 1** (`.org`, `.ds` count, `.bank size`, `.phase`) must come from constants already defined or from labels behind the current point. Otherwise the error is "value of X needed in pass 1 is defined later (line N)".
- **Direction-free relative jumps** (SC61860 `jrnz`, LH5801 `bch`) are decided in pass 2. A displacement of 0 is forward, as sdas does. SC61860 accepts 1..256 forward and 0..255 backward, the ranges sc61 checks.

---

## 6. Output formats

| File | When | Content |
|---|---|---|
| `X.bin` (per bank) | always without `.machine`; with it, `--raw` | bytes from the image start, gaps filled |
| `X.tap`, `X.ce158.bin`, `X.pc1600.bin` | default with `.machine` (§6.1) | the loadable file: header (and checksums) + the bytes |
| `X.dbg.json` | `--debug` (the extension always passes it) | machine-readable, below |
| `X.lst` | `--list` | readable listing, below |
| `X.sym` | `--sym` | `HHHH name` per line, the format Calc-U already reads (`.SYMBOLS:`), for ROM symbol sets |

**Debug info (`.dbg.json`)**, compact enough for 16 KB ROMs (about 10k lines):

```json
{
  "format": "calcu-asm-debug", "version": 1,
  "tool": "cuasm 0.1.0", "cpu": "sc61860",
  "sources": [ {"id": 0, "path": "COUNT.asm", "md5": "…"}, {"id": 1, "path": "PC1403.inc", "md5": "…"} ],
  "outputs": [ {"bank": null, "file": "COUNT.bin", "start": 32816, "size": 52, "md5": "…"} ],
  "lines":   [ [0, 32816, 1, 0, 18, 9] ],
  "lines_fields": ["output", "run_addr", "len", "source", "line", "col"],
  "phases":  [ {"output": 0, "load": 34900, "run": 31488, "size": 40} ],
  "symbols": [ {"name": "START", "value": 32816, "bank": null, "kind": "label", "source": 0, "line": 18},
               {"name": "COPY.loop", "value": 32840, "kind": "local", "source": 0, "line": 30},
               {"name": "PROMPT_LCD", "value": 7512, "kind": "const", "source": 1, "line": 211} ]
}
```

- Lines carry **file and line directly**. The emulator's `SourceWalker`, which today finds lines by matching normalized text, is not needed for this format.
- Bytes are not repeated per line. The emulator checks them against memory using `outputs[].md5` and the `.bin`, or the extension passes the `.bin` as today.

**Listing (`X.lst`)**, for people. Fixed columns, one block per bank, includes marked, symbols at the end sorted by name and by address:

```
cuasm 0.1.0   COUNT.asm   cpu sc61860   bank -   2026-12-06
  Line  Addr  Bytes        Source
    18  8030  92           START:  lp       XREG
    19  8031  00 17                lii      23
    32  8048  29 0F                jrcm     COUNT
                           ; ---- PC1403.inc (included at line 13)
Symbols (by name)
  COUNT          8039   COUNT.asm:24
```

Phased lines show `load>run`, and a byte run longer than 4 bytes continues on the next line.

**Diagnostics.** Each has the form `file:line:col: error|warning|note: message`, with a source excerpt and a caret, and optional notes ("first defined here").

- The output is GCC-like, so VS Code needs **one** problem matcher instead of three.
- Exit code 1 on any error. That replaces grepping sc61's output for "NO ERRORS FOUND".
- Errors do not stop at the first one; up to 100 are reported.

### 6.1 Loadable files (requested 2026-12-06)

A `.bin` cannot be loaded into a machine as it is: the machine needs to know the load address, the length and the
name. cuasm already knows them (the output's start from `.org`, its size, the source's name), so it writes the file
the machine loads, wrapped by **sharpdx**:

| `.machine` | File | sharpdx call | Header fields from |
|---|---|---|---|
| `pc1500` | `X.ce158.bin`: CE-158 header + bytes | `header::build_header`, `Device::Pc1500`, `FileType::Machine` | start = output start; run = `.entry` or `0xFFFF`; name |
| `pc1600`, `.cpu z80` | `X.pc1600.bin`: PC-1600 serial header + bytes | same, `Device::Pc1600` | start and run are **24-bit**: the bank number (`.bank …, number=`, or `bank()` of the `.entry` symbol) in the top byte |
| `pc1600`, `.cpu lh5803` | `X.ce158.bin`: the LH5803 side runs PC-1500 code and loads it through the CE-158, so it gets the CE-158 header (decided) | as `pc1500` | as `pc1500` |
| `pc1403` | `X.tap`: `CSAVE M` tape image, header and checksums | `pc1403::machine_tape` | start = output start; no run address; name |

- **For the CLI they are the default output.** With a `.machine`, `cuasm X.asm` writes the loadable file of each
  output; `--raw` (or `-f bin`) writes the plain `.bin` as today, and `-f bin,load` both. Without `.machine` there is
  nothing to wrap, so the `.bin` stays the default.
- **The name** in the header is `--name`, else the source's stem, upper case. sharpdx cuts it to the format's length
  (CE-158 16, tape 7 characters); cuasm warns when it cuts.
- **Checks** come from sharpdx and become cuasm errors with the source position of `.org`/`.entry`: a PC-1403 file
  past FFFF, a run address on a tape, a payload too long for the header's length field.
- **ROM images are not loadable files** (decided). Code that sde never loads, such as a ROM extension, the bus-ROM
  templates or the corpus, is an image for an EPROM or an emulator: an output with `size=` stays a raw `.bin`,
  unless `-f load` asks otherwise.
- **Debug info.** `outputs[]` gains `"loadable": {"file", "format", "header_len"}` beside the raw `file`. The
  extension keeps passing the raw `.bin` to the emulator (it still writes one with `--debug`), until Calc-U's DAP
  loads a loadable file directly (Calc-U links sharpdx already and can strip the header; `docs/DAP.md` first).
- **Where it lives.** The library gets `Assembly::loadable(output, name: Option<&str>) -> Result<Loadable { bytes,
  extension }, Diagnostic>` (the Diagnostic at `Output::origin`, the output's `.org` or the macro call holding it)
  behind a Cargo feature `loadable` (default on), so the CLI, the WASM build and sharpdx's C ABI (M5) all have
  it. sde links it too (M7): `sde convert/put x.asm` call `Assembly::loadable`, so they write the same bytes as
  `cuasm -f load`, with no second assembler or header writer. The dependency is
  `sharpdx = { git = "…/Sharp-Data-Exchange", tag = <its first GPL-3.0 release>, default-features = false }`,
  pinned like every other upstream. It adds `anyhow` and nothing else.
- **One machine registry** (`machine.rs`, since 0.2.0): each `.machine` is one row with its CPU, the milestone that
  brings it, its loadable file's extension and its builder in `loadable.rs`. The `.machine` checks, `loadable` and
  the CLI help read it, so M2 and M3 each fill in a builder (pc1500 and pc1600 have rows without one).
- **Proof.** A round trip in cuasm's tests: `header::find` (CE-158, PC-1600) and the tape reader (`.tap`) give back
  the payload, start and run of each test source. Then once per format on a real machine or in Calc-U: the
  template's loadable file loads and runs (`LOAD M`/`CLOAD M` and `CALL`).
- **Licence: settled** (2026-12-06). sharpdx moves to GPL-3.0 with its next release; cuasm pins that release or a
  later one, never 0.4.2 (Polyform Noncommercial).

### 6.2 In memory, and edit and continue (decided 2026-12-06)

The extension assembles through the library in WebAssembly (§7, §9), not through the `cuasm` program. Nothing is
written to disk on that path:

- **Sources come from the editor.** The extension's resolver hands the library the text of open editors, saved or
  not, and reads the disk only for files no editor holds. The result (bytes, symbols, line map, diagnostics) stays
  in memory as data.
- **Diagnostics while typing.** The extension re-assembles shortly after each edit (debounced, about 200 ms) and
  shows the errors in place. Templates and programs take milliseconds; a 16 KB ROM source well under a second.
- **Load without files.** A debug session gets the program as data over DAP: the launch configuration's (and
  `<p>/load`'s) `program.debugInfo`, the `calcu-asm-debug` record as JSON with each output's bytes in `data`, which
  the emulator writes into memory, replacing its line map and symbols. Defined in Calc-U's `docs/DAP.md` first, as the
  SDK's rule requires. Loadable files (§6.1) are for sde and real machines; this path does not need them.

**Edit and continue.** With a session running, the edited program goes into the calculator at once (on save by
default; setting `liveApply: onSave | onEdit | manual`). Stopped at a breakpoint, it goes in **in place**:

1. The request is `<p>/apply` (Calc-U `docs/DAP.md`, *Edit and continue*). The emulator maps the PC to its source
   line through the *old* line map (file, line, offset into the line's bytes), through the client's line edits since
   the last load (`changes`) to the new line, then to that line's address through the *new* map, and moves the PC
   there. Breakpoints are bound again
   by line.
2. It refuses, keeping the old code, when the PC's line is gone or the instruction under the PC changed, and says why.
3. **What cannot move:** return addresses on the stack and addresses stored in RAM (vectors, hooks, pointers) are not
   rewritten. An edit that changes bytes but no label's address is always safe. When labels move, the emulator
   lists the first moved label ("Labels moved by +2 from COUNT (main.asm:24) on: return addresses on the stack and
   addresses kept in RAM may be stale.") and applies or refuses per setting. The emulator compares the old and the
   new record's labels itself (decided 2026-12-07; no `Assembly::moved_symbols`).
4. Only outputs that land in RAM are written; an output over ROM (a ROM extension, a bus ROM) is refused.

---

## 7. Library API (Rust sketch)

```rust
pub struct Options {
    pub cpu: Option<Cpu>,                 // else .cpu in the source
    pub defines: Vec<(String, i64)>,      // -D, for ?= constants
    pub max_errors: usize,
    pub warnings: WarningSet,             // size hints, cross-bank, …
}

/// The virtual file system: the library itself never touches the disk.
pub trait Resolver {
    /// `from` is the including file (None for the main source).
    fn load(&mut self, from: Option<&SourceId>, path: &str) -> Result<SourceText, String>;
    fn load_binary(&mut self, from: Option<&SourceId>, path: &str) -> Result<Vec<u8>, String>;
}

pub fn assemble(main: &str, resolver: &mut dyn Resolver, opts: &Options) -> Assembly;

pub struct Assembly {
    pub outputs: Vec<Output>,             // { bank: Option<String>, start: u32, bytes: Vec<u8>, fill: u8, origin: Option<Span> }
    pub symbols: Vec<Symbol>,             // { name, value: i64, bank, kind, defined_at: Span }
    pub lines: Vec<LineRecord>,           // { output, load: u32, run: u32, len: u16, span: Span }
    pub sources: Vec<SourceFile>,         // id, path, text (for the listing), md5
    pub diagnostics: Vec<Diagnostic>,     // { severity, span: Span{source, line, col, len}, message, notes }
}
impl Assembly {
    pub fn ok(&self) -> bool;
    pub fn listing(&self) -> String;
    pub fn debug_json(&self) -> String;
    pub fn sym_file(&self) -> String;
}
```

**Bindings.** Each binding is one JSON-in, JSON-out function, so the FFI surface stays small.

- **C ABI: no `cuasm-ffi` of its own** (decided 2026-12-08, §9). cuasm's C functions live in **sharpdx's C ABI** (`sharpdx-ffi`, feature `asm`, M5) and ship in `libsharpdx.a`: `cuasm_decode` first (M5), then `cuasm_assemble(const char *request_json, cuasm_resolve_fn cb, void *ctx) → char *result_json` plus `cuasm_free` (M7). The result is `Assembly` serialized, with the bytes in base64. It never panics across the boundary (`catch_unwind`).
- **WASM** (`cuasm-wasm`, `wasm32-unknown-unknown` with wasm-bindgen): the extension's binding (decided, §6.2). `assemble(requestJson, resolve)`, where `resolve` is a synchronous JS callback that returns an open editor's text, else the file's (`fs.readFileSync`); the result is returned as data, nothing is written. The `.wasm` and its JS glue are build output that goes into the `.vsix` (`package_vscode_extension.py` needs the `.wasm` content type). The extension keeps "no build step" for its own JS.
- **CLI** (`cuasm`) is a file-system resolver plus argument parsing:

  ```
  cuasm [--cpu C] [-I dir]… [-D N=v]… [-o FILE | -o BANK=FILE]… [--raw | -f bin|load|bin,load] [--name N]
        [--list] [--sym] [--debug] [-W…] src.asm
  cuasm convert --from sc61|sdas|zasm in.asm [-o out.asm]
  cuasm disasm --cpu C in.bin [--org A] [--names FILE]… [--data A-B]… [--json] [--at A,…] [-o out.asm]   (M4)
  ```

---

## 8. Verification and migration

### 8.1 What "IDENTICAL" means for a CPU

A CPU switches over only when **all four** gates pass. Each gate is a script in the cuasm repo, run by `release` before every pre-release (`checks:` in `release.yaml`), and a part of the SDK's `tools/check`.

1. **Instruction sweep against the oracle.** A generator writes, for every table form, one instruction with boundary operands, in both the old syntax and the new:
   - 0, max and max+1 for each field;
   - every register;
   - both directions of relative jumps, with displacements 0, 1, 255 and 256.

   The old assembler and cuasm must give the same bytes. The cases where they must reject the same lines are compared too.

   Known oracle bugs go on a written allow-list with the reason, for example sc61 `CPID` = D6 where the Ref says D7.

   For Z80 the sweep covers all of zasm's documented forms, since no corpus covers them. It is the main proof for that table.
2. **Round trip against the disassembler.** For every opcode, `decode(encode(form)) == form`, using:
   - the Ref CSV for SC61860;
   - `lh5801.py` (`PRI` + `FD`) for LH5801;
   - z80dasm for Z80.

   This catches table rows the sweep could not reach because the oracle lacks them.
3. **The corpus.** Every corpus source is converted to the new syntax (§8.2) and assembled with cuasm. The MD5 of each output must equal the MD5 in the source header, which `tools/check` already ties to the dump:
   - SC61860: all 47 images;
   - LH5801: the 8 sources;
   - Z80: the 14 sources.

   The converter's output is **not** committed at this stage. The gate is that conversion and assembly together reproduce every dump.
4. **Debugger parity.** For the templates and Calc-U's fixture programs, the map address→(file, line) from the old listing, as the emulator's parser reads it, must equal the map from `.dbg.json`. A small test in Calc-U loads both through `Listing.hpp` and compares them. Symbols are compared the same way.

**Frozen at the switch (decided 2026-12-07).** When a CPU switches, every gate that runs an old tool (the old
assembler, z80dasm, an old-syntax source) is frozen: what the oracle answered is committed as expected files in the
cuasm repo (the sweep's bytes and rejections per line, the round-trip forms, the templates' and fixtures' binaries,
line maps and symbols), and the gate compares cuasm against them from then on. From the switch on, the gates, the
release checks and `tools/check` need cuasm and the dumps only; no old assembler, no PC-1403-Material checkout. The
old tools stay as oracles only while their CPU is being switched, and are removed for good in the cleanup after M3
(§11). The converters stay (§8.2).

### 8.2 Converting the corpora

**The converters** (`cuasm convert --from …`) are part of the cuasm repo, and stay after the cleanup (decided 2026-12-07): they need no old tool. They cover each dialect's subset that the corpora and user programs use, and they refuse anything else with a clear error (relocatable `.area`, a dialect's macro feature cuasm lacks). Since M1b, conditions and macros are converted into cuasm's (§3.2, §3.4), so every variant of a source survives. Comments and column layout are kept.

| From | Rewrites |
|---|---|
| sc61 | <ul><li>`ORG` → `.org`, `EQU` → `=`, `DB`/`DW` → `.db`/`.dw`</li><li>`DL k,a` → `.case k, a`; `CASE1 k,r` → `ptc k, r`; `CASE2` → `dtc`</li><li>`INCLUDE (f)` → `.include "f"`</li><li>`$`/`&` hex → `0x`, `&B` → `0b`</li><li>sc61 names → the Ref CSV's (`MVWP` → `data` …); `DB $xx ; <mnem>` → the instruction</li><li>mnemonics to lower case</li><li>`IF e` / `ELSE` / `ENDIF` → `.if e` / `.else` / `.endif` (M1b; sc61 has no `ELIF`, `IFDEF` or macros)</li></ul> |
| sdas | <ul><li>`.area … (ABS)` dropped; `.org`, `.db`, `.dw` kept</li><li>`.ascii` → `.db "…"`, `.equ` / `=` → `=`</li><li>`.` → `$`, `<x` / `>x` → `lo(x)` / `hi(x)`</li><li>`n$` → `.Ln`</li><li>`.if`/`.else`/`.endif`, `.ifdef`/`.ifndef` kept, `.ifeq x` … `.ifle x` → `.if x == 0` …; `.macro n, a` → `.macro n a`, `?x` locals → `.x`; `.rept`, `.irp`, `.mexit`, `.narg`, `.iif` refused</li></ul> |
| zasm | <ul><li>`org`, `equ`, `defb`/`db`, `defw`/`dw`, `defs`/`ds` → the new directives; `defm` → `.db`</li><li>a far-call macro (`NAME macro` / `rst 20H` / `defb b` / `defw a`) → `NAME = a @ b` with the generic `farcall` (§3.3); its call `NAME` → `farcall NAME`, also when the macro is in an included file (2026-12-07, M3)</li><li>`NNNNH` → `0xNNNN`</li><li>`#include` → `.include`; `#target bin` dropped</li><li>`#code N,A[,S]` → `.bank N, size=S` + `.org A`; `end` dropped</li><li>`#if`/`#elif`/`#else`/`#endif` and `if`/`endif` → `.if` …; `N macro a,b` … `endm` → `.macro N a, b` … `.endm` with `&a` → `a`</li></ul> |
| tasm (added 2026-12-07, M2) | TASM 3.2 with its `-5801` table (Jeff Birt's CE-158 and PC-1500 sources): <ul><li>`.ORG`, `.BYTE`, `.WORD`, `.TEXT "…\r"` (escapes), `.FILL`, `EQU`/`.EQU`/`=` → the new directives; `.END` dropped; `.MSFIRST` → nothing (LH5801 is big-endian)</li><li>`#INCLUDE`, `#DEFINE`, `#IFDEF`/`#IFNDEF`/`#ELSE`/`#ENDIF` → `.include`, constants, cuasm's conditions</li><li>`#define F(a) stmt \ stmt` (and `#DEFCONT`) → `.macro F a` with one body line per statement, a call `F(x)` → `F x`; expression-only defines (`HB(n)`, `LB`, `HBO`, `LBO`) inlined as parenthesised text</li><li>flags: `#DEFINE X` → `X ?= 1`, a flag only tested or commented out → `X ?= 0`; `#IFDEF X` → `.if X`, so `-D X=0/1` switches every variant</li><li>`a \ b \ c` on one line → one statement per line, the label on the first; `$` needs no rewrite: TASM's `$` is the statement's own address (CE-158 low bank, 0x801F: `ABRF($811F)` after `VEJ (C4) \ ABYT($AF) \` gives FF)</li><li>`ADDRCHK`'s `#if ($ > a) … #endif` → `.assert $ <= a, "…"`</li><li>`.EXPORT` + the `.exp` file the other bank includes → constants</li><li>Sharp's mnemonics (`VEJ (C4)`, `#(…)` for ME1) → the lh5801 table's forms</li></ul> |

**The generators** then become the real source. Each ROM-Dev generator gets a second emitter. Today's emitters are not isolated:

- in `sc61860.py`, `generate`, `fmt_operand`, `SC61_NAMES` and `LABEL_MAX` hold the dialect;
- in `lh5801.py`, about 15 f-string sites in `main()`;
- in `build.py`, the post-processing of z80dasm output.

So the first step in each generator is to pull its dialect into one emitter object; the cuasm emitter is the second. The gate:

1. The generator's cuasm output assembles to the dump (gate 3).
2. It equals the converter's output of the old source, up to layout. That proves the converter and the emitter agree.

After that, `--verify` uses cuasm, the export scripts (`export-asm*.py`, `export-inc*.py`) write the new syntax, and the SDK gets the new `disasm/` and `include/` **by export, never by editing here** (CLAUDE.md).

**Debugger ROM sources.** `RomSource.cpp` reads the `; AAAA bytes` comments and the MD5 header. The generators keep that comment convention, so ROM stepping keeps working without change. Shipping a `.dbg.json` beside each ROM source would be more robust, but it is postponed to M7 (decided); RomSource.cpp then reads it when present and falls back to the comments.

**The 16-character label limit** goes away with sc61. It shaped names: the full label written where `FAR_` + a name exceeded 16 characters. **The plan keeps every name unchanged until the switch is proven.** Lifting the limit (`resolve_far`, `LABEL_MAX`) changes include names, so it is a step of its own: **decided, right after M1** (M1b in §11).

### 8.3 Order of switching per CPU

For each CPU, in this order:

1. The gates pass.
2. The generators and exporters switch.
3. The SDK switches its `disasm/`, `include/`, templates, `tools/check`, the extension's build and problem matcher, and CHANGELOG.
4. The skill docs switch.
5. The gates that ran the old tools are frozen (§8.1); the old assembler is then needed by nothing but the cleanup.

zasm stays the Z80 assembler until M3 (the fourth milestone, Z80) is done, as you decided; the cleanup after M3 removes it.

### 8.4 Docs

| Where | What changes |
|---|---|
| sharp skill | <ul><li>`references/toolchain.md`: one table row per CPU → cuasm; zasm/z80asm/sdas only "oracle" until the cleanup after M3, then gone</li><li>`references/lh5801-build.md`: the three-tool pipeline becomes `cuasm X.asm`; the `.ihx` address trick goes</li><li>`pc1403.md` and `pc1600-disassembly.md`: the build and verify commands</li></ul> |
| SDK | README (the assembler table), AGENTS.md (include syntax `.include "PC1403.inc"`, far-call usage), `docs/getting-started.md`, CLAUDE.md ("the assemblers are built…"), CHANGELOG |
| ROM-Dev | `disasm/README.md`, STATUS.md, `PC-1500.md` |
| Calc-U | `docs/DAP.md` **first**: a listing may be `calcu-asm-debug` JSON, per the SDK rule, before the extension sends one; the listing parser table; `examples/machine-code` (memtest via `?=`) |
| Material repos | Their sources stay as they are: old dialects, historical. Converted only on demand. |

---

## 9. Where the code lives and who consumes it

**Decided: its own repository, `~/Development/calc-u/Calc-U-Asm`**, GPL-3.0 like the SDK's programs and Calc-U. It is a Cargo workspace:

```
crates/cuasm        the library: core + cpu/{sc61860,lh5801,z80} + tables/ (TOML → build.rs);
                    feature `loadable` (default) links sharpdx for §6.1
crates/cuasm-cli    the binary `cuasm` (assemble, convert, disasm from M4)
crates/cuasm-wasm   wasm-bindgen package for VS Code       (M1c)
oracle/             sweep generators, corpus runner (finds the ROM-Dev and SDK checkouts beside it)
```

**Why a repository of its own:**

- It has its own version (the SDK pins a commit, as it pins zasm today).
- The private ROM-Dev repositories, the public SDK and Calc-U all depend on it, and none should own it.
- The sharpdx precedent.

**Consumers:**

| Consumer | How |
|---|---|
| **sharpdx** | a dependency **and**, from M5, a consumer, without a cycle (decided 2026-12-08). The repo becomes a workspace of three crates: `sharpdx` (lib: formats, headers, tokenizer; depends on nothing of ours), `sharpdx-ffi` (staticlib `libsharpdx.a`, the C ABI) and `sde` (bin). cuasm depends on the `sharpdx` lib (§6.1); `sharpdx-ffi` (feature `asm`) and `sde` depend on cuasm. A `[patch]` for sharpdx's git URL in that workspace makes cuasm use the workspace's own `sharpdx`, so one copy is compiled. Today it is one package (lib, `ffi` module and the `sde` bin together), which would make the cycle `sharpdx → cuasm → sharpdx`; hence the split. |
| **SDK** | `install.sh` pins a commit and runs `cargo build --release --locked` into `toolchain/bin/cuasm`. **Decided:** with cargo present it builds from the pinned commit (`cargo build --release --locked`); otherwise it downloads that version's release binary and checks its SHA-256 (as Calc-U does for sharpdx). So cuasm's release workflow builds macOS arm64 (signed, notarized, also as a `.pkg`), Linux x86_64/arm64 and Windows x86_64/arm64 from M1 on, with `SHA256SUMS`. `tools/check` and the templates use it. |
| **Extension** | **The WASM build** (decided, §6.2): assembly in memory from the editor's text, diagnostics while typing, programs loaded over DAP, edit and continue. Only until M1c it runs `cuasm … --debug` as a process task (no shell, so Windows works) and passes `listing: X.dbg.json`; the program stays for builds from the command line, `tools/check` and scripts. |
| **Emulators** | Read `.dbg.json` through a new entry in the `ListingFormats` table (C++, `DapJson` is there). They reach the library **only through `libsharpdx.a`**, the one Rust static library they link (decided 2026-12-08): two Rust staticlibs in one program each carry their own Rust std and runtime symbols, which breaks or makes fragile the link on Linux, Windows and Emscripten. So `vendor/sharpdx/` gets a new tag and `SharpDx.{hpp,cpp}` grows; there is no `vendor/cuasm/`. Uses: the disassembler (M6, replacing the three C++ decoders), then opening a `.asm` through the same load call as BASIC source and a mini-assembler in the debugger console (M7). |
| **sde** | From M7: `sde convert x.asm` and `sde put x.asm` assemble through the cuasm library (`Assembly::loadable`), the same bytes as `cuasm -f load`. Only `-I` and `--name` are passed through; listings, `--debug` and the other options stay with the `cuasm` program. |
| **Test kit** | Calls the CLI, or loads `.bin` + `.dbg.json` that the user built. |
| **ROM-Dev** | Its generators' `--verify` calls `cuasm` (from the SDK's `toolchain/bin` or `$CUASM`). |

---

## 10. Rust: confirmed

**For:**

- Calc-U already links Rust (sharpdx) through a cbindgen C ABI, with an `wasm32-unknown-emscripten` build for its Web engine and `wasm32-unknown-unknown` within reach. The C ABI and Emscripten parts are proven; the wasm-bindgen part is new.
- The tables can be generated by `build.rs`.
- `cargo test`, and `cargo fuzz` on the parser, back the "never panics" rule of an FFI library.
- It is a single static binary for macOS, Linux and Windows.

**Against:**

- The SDK's `install.sh` needs either cargo or a published release binary per platform (decided: both paths).
- The Calc-U team's C++ readers have to learn one more format. That is needed anyway, whatever the language.

Nothing found argues for C++ or Python instead.

---

## 11. Milestones

Each milestone ends with a proof that can be shown.

**M0: Core, no CPU (about 1–2 weeks)**

- Repo and workspace; releases by decision 16.
- Lexer, parser, expressions, symbols and scopes, all directives, banks and phase, the outputs, the three output formats, diagnostics.
- A pseudo-CPU `none` that only has data directives.
- **Proof:** every one of the 69 corpus dumps, written as a `.db`-only source by a script, reassembles to its MD5. This exercises outputs, `.org`, fill and size. In addition: golden tests for the listing and JSON, and a parser fuzz run with no panic in 1 hour.
- **Also:** the syntax spec (§2–§3) frozen as `docs/syntax.md` after your review.

**M1: SC61860 (switches PC-1403)**

- `tables/sc61860.toml` from the Ref CSV and its additions; hooks for direction, `lp`, `cal`, `ptc`/`dtc` and `.case`; the sc61 converter. Releases through ReleaseIt's `release` (`release.yaml`; decision 16): its checks run every gate locally, the `-pre` tag's workflow publishes binaries for 5 platforms.
- **Proof:**
  - gate 1, the sweep against sc61, with the CPID allow-list;
  - gate 2, against the CSV;
  - **gate 3, 47/47 images IDENTICAL**;
  - gate 4, the template and the 5 Calc-U sc61 fixtures.
- **Also:** `.machine pc1403` and `.tap` output (§6.1), the template's default output becomes `X.tap`, checked by loading it into Calc-U-1403.
- **Then:** the `sc61860.py` cuasm emitter, `export-inc.py`, the SDK's pc1403 disasm, include and template, `tools/check`, the extension's c1403 build (still through the `cuasm` program). Calc-U: the JSON listing reader and DAP.md.
- **Freeze** (§8.1): gate 1's sc61 answers and gate 4's sc61 outputs become expected files; `release.yaml` and `tools/check` no longer run sc61.

**M1b: full names, conditions and macros (right after M1, decided)**

- `LABEL_MAX` and the hand-shortened `FAR_`/`JT_`/`FARJP_` labels go. The generator derives full names; `PC1403.inc` and the PC-1403-ROM-Dev sources are exported again; CHANGELOG lists the renamed include names.
- **Conditions and macros** (§3.2, §3.4; added 2026-12-07). First a spec session: the exact syntax and semantics
  in `docs/syntax.md` (a recorded change to the frozen spec, decision 15b), reviewed by the user; then the code in
  the loader, the listing and `.dbg.json`, the sc61 converter for anything sc61 has of them, golden tests, the
  fuzzer's grammar. Estimate: conditions about half a session, macros one to two.
- **Proof:** 47/47 IDENTICAL again, `tools/check` includes, and the template still builds; golden tests for
  conditions (nesting, `-D`, forward reference refused) and macros (arguments, local labels, nesting limit,
  recursion refused, diagnostics with the macro note, the listing, the `.dbg.json` line map on the call line).

**M1c: the library in the extension (right after M1b)**

- `cuasm-wasm` (wasm-bindgen), packed into the `.vsix`; the extension assembles in memory from the editor's text,
  shows diagnostics while typing, and stops calling the `cuasm` program. The CLI path of M1 is retired in the
  extension; M2 and M3 then reach the extension with no change there.
- **Where the `.wasm` comes from** (decided 2026-12-07): **cuasm builds it, the SDK only downloads it.** The
  `.wasm` is the same on every platform, so cuasm's release publishes one `cuasm-wasm.tar.gz` asset (`.wasm` + JS
  glue, from `wasm-bindgen` at the version `Cargo.lock` pins) listed in `SHA256SUMS`, and its `release` checks run
  the WASM-vs-CLI test (Proof). The SDK pins that release and the asset's SHA-256 beside the `cuasm` pin; its
  `install.sh` downloads and checks it into `toolchain/wasm/`, never builds it (no Rust or wasm toolchain needed).
  `package_vscode_extension.py` takes it from there and fails without it; a released `.vsix` carries it, so its
  users download nothing. For work across both repos before a cuasm release, `CUASM_WASM_DIR` points the SDK at a
  local build instead (never used by `release`). The SDK commits no `.wasm`. Order: cuasm v0.2.0 with the asset,
  then the SDK re-pins and releases 0.2.0 with the WASM extension. `c1403.cuasmPath` / `$CALCU_CUASM` and the
  `c1403-cuasm` problem matcher leave the extension.
- **Proof:** the c1403 template and the Calc-U sc61 fixtures give byte-identical outputs and the same debug info
  through WASM as through the CLI (a test among cuasm's `release` checks runs both under node); the extension works with no `toolchain/bin/cuasm`.

**M1d: load over DAP, edit and continue (after M1c; mostly Calc-U work)**

- `program.debugInfo` and `<p>/apply` in Calc-U's `docs/DAP.md` (branch `dap-apply`, reviewed 2026-12-07), then
  in the emulators; the extension loads over it; edit and continue as in §6.2.
- **No files from F5** (decision 20): the program and its debug info reach the emulator in memory, so a debug
  session writes nothing; the `.tap` (for a real PC-1403) is written only on request (the Build task, or an export
  command).
- **Proof:** in Calc-U-1403, stopped at a breakpoint in the template, an edit that changes a constant, one that adds
  an instruction before the PC, and one that deletes the PC's line: applied, applied with the PC moved and the
  moved-labels note, refused.

**M1e: language features in the extension (after M1c, beside M1d; added 2026-12-07)**

The extension assembles every cuasm source in memory after each edit (M1c), so it can answer what the editor asks
from the same assembly. The assembler keeps the knowledge: the scoping of local labels, macro parameters and
expansions stays in the library, so M2 and M3 reach these features with no change in the extension.

- **Library: references.** While evaluating, the assembler records each use of a name with its span and the symbol
  it resolved to (locals by their scope, names in a macro expansion at the call's place as for diagnostics), and
  each `.include`/`.incbin` with the file it found. `Assembly` gains `references`; the WASM answer gains `symbols`
  (name, value, bank, kind, defined at), `references` (span → symbol) and `includes` (span → resolved path). Macros
  count as symbols (defined at `.macro`).
- **Extension** (one cached answer per main source, the one the check while typing made):
  - **Go to definition** (Cmd-click, F12) on a label, local label, constant or macro, across the program's files,
    `PC1403.inc` included; **Find all references**; **hover** with the value, bank and place of definition.
  - **Include links:** `.include "X"` opens the file the assembler used (the CLI's search, `-I` included).
  - **Into the ROM:** a name of `PC1403.inc` that is a ROM routine or variable jumps on into the SDK's commented
    ROM source. ~~The include says where each name comes from, written by `export-inc.py`~~ (changed 2026-12-07,
    done in SDK `cdbe90d`): the extension assembles the machine's ROM sources (cuasm sources, packed in
    `machines/`) once and takes the name's label there (by value when several banks have one), else a constant of
    that value; no export format and no ROM-Dev change. The same for the PC-1500/1600 includes when their sources
    switch to cuasm (M2, M3).
  - **A `cuasm` language:** language id, file extensions, comment and bracket rules, and a TextMate grammar
    (directives, mnemonics from the CPU tables, registers, numbers, strings, local labels), so `.asm` files get
    highlighting and breakpoints without `debug.allowBreakpointsEverywhere`. Until M2 and M3 switch the PC-1500
    and PC-1600 sources to cuasm, `.asm` is shared with zasm and sdas: the extension gives the `cuasm` language
    only to a file that names a `.cpu` or `.machine` cuasm has (as the check while typing decides) or that a cuasm
    assembly read. That is temporary: after M3 every `.asm` of the SDK is cuasm and the language goes by
    extension (part of the cleanup milestone).
- **Proof:** in the c1403 template and a PC-1403 ROM source: Cmd-click from a call to a routine of the program, a
  local label, a constant of `PC1403.inc` (opens it), and a ROM routine (opens the ROM source at its line);
  references of a label found in all files; the `.include` link; highlighting; a golden test for `references`
  (locals, macro arguments and expansions, includes, a forward reference) and a WASM test for the new fields.

**M2: LH5801/LH5803 (switches PC-1500 and the PC-1600's LH5803)**

- The table exported from `lh5801.py` (`lh5803` an alias); hooks for branch direction, `lop` and `vej`; the sdas converter; **the tasm converter** (§8.2, added 2026-12-07).
- **Proof of the tasm converter:** Jeff Birt's CE-158 sources (github.com/Jeff-Birt/Sharp_CE-158, read from a local
  clone: no licence, so nothing of it is copied into this repo) convert, keep their variants, and assemble to the
  repo's committed binaries with the `-D`s of each; the same for his PC-1500 ROM source (A01–A04). Which `#DEFINE`s
  give which binary is found out first (the README does not say).
  **Found 2026-12-07** (`oracle/m2_tasm.py`, 8/8 IDENTICAL): the recipes are in the low bank's header (ORIG: no
  flag; PJA, PJB, BPA, BPB). PC-1500 A01, A03, A04 and CE-158 ORIG (both banks) are identical, and so is the high
  bank of PJA, PJB, BPA and BPB (BPB's built without HANDSHAKE). The low bank of those four cannot be: the
  binaries and their `.FMap`s predate the low bank's last edits (13 more lines before `RXCOM END` in today's
  source; with ENBPD it no longer fits), so the high bank takes the low bank's addresses from Jeff's `.exp` and
  that build's `.FMap`. TASM's binary output is sequential, so a later `.ORG` converts to a `.phase`.
- **Proof:** gates 1–2 against sdaslh5801 and `lh5801.py`; **gate 3, 8/8 IDENTICAL**; gate 4 against the `.rst` maps of the 2 templates, memtest and the DAP fixture `pc1500-bus-rom/rom.asm`. **Gate 4 done 2026-12-07** (`oracle/m2_gate4.py`, Calc-U-1600's `cuasm_listing_parity_with_sdas`): 4/4 binaries IDENTICAL, the same lines and symbols; it found a bug in Calc-U's sdas reader (a relocated first byte after an 8-digit address dropped the line), fixed there.
- **Also:** `.machine pc1500`, `.entry` and `X.ce158.bin` output (§6.1), loaded into Calc-U-1600 (PC-1500 mode) or a real PC-1500 through sde.
- **Then:** the `lh5801.py` emitter, the exports, the SDK's pc1500 and pc1600-LH5803 parts. **Emitter done 2026-12-07** (ROM-Dev `ae1e379`): `--syntax=cuasm`, and `tools/cuasm-gate-lh5801.py` 8/8 (PC-1500 A01/A03/A04, CE-150, CE-158 low/high, LH5803 NEW/OLD assemble to the dumps and equal the sdas converter's output up to white space). It also fixed `lh5801.py`'s `decode` of `sin/sde/lin/lde v`, so gate 2 needs no allow-list. **ROM-Dev switched 2026-12-07** (`6cdc0d3`): the 8 sources and 9 includes are cuasm, the sdas forms (`--syntax=sdas`, `disasm/build/sdas/`) the oracle. **SDK switched 2026-12-07** (`10eba98`, cuasm pinned to v0.3.0-pre until the 0.3.0 release): sources and includes exported, the 2 PC-1500 templates cuasm (bytes unchanged, `.machine pc1500`/`.entry` in the program), `tools/check` 0 failures; the extension assembles LH5801/LH5803 with cuasm-wasm for Calc-U-1600 (each product's checker claims only its CPUs).

**M3: Z80 (switches the PC-1600 Z80, retires zasm)**

- The Z80 table written new, the prefix and displacement hook, the zasm converter, banked constants and the generic `farcall` macro in the include (§3.3), with `export-inc-pc1600.py` writing the includes that way.
- `X.pc1600.bin` output with 24-bit (bank) addresses (§6.1).
- **Proof:** gate 1, an **exhaustive** sweep against zasm for every documented form; gate 2 with z80dasm; **gate 3, 14/14 IDENTICAL**; gate 4, the 2 templates, hostdrive.asm and the zasm fixtures. **Table, encoder, gates 1 and 2 done 2026-12-07:** `tables/z80.toml`
  (477 rows, Zilog's documented set; a test checks every unprefixed and CB opcode but the prefixes and `sll`, and
  the ED/DD/FD/DD CB counts), Zilog's spelling only (zasm's `sub a, b`, `ex hl, de`, `rst 1` are refused), `(ix)`
  = `(ix + 0)`; reserved: the registers, `af'` and the conditions (`c` both). Gate 1 `oracle/m3_sweep.py`: 1,340
  cases, 0 disagreements, 20 allowed (zasm's silent truncation of −129, `rst 1..7`, other spellings, undocumented
  forms); gate 2 `oracle/m3_roundtrip.py`: 696/696 through z80dasm. Both answers recorded in `oracle/expected/`
  from the start, so the gates need neither tool. **zasm converter and gate 3 done 2026-12-07:** `convert/zasm.rs`
  (follows `Z80Assembler.cpp`: zasm's operator ranks differ from C's, so a chain they would group differently is
  refused; `defb 1234H` = two bytes; 0x00 gaps under `#target bin`; `#code N, A, S` → `.bank N, base=A, size=S`, a
  second `#code` refused); `oracle/m3_zasm.py` 14/14 IDENTICAL (the SDK's v0.3.0 sources). The bus-ROM template,
  hostdrive.asm and the fixtures page-b and pc1600-rom-dumper also convert to zasm's bytes (not yet a gate).
  **Banked constants, `farcall` and `X.pc1600.bin` done 2026-12-07:** `export-inc-pc1600.py --syntax=cuasm` writes
  the three includes (604/2064/1978 names; banked routines as `NAME = 0x4008 @ 3`, one `farcall` macro) to
  ROM-Dev's `disasm/build/cuasm/pc1600/`, and `check-inc-z80.py` checks them with cuasm (3/3 OK; the committed zasm
  includes stay the default until the ROM-Dev switch). `.machine pc1600` with `.cpu z80` writes `X.pc1600.bin`:
  load bank = the output's `number=` (0 without), run bank = `bank()` of the `.entry` symbol, else the load bank;
  without `.entry` the load bank's `FFFF`. Round trip through `header::find`; byte-identical to `sde convert -d
  pc1600 --start-address … [--run-address …]`.
  **Gate 4 done 2026-12-07** (`oracle/m3_gate4.py`, Calc-U-1600's `cuasm_listing_parity_with_zasm`): the 2 SDK
  templates, hostdrive.asm and the fixtures include_main, page-b and pc1600-rom-dumper, 6/6 binaries IDENTICAL, the
  same lines and symbols (known differences: zasm's segment names `CODE`/`CODE_end`/`CODE_size`, cuasm's banked
  constants for zasm's far-call macros; the rom dumper's `a \ b` lines compared through the converter's line
  map). zasm's outputs are frozen in Calc-U's `fixtures/listings/zasm/`. The converter now turns a far-call macro
  into a banked constant and its call into `farcall NAME` (reading the includes; none of the gate's inputs calls
  one), and puts `.cpu z80` on an empty line. The test found two bugs in Calc-U's zasm reader (a `defs` shortened
  to `00...` mapped only its first bytes; an unnamed segment gave a symbol `#CODE`), fixed there.
- **Then:** the `build.py` emitter, `export-asm-pc1600.py` and `export-inc-pc1600.py` (with `check-inc-z80.py` adapted), the SDK's pc1600 parts. **Emitter done 2026-12-07** (ROM-Dev): `build.py --syntax=cuasm`
  writes the fifteen Z-80 sources (NEW and OLD calculator banks, CE-1600P NEW and OLD, MEP) to `disasm/build/cuasm/`
  as a person writes cuasm (`ld a, (ix + 0x12)`, `.db 0x3F, 0xF4`, `NAME = 0x…`, `.cpu z80`); zasm stays the
  default, byte for byte. `tools/cuasm-gate-z80.py` 15/15: each assembles to its dump and equals `cuasm convert
  --from zasm` of the zasm source up to white space (a one-character text: `"L"` there, `'L'` in the converter's).
  The ROM sources include nothing and call no far-call macro, so no `farcall` occurs (their two BANKCALs into
  bank 4 have no name). `check-inc-z80.py` also passes with the cuasm sources as `--sources`. No cuasm change.
- **Freeze** (§8.1): gate 1's zasm answers, gate 2's z80dasm forms and gate 4's zasm outputs become expected files. **Done 2026-12-07:** all three were recorded from the start (`oracle/expected/m3_*`, Calc-U-1600 `fixtures/listings/zasm/`); gate 3 reads the SDK's tag v0.3.0; `release.yaml` and `tools/check` run no zasm (the SDK keeps zasm only for projects made before cuasm, until the cleanup); `release.yaml` also runs ROM-Dev's `cuasm-gate-lh5801.py` and `cuasm-gate-z80.py`.

**Cleanup (the end of M3, before M4; decided 2026-12-07)**

**Version 0.9.0 (decided 2026-12-08):** after M7 nothing planned adds features to cuasm or the SDK, only this
cleanup and fixes. So M7 releases cuasm 0.7.0 and the SDK 0.5.0, and the next cycle of both starts as 0.9.0
(`release --next --version 0.9.0`), the first step of the cleanup. Not done by M7's end; still open.

Every CPU has switched and its gates are frozen, so the old toolchains go completely; nobody keeps them working or
checks out a repo for them:

- **SDK:** sc61, sdaslh5801/sdld/makebin and zasm leave `install.sh` (no `--oracles`); every old-syntax file, rule
  and mention goes from templates, `tools/check`, the extension and the docs.
- **ROM-Dev and the PC-1600/PC-1500 generators:** the old emitters (`--syntax sc61` and its sdas and zasm
  counterparts), `build-sc61.sh` and the other oracle builds, `cuasm-gate.py` and its counterparts.
- **cuasm:** the oracle runners in `oracle/` that call an old tool; the frozen expected files and the converters stay.
- **Calc-U:** the readers of the old assemblers' listings (sc61 `.lst`, sdas `.rst`, zasm `.lst`), their fixtures
  (`fixtures/sc61/` and the like) and the parity tests; the `.dbg.json` reader and its fixtures stay.
- **Extension:** every `.asm` is cuasm now, so the `cuasm` language goes by file extension (M1e's guess from the
  `.cpu`/`.machine` line goes), and the zasm/sdas problem matchers and tool settings go.
- **Docs:** the sharp skill (toolchain, pc1403, lh5801-build, pc1600-disassembly), the SDK's and ROM-Dev's READMEs,
  CLAUDE.md and AGENTS.md files name cuasm only; the old assemblers appear as history at most.
- **Proof:** a fresh checkout of cuasm, the SDK, ROM-Dev and Calc-U without PC-1403-Material and without any old
  assembler on PATH passes every gate, `tools/check` and Calc-U's tests.

**The milestones after M3 (re-planned 2026-12-08).** One decoder, in cuasm, and one Rust library in Calc-U.
Release chain: cuasm (M4) → sharpdx pins it and releases (M5) → Calc-U re-pins sharpdx (M6); the SDK re-pins cuasm
as before. **SHA-1 mirror (decided 2026-12-08):** this repository is SHA-256, which Cargo cannot fetch, so
Rust consumers depend on `github.com/tinue/Calc-U-Asm-sha1` (`main` and the `v*` tags, rebuilt deterministically by
`tools/sha1-mirror.sh`); run it after every `release --release`. Retire it when stable Cargo fetches SHA-256 repositories (checked 2026-12-08 with Cargo 1.100.1: the default
libgit2 path, `net.git-fetch-with-cli` and nightly `-Zgitoxide` all fail; tracked in rust-lang/cargo#14942, which
waits for libgit2 v2 through git2 0.22, now at rc.1, and the draft cargo#16939, first behind a nightly `-Zgit=sha256`). Work starts on `dev-0.5.0` after the 0.4.0 release.

Today disassembly happens in three places, none of them cuasm: ROM-Dev's Python (`sc61860.py`, `lh5801.py`;
`build.py` through z80dasm), Calc-U's C++ (`Sc61860Decoder`, `LH5801Disassembler`, `Z80Disassembler`, in sc61, sdas
and zasm syntax) and nothing in cuasm. **Goal:** cuasm owns the only decoder, its output is cuasm syntax that
reassembles byte-identically, and Calc-U and ROM-Dev use it. ROM-Dev's `.ann` tracing stays in Python.

**The invariant.** For every byte sequence, under the same `.cpu`: `assemble(render(decode(bytes))) ==
bytes[..len]`. Whatever cannot round-trip is written `.db 0x.., 0x.. ; <mnemonic>` and flagged: SC61860 unknown
opcodes and alternative duplicates (`nopw` 4D and the like, as `sc61860.py`'s `CUASM_ALT`), LH5801 branches whose
direction does not reassemble (a zero-distance backward branch), LH5801 undocumented rows `.cpu lh5801` cannot
assemble, Z80 ED duplicates. Z80 `(ix+0)` is always printed `(ix + 0x00)` (the corpus form). Every gate below checks it.

**M4: disassembler (cuasm only; release 0.5.0)**

- **z80u.** `tables/z80.toml` gains the undocumented rows with `undoc = true` (`ixh`/`ixl`/`iyh`/`iyl` forms, `sll`,
  `out (c), 0`, `in (c)`, the DDCB/FDCB register copies such as `rlc (ix + d), b`, ED duplicates of
  `neg`/`retn`/`im`; one assemblable row per mnemonic, the other duplicates decode to `.db`). `build.rs` carries
  `undoc`; `cpu/z80.rs` accepts those rows only under `.cpu z80u`; `z80u` leaves `cpu::PLANNED`; `.machine pc1600`
  accepts it. Gate: `oracle/m3_roundtrip.py` extended to the undoc rows against z80dasm and frozen; names
  cross-checked against Calc-U's `Z80Disassembler.cpp` (what the emulator executes).
- **The decoder in the library.** `crates/cuasm/src/disasm.rs`, re-exported from `lib.rs`: `Insn { len, mnem, ops:
  Vec<Op>, flow: Flow, target, undoc, data }`, `Op` (registers, immediates, absolute and relative targets, memory
  forms, vectors, `.case` entries), `Flow` mirroring Calc-U's `disasm::Flow` (`None, Jump, CondJump, Call,
  CondCall, Vector, Return, CondReturn, Halt, Indirect`, so step over/out keep working; LH5801 `vej`/`vmj` give
  `Vector` and the vector address, the caller resolves the handler). `decode(cpu, addr, bytes) -> Result<Insn,
  Need>` and `render(cpu, &Insn, names)`; a `decode` method on the `Cpu` trait for each CPU, from the existing OPS
  rows. `build.rs` also emits a 256-entry decode index per prefix page (Z80 0/CB/DD/ED/FD/DDCB/FDCB, LH5801 00/FD,
  SC61860 with the `lp`/`cal` ranges expanded and `vej` C0..F6), undoes folded fields (Z80 `bit`/`rst`/`im`,
  SC61860 `cal`/`lp`) and fails the build on a collision. Rendering: one printer per `Shape`, spellings as in
  `docs/syntax.md`. Unit tests: every row decodes to itself, every page is covered (decoded or `.db`).
- **`cuasm disasm`** beside `convert`: `cuasm disasm --cpu C IN.bin [--org A] [--from A] [--to B] [--names
  FILE]… [--data A-B]… [--json] [--at A,B,…] [-o OUT.asm]`. Names from a `.sym`, a cuasm `.inc` or a `.dbg.json`.
  Linear sweep, no tracing. Text: a `.cpu`/`.org` header, `label: insn ; AAAA BYTES` lines (the trailing-comment
  form `RomSource.cpp` and the ROM sources use), reassembling byte-identically. `--json`: one object per
  instruction `{addr, len, bytes, text, mnem, ops, flow, target, undoc, data}`; `--at` decodes only there (ROM-Dev's
  interface). CLI tests and a golden case.
- **Gates** (frozen like M1–M3, in `release.yaml`): (1) exhaustive round trip, every opcode × sampled operands,
  all prefixes, `lh5801`, `lh5803`, `sc61860`, `z80`, `z80u`; (2) against the frozen oracles (`m3_roundtrip`'s
  z80dasm answers, `m2_roundtrip`'s `lh5801.py` answers, the Ref CSV): same mnemonic, operands, length, target;
  (3) corpus: every instruction line of the SDK's `machines/*/disasm/**/*.asm`, decoded from its trailing comment
  and rendered with that file's names, equals the line up to white space; disagreements listed, the allow-list
  reviewed.
- **Docs:** README, `docs/syntax.md` (a "Disassembler" section, `.cpu z80u`), CHANGELOG. Release 0.5.0; the SDK
  re-pins.
- **Done 2026-12-08** (`ce383ec`..`fcb6918`): z80u (244 undocumented rows, 132 duplicates decoded as `.db`);
  `cuasm::disasm` (`decode`/`decode_case`/`render`, `Names`); `cuasm disasm` (`--names` .sym/.dbg.json/source, a
  label beats a constant of the same address); gates `oracle/m4_roundtrip.py` (24,320 opcode cases, 152/152 corpus
  images), `m4_oracles.py` (z80dasm 1136, lh5801.py 2166, Ref CSV 512; answers recorded), `m4_corpus.py` (184,311
  SDK lines, 0 disagreements; allowed by value: lo/hi, expressions, number→name, two constants of one value). Not
  covered by gate 3: the sc61860 `.case` lines (no byte comment).

**M5: one Rust library (sharpdx repo)**

- sharpdx becomes a workspace: `sharpdx` (lib), `sharpdx-ffi` (staticlib, `libsharpdx.a`), `sde` (bin), with the
  `[patch]` that keeps one sharpdx (§9). The C ABI's current functions, header name and `libsharpdx.a` stay as they
  are, so Calc-U changes nothing until it re-pins.
- `sharpdx-ffi` gains a feature `asm` (on in Calc-U's builds) that depends on the cuasm crate pinned at 0.5.0 and
  adds to `sharpdx.h`: `int cuasm_decode(const char *cpu, uint16_t addr, const uint8_t *bytes, size_t n, const
  char *(*name)(void *ctx, uint16_t), void *ctx, cuasm_insn *out)` (`len`, `flow`, `target`, `has_target`,
  `undoc`, `data`, `text[64]`) and a version call.
- The cuasm crate builds for `wasm32-unknown-emscripten` inside sharpdx's Web build (so far it is built only for
  `wasm32-unknown-unknown`); cuasm adds that target to its own checks.
- sharpdx's release builds the five platforms plus `libsharpdx-wasm.a` as today, with `SHA256SUMS`.
- **Done 2026-12-08:** sharpdx workspace split (`44f10af`), `asm` feature with `cuasm_decode`/`cuasm_version`
  (`e881ee9`; cuasm from the SHA-1 mirror, §11 M4 note), released v0.4.4; cuasm's `release.yaml` builds for
  `wasm32-unknown-emscripten` (`d198c26`). sharpdx v0.4.5 follows cuasm 0.6.0 (undocumented `vej 0xF8..0xFE`).

**M6: the consumers switch decoders**

- **Calc-U** (after M5): re-pin `vendor/sharpdx/`; the `SharpDx` wrapper fills `disasm::Decoded` from `cuasm_insn`,
  reading up to 4 bytes through the existing `FetchFn` (or a history entry's cells for `decodeWith`) and passing
  `SymbolFn` as the name callback; LH5801 vectors resolved through FFxx as today. `SharpDebugging.cpp` (1600) and
  `Sc61860Debugging.cpp` (1403) call it; Calc-U-1403 links `libsharpdx.a` if it does not yet. Before deleting: a
  one-off parity test of old against new over all opcodes on length, flow and target (text differs by dialect).
  Then `Sc61860Decoder.*`, `Sc61860Opcodes.inc`, `tools/gen_opcodes.py`, `LH5801Disassembler.*` and
  `Z80Disassembler.*` go; `disasm_tests.cpp`/`decoder_tests.cpp` are ported. `docs/DAP.md`: documents made on the
  fly are cuasm syntax. Both products' CHANGELOGs.
- **ROM-Dev** (after M4 already; it needs only the `cuasm` program): `build.py` replaces `run_z80dasm()` and its own
  `decode()` with `cuasm disasm --json --at …`, one call per image; the `.blocks` files and z80dasm go
  (`regenerate-disasm-pc1600.sh`, README). `lh5801.py` and `sc61860.py` take instruction text from cuasm; their own
  decode stays for tracing unless the JSON's flow and target replace it with no change in output. Acceptance:
  `cuasm-gate-z80.py` 15/15, `cuasm-gate-lh5801.py` 8/8, the PC-1403 `cuasm-gate.py` all, the committed sources
  unchanged (a diff is reviewed with the user before committing); then nothing to export to the SDK.
- **Docs:** the sharp skill's `references/toolchain.md` and `pc1600-disassembly.md` (no z80dasm).
- **Done 2026-12-08:** Calc-U `main` (`7ea67775`, then `7c6880d9` with libsharpdx 0.4.5): both debuggers decode with
  cuasm, the old decoders and the parity tests gone, `Sc61860Opcodes.inc`/`gen_opcodes.py` kept as cycle counts only;
  ROM-Dev PC-1600 (`dc8ea56`, `61b561a`) and PC-1403 (`18f389e`) decode with `cuasm disasm`, committed sources
  unchanged; the sharp skill updated. Calc-U's product rules beyond cuasm: Z80 DD/FD + non-index opcode as one line.

**M7: `.asm` loads everywhere, and ROM debug files**

- **sde:** `sde convert x.asm` and `sde put x.asm` through `Assembly::loadable` (§9), with `-I` and `--name`;
  diagnostics printed as cuasm prints them.
- **Calc-U:** `sharpdx-ffi` adds `cuasm_assemble`/`cuasm_free` (§7); opening a `.asm` goes through the same load call
  as BASIC source; a mini-assembler in the debugger console. sharpdx releases, Calc-U re-pins.
- **Calc-U, one Load Program… (decided 2026-12-08):** File ▸ Load BASIC Program… and Load Machine Code… become one
  **Load Program…**, beside Load Preset… and Examples (Load Preset stays: a preset replaces the machine). Its file
  dialog hands the file to the same `open` path a drop takes (`docs/formats/opening.md`): the content decides the
  kind (`.bas` text or tokenized, `.bin` with or without a header, `.asm` assembled by cuasm, `.tap` on the 1403;
  content over extension), then the existing flows run without their file dialog (address dialog for a `.bin` without
  a load address, the picker for a container of several programs). A preset chosen there is refused ("use Load
  Preset…"). One filter per product ("Programs (…)" + All Files). The menu actions `load-basic-program`/`load-machine-code` become `load-program`; the harness
  commands `load-basic`/`load-code` stay. Qt6 and Web (`ProgramLoading`, `useProgramLoading`), `opening.md`,
  the products' docs and CHANGELOGs; the "use Load Machine Code" refusal text goes.
- **Calc-U, one programs folder (with Load Program…):** `[folders] basic-programs` ("BASIC folder") and
  `[folders] machine-code` ("Assembly folder") become one `[folders] programs` ("Programs folder"), in the
  declaration (`settings::family::programFolders`, `Declaration.hpp`), the Settings dialog (one row), the INI and its
  help (`08-settings.md` Folders table, `settings-keys.txt`, `settings_dialog_tests.cpp`). Migration when
  `programs` is absent: read the old keys raw (undeclared keys stay in the file and `raw()` still reads them); a
  `fixed:<folder>` beats a last-used folder; of two of the same sort `basic-programs` wins (no timestamps to choose
  by); write `programs` and remove the two old lines (`IniDocument` gets a remove, touching only those lines).
  A settings test covers each case (none, one, both last-used, one fixed, both fixed).
- `.dbg.json` beside each ROM source in `disasm/`, read by `RomSource.cpp` when present, else the comments (decided).
- **Mini-assembler (decided 2026-12-08):** in VS Code's Debug Console (DAP `evaluate`, context `repl`; the harness has
  the same command): `asm ADDR insn[; insn…]` writes at once and prints `ADDR BYTES insn` per instruction; `asm ADDR`
  alone starts a block, one source line per REPL line, each written as entered, until an empty line or `.`; a line
  that fails is reported and the lines before it stay (`asm undo` takes them back). `ADDR` is an expression with
  `poke`'s qualifiers. The CPU is the stopped thread's (`cpu=z80u` optional). The source is built in memory: `.cpu`,
  the session's symbols as `NAME = 0x…`, `.org ADDR`, the lines; `cuasm_assemble` with `formats: "bin"`; a block's
  labels become session symbols. Written through `DapTargets::poke` only when stopped and every cell is writable;
  then a `memory` event. `asm undo` / `asm undo all`, records dropped on launch/reset; a written listing line goes
  stale. `docs/DAP.md` gains "Debug Console commands".
- **Done 2026-12-08:** cuasm `cuasm::request` (feature `request`; cuasm-wasm a wrapper) → v0.7.0; sharpdx
  `cuasm_assemble`/`cuasm_free`, `sde convert/put X.asm`, the `[patch]` (one sharpdx) → v0.4.6; Calc-U (libsharpdx
  0.4.6): one Load Program… and `[folders] programs` with migration, `.asm` loads through cuasm, ROM sources read
  their `.dbg.json`, the Debug Console's `asm` (ROM, I/O and unknown cells refused without a probing store); ROM-Dev
  writes and checks `X.dbg.json` beside each ROM source, exported to the SDK (v0.5.0, pins cuasm v0.7.0). Open: a
  GUI-loaded `.asm` gets no debug info (needs design).

---

## 12. Risks

| Risk | Mitigation |
|---|---|
| Hidden reliance on oracle quirks (sc61 CPID, sdas truncation in `.db X-.-1`, sdas zero-displacement direction, zasm `jr z,$+84` to targets outside the image) | Gate 1 lists every disagreement; the allow-list is reviewed; gate 3 proves the corpus is unaffected. |
| The Z80 table has no data source and no corpus covers it fully | Exhaustive sweep against zasm plus a z80dasm round trip; undocumented forms behind `z80u`. |
| Three repos change for one switch (cuasm, ROM-Dev, SDK; Calc-U for the reader) | The Calc-U reader lands first. Its format is versioned; the old parsers stay until the cleanup after M3, so old projects keep debugging meanwhile (and can be converted). The SDK switches per CPU. |
| A strict syntax (`$`, no truncation, colons) annoys people coming from sc61 or sdas | The converters do it mechanically; the diagnostics name the old form ("`<x` is `lo(x)` here"). |
| Scope creep (linker, a macro language) | Conditions and plain text macros are in (2026-12-07), nothing beyond: no macro loops, string functions or relocation; anything else is a new decision. |
| Generator emitters are tangled (`lh5801.py` `main()`) | Refactor first, behind the old dialect's own verify, before the second emitter. |
| sharpdx changes a header format or its API | Pinned tag; the round-trip tests fail on drift; one owner for both. |
| A release chain over three repos (cuasm → sharpdx → Calc-U, M4–M7) | Each step pins a tag; sharpdx's `[patch]` keeps one sharpdx in the build; Calc-U's parity test runs before the old decoders go. |
| Release binaries for five platforms must be kept working | the release workflow tests, builds and smoke-tests them on every `-pre` tag; `install.sh` falls back to cargo. |

---

## 13. Decisions (answered 2026-12-06)

| # | Question | Decision |
|---|---|---|
| 1 | Name | `cuasm`, repo `Calc-U-Asm`, debug format `calcu-asm-debug` |
| 2 | PC-1600 far calls | constants that carry a bank (`B3RDSK = 0x4008 @ 3`) + ~~the built-in `farcall`, under `.machine pc1600`~~ one generic `farcall` macro in `PC1600.inc` (changed 2026-12-07) |
| 2b | Cross-bank references | a warning, on by default (`-Wno-cross-bank`) |
| 3 | Where the code lives | its own repo `~/Development/calc-u/Calc-U-Asm` |
| 4 | Licence | GPL-3.0 |
| 5 | How the SDK gets it | `install.sh`: cargo when present, otherwise the SHA-256-checked release binary |
| 6 | Conditional assembly | ~~none: `?=`, `-D` and `.assert` only~~ changed 2026-12-07: conditions (`.if`/`.ifdef` …, evaluated by the loader) and text macros, in M1b, spec first (§3.2, §3.4); `?=`, `-D`, `.assert` stay |
| 7 | 16-character labels | lifted right after M1 (M1b) |
| 8a | ROM source debug info | the comment convention through M3; `.dbg.json` beside each ROM source in ~~M4~~ M7 (2026-12-08) |
| 8b | Emulators link cuasm | ~~yes, in M4: C ABI vendored like sharpdx, for in-app assembly~~ changed 2026-12-08: through `libsharpdx.a` only (decision 21); the decoder in M6, in-app assembly in M7 |
| 9a | Case | lower-case mnemonics, registers and directives everywhere |
| 9b | `$` | always the current address; no `$` hex |
| 9c | Literals | `0x`, `0b`, decimal and chars only; no `%` binary |
| 9d | SC61860 names | the Ref CSV's names only, no sc61 aliases |
| 10 | SC61860 gate | all 47 images |
| 11 | LH5803 | an alias of `lh5801` |
| 12 | Old syntax | converters only, and they stay; the old assemblers are oracles only while their CPU switches, the gates are then frozen into expected files (§8.1), and the cleanup after M3 removes every old toolchain, emitter, listing reader and doc mention, no `--oracles` (changed 2026-12-07) |
| 13 | Loadable files | `.tap` (PC-1403), CE-158 (PC-1500) and PC-1600 headers through sharpdx, the CLI's default output under `.machine`; added 2026-12-06 (§6.1) |
| 13b | sharpdx licence | GPL-3.0 from its next release; cuasm pins that release or later: v0.4.3 (2026-12-07, GPL-3.0-only) |
| 13c | ROM images | outputs with `size=` (ROM extensions, bus ROMs, corpus) stay raw `.bin` |
| 13d | PC-1600 LH5803 code | PC-1500 code, loaded through the CE-158: CE-158 header |
| 14 | The extension's binding | the library in WebAssembly, in memory, with diagnostics while typing and edit and continue over DAP (M1c, M1d); the `cuasm` program only until M1c |
| 15 | Syntax spec | `docs/syntax.md` frozen 2026-12-07 after review (edge cases written down as cuasm behaves; strict 64-bit overflow, constants compared by value); later changes are recorded here |
| 15b | Spec changes after the freeze | 2026-12-07: every path in `.dbg.json` is relative to the `.dbg.json`'s directory; 2026-12-07: conditional assembly (§10) and macros (§11), `hasbank()` and `defined()`, `-D NAME` (M1b spec, approved); 2026-12-07, after a review: `_` in numbers only between two digits (was: anywhere after the first), and clarifications of what cuasm already did (includes read again, `<<` as ·2ⁿ, case-insensitive options and names, the dot in names, `.cpu` before the first *written* byte, `hasbank()` forward references, calls without arguments) |
| 16 | CI and releases | no CI on push; ReleaseIt's `release` with `release.yaml` (preset `cargo`, `dev-X.Y.Z` branches): its `checks` run fmt, clippy, tests, a fuzz minute and gates 0–4 on the Mac; `.github/workflows/release.yml`, triggered by the `-pre` tag, tests and builds 5 platforms, signs and notarizes macOS like sharpdx (`.pkg` too, secrets per `.github/macos-signing.md`), and publishes with `SHA256SUMS` (2026-12-07) |
| 17 | More converters | `--from tasm` (TASM 3.2, `-5801` table) in M2, proven on Jeff Birt's CE-158 and PC-1500 sources (2026-12-07) |
| 18 | Language features | M1e: go to definition, references, hover, include links, jumps into the ROM sources and a `cuasm` language, answered from the library's references through WASM; `.asm` shared with zasm/sdas only until M3 (2026-12-07) |
| 19 | Releases in M1 | cuasm 0.2.0 only when M1 is finished, M1c to M1e included (2026-12-07) |
| 20 | A project's files | only what the user writes is visible (2026-12-07). *Create Debug Project…* asks for the project's name, makes that subfolder with `main.asm` in it; one command (*Create Debug Project Here…* goes). No copy of the machine's include: the extension searches the SDK's `machines/<m>/include/` (a copy beside the source still wins). A `c1403.includeDirs` setting adds folders before the SDK's. No `launch.json`: F5 is "Debug current file". No preset for a program (the bundled one); a ROM extension's preset (the bus ROM plugged in) goes to `.calcu/`, its own `debug:` block deciding what is loaded. PC-1500/1600 keep copying their includes until M2/M3. Build outputs (`.bin`, `.dbg.json`, `.tap`) stay beside the source until M1d, then F5 writes none. Done in SDK `b504d13` |
| 21 | One Rust library, one decoder (2026-12-08) | cuasm owns the only disassembler (M4), with the round-trip invariant; undocumented Z80 under `.cpu z80u`. No `cuasm-ffi`: sharpdx becomes a workspace (`sharpdx`, `sharpdx-ffi`, `sde`), `sharpdx-ffi` feature `asm` exposes cuasm, and Calc-U links only `libsharpdx.a` (M5, M6). sde assembles `.asm` through the cuasm library, never a second assembler (M7). The CLIs may overlap; the logic exists once (assembler in cuasm, headers in sharpdx) |

**Still open:** nothing.

