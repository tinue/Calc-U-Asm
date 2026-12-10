# cuasm syntax

The normative rules, terse. The [manual](manual.md) explains them with examples and covers the command line.

One syntax for every CPU; only mnemonics and operand forms differ. Mnemonics, register names, directives, `.bank`
options (`size=` …) and CPU and machine names are case-insensitive (`.CPU SC61860` is accepted); lower case is the
convention. Symbols and macro names are case-sensitive.

## 1. Lines

```
[label:]… [mnemonic operands | .directive args] [; comment]
NAME = expression [@ bank]             [; comment]
NAME ?= expression                     [; comment]
```

- A **label** ends in a colon, so a mnemonic may start in column 0 and a label may stand alone.
- A **comment** runs from `;` to the end of the line (a `;` inside a string or character literal is not one).
- A **constant** cannot share its line with a label.
- **Identifiers** are `[A-Za-z_][A-Za-z0-9_]*`, any length, with one dot at most: in front for a local name
  (`.loop`) or between a global and a local name (`COPY.loop`, §2). A name that is a register of the current CPU, in any
  case, cannot be defined as a symbol: with register `a`, neither `a` nor `A` can be a label or a constant.
- **A name is defined once.** A label defined again, or a label and a constant of the same name, is an error; a
  constant may only be repeated with the same value (§5).

## 2. Local labels

A name that starts with `.` belongs to the last global label before it: `.loop` after `COPY:` is `COPY.loop`,
and `COPY.loop` reaches it from anywhere. Listings, symbol files and debug info use the full name. A local name
before the first global label is an error. A constant does not start a new scope; `.x = 3` defines the local
constant `Global.x`. A name holds at most one dot: `Global.local`.

## 3. Literals

| Form | Example | |
|---|---|---|
| decimal | `23`, `1_000` | `_` may stand between two digits in every form; `0x_FF`, `1__0` and `100_` are errors |
| hex | `0x7C01` | the only hex form |
| binary | `0b1010_0101` | the only binary form |
| character | `'A'`, `'\n'`, `'\x1B'` | exactly one byte; its value 0..255 |
| string | `"COUNT\0"` | only as a whole `.db` item |

Escapes: `\\ \" \' \0 \n \r \t \xNN`, where `\xNN` takes exactly two hex digits (0x00..0xFF). Characters
and strings are written in printable ASCII (0x20..0x7E); every other byte, `'\xFF'` included, only through an escape.

A string is a `.db` item of its own: `.db "AB", 0` is fine; `"A" + 1`, `.dw "AB"` and `X = "A"` are errors.

`$` is the current address and nothing else. Other assemblers' forms are errors that name cuasm's: `$7C01`, `7C01H`,
`%1010`, `&7C`, sdas `.` for the current address, `<x` and `>x`, `EQU`, `ORG`, `DB`, `defb`, `.ascii` and the like.

## 4. Expressions

64-bit signed, two's complement. Precedence as in C, from high to low:

1. unary `-` `+` `~` `!`
2. `*` `/` `%` (division truncates toward zero)
3. `+` `-`
4. `<<` `>>` (the count must be 0..63; `>>` is arithmetic: it fills with the sign, so `-8 >> 1` is `-4`)
5. `<` `<=` `>` `>=` (0 or 1)
6. `==` `!=` (0 or 1)
7. `&`
8. `^`
9. `|`
10. `&&` (does not evaluate its right side when the left is 0)
11. `||` (does not evaluate its right side when the left is not 0)

`!`, `&&` and `||` also give 0 or 1.
12. `c ? a : b`

Functions: `lo(x)` = `x & 0xFF`, `hi(x)` = `(x >> 8) & 0xFF`, `bank(sym)` (§7); `hasbank(sym)` is 1 when
`bank(sym)` has a value and 0 when the symbol has none (an undefined symbol is still an error; like `bank()` it may
name a symbol defined later, except in a value needed in pass 1, §6); `defined(NAME)`,
`machine(NAME)`, `mem(MODULE)`, `mem1(MODULE)` and `mem2(MODULE)`, only in conditions (§10).

**No silent truncation.** A byte field takes −128..255, a word field −32768..65535; anything else is an error that
names the value and the field. Byte fields are `.db` items, the `.ds` fill, a CPU's byte operands and the key of
`.case`; word fields are `.dw` items, a CPU's word operands and the address of `.case`. Operands a CPU encodes
otherwise have the range its encoding allows, given with the CPU: relative jumps (a distance, not a value), sc61860
`lp` 0..63 and `cal` 0..0x1FFF, lh5801 `vej` (an even 0xC0..0xFE; 0xF8..0xFE are undocumented, §12), z80 `(ix + d)` −128..127, a bit number
0..7, `rst` 0x00, 0x08 … 0x38 and `im` 0..2. `lo()` and `hi()` always give 0..255.

Any result outside the 64-bit range is an error: `x << n` whose value is not x·2ⁿ (so `1 << 63` is an error, since
2⁶³ does not fit, while `-1 << 63`, the most negative value, is fine), `-` of the most negative value, and
`+ - * /` that overflow. Division by zero is an error.

**Forward references** are allowed wherever a value is only needed in pass 2: instruction operands, `.db`, `.dw`,
`.case`, `.assert` and constants. Values needed in pass 1 are the exception (§6).

**`$`** is the address of the start of the statement. In a constant it is the address where the constant is
defined: `LEN = $ - TEXT`.

## 5. Directives

| Directive | Meaning |
|---|---|
| `.cpu NAME` | Once, before the first written byte (§6: `.org`, `.bank` and `.phase` may come before it). `--cpu` can stand in; when both are given they must agree. This build: `none` (data only, little-endian), `sc61860` (big-endian), `lh5801` and its alias `lh5803` (big-endian), `z80` (little-endian; the documented instructions in Zilog's spelling: `ld a, (ix + 0x12)`, `ex af, af'`, `jr nz, .loop`, `in a, (0x40)`; `(ix)` is `(ix + 0)`), `z80u` (the same and the undocumented instructions: `ld a, ixh`, `sll b`, `in (c)`, `out (c), 0`, `rlc (ix + 2), b`, `res 3, (iy - 1), a`; `.cpu z80` refuses them by name, and `ixh`, `ixl`, `iyh`, `iyl` are registers under both. Of an instruction the CPU runs from several opcodes (ED 44 and ED 4C are both `neg`) only one assembles; §12). |
| `.machine NAME [, NAME…]` | The machines the program is for, each one model: `pc1401`, `pc1402`, `pc1403`, `pc1403h`, `pc1421` (with `.cpu sc61860`), `pc1500`, `pc1500a` (with `.cpu lh5801`), `pc1600` (with `.cpu z80` or `z80u`, and with `.cpu lh5801` or `lh5803` for its PC-1500 side; `lh5803` says the program needs the PC-1600). A list, on one line or on several; a name given twice is an error, and every name needs the `.cpu`. Metadata for the tools that load the program (sde chooses the form the machine loads by it; an emulator may check its model), which decide what to do with it; cuasm writes the plain bytes (choosing the loadable file, §9, is not supported at present). Known at once: a condition below it can ask `machine(NAME)` (§10). `--machine` (and the request's `machine`) stands in for every `.machine` of the source. |
| `.mem MODULE [, MODULE…]`, `.mem1 …`, `.mem2 …` | The memory module the program needs in a slot: `.mem` the PC-1500's and PC-1500A's slot, `.mem1` and `.mem2` the PC-1600's slots 1 and 2. Several modules mean any of them; no directive, no module needed. A module is named without its dash: `.mem` takes `ce151`, `ce155`, `ce161`, `ce1638`, `ce163f`; `.mem1` those and `ce1600m`; `.mem2` `ce161`, `ce1638`, `ce163f`, `ce1600m`, `ce1601m`, `superramr4`, `cus256` (the modules the emulators know). A slot directive needs a `.machine` that has the slot. Metadata only, like `.machine`: cuasm checks the names and passes them on. `--mem`, `--mem1`, `--mem2` (and the request's `mem`, `mem1`, `mem2`) stand in for a slot's directives, `none` for no module. Known at once: `mem(MODULE)`, `mem1(…)`, `mem2(…)` (§10). |
| `.entry ADDR` | Once: metadata, the program's start address for tools such as `sde`, which put it into the header they make (cuasm writes no header at present; what follows describes the loadable files of §9). The run address the loadable file's header carries, so the machine starts the program after loading it (CE-158 and PC-1600 file). 0..0xFFFF. Without it the header says no auto-start (`0xFFFF`; in the PC-1600 file the load bank's `FFFF`). With `.machine pc1403` it is metadata only, the program's start address for tools such as `sde`'s "CALL &XXXX" hint: the tape has no run address, so its bytes do not change. A warning without `.machine`. With several outputs it goes into the one that holds the address (and, when ADDR is a symbol with a bank, whose `number=` is that bank). |
| `.usage "TEXT"` | One line of how to start the program once it is loaded, for tools such as `sde`, which show it after a `put`: `.usage "X=[number of passes]: CALL &{ENTRY},X"`. Metadata only: no output holds it, under any `.machine`. It may repeat: each is one line, in source order. `{expr}` is a value, any expression, evaluated in pass 2 (forward references allowed) and written in upper-case hex with at least 4 digits and no prefix (the text writes the `&`); `{expr:d}` writes it in decimal; `{{` and `}}` are braces. A negative value in hex is an error. A warning without `.machine`. |
| `.breakpoint ADDR [, ADDR…]` | Metadata: addresses where a debugger stops, each once (Calc-U's debugger sets them at the load and removes each when it is hit). 0..0xFFFF each, forward references allowed; it may repeat. No output holds them, under any `.machine`; the debug info lists them in source order (§9), with `bank()` of a bare symbol that has one. |
| `.org ADDR` | Sets the location counter and the place in the current output. Forward leaves a gap the output's fill byte closes; backward into bytes already written is an error, into a gap is allowed. 0..0xFFFF. |
| `.bank NAME [, size=N] [, base=A] [, fill=B] [, number=K]` | Starts or continues an output with its own address space (§6). |
| `.phase ADDR` / `.dephase` | Assemble for run address ADDR while the bytes continue at the load position. No `.org` or `.bank` inside. |
| `.include "file"` | Text include, nested. A file included again is read and assembled again (its constants may repeat, §5); a file that includes itself, directly or through others still open, is an error. Looked up beside the including file, then in `-I` folders, then among the built-in includes (below). |
| `.incbin "file" [, offset [, len]]` | The file's bytes. |
| `.db` (`.byte`) | Bytes: a comma-separated list of at least one item; each an expression (a byte field) or a string. |
| `.dw` (`.word`) | 16-bit words in the CPU's byte order: a comma-separated list of at least one expression. |
| `.ds N [, fill]` | N bytes of `fill` (default: the output's fill byte). They count as written. |
| `.case K, ADDR` | sc61860 only (an error with any other CPU): a jump-table entry, byte K then the big-endian word ADDR. |
| `.assert expr [, "message"]` | An error when expr is 0, checked in pass 2. |
| `.if EXPR`, `.elif EXPR`, `.else`, `.endif` | Conditional assembly (§10). |
| `.ifdef NAME`, `.ifndef NAME` | The same, on whether NAME is defined (§10). |
| `.macro NAME [param, …]` … `.endm` | A macro definition (§11). |
| `NAME = expr [@ bank]` | A constant, optionally with a bank (§7). `bank` is an expression whose value is the bank number, not a `.bank` name. |
| `NAME ?= expr` | A constant whose value `-D NAME=value` replaces. It takes no `@ bank`. |

A constant may be defined again with the same value (an include read twice); another value is an error. Values are
compared once evaluated, so `A = B + 1` twice is fine wherever `B` is defined, and so is `A = 3` after `A = 1 + 2`.
`-D NAME=…` for a constant defined with `=` is an error; a `-D` no `?=` uses is a warning.

**Built-in includes.** cuasm holds the machines' include files: `PC1403.inc`; `PC1500.inc`, `PC1500-A01.inc`,
`PC1500-A03.inc`, `PC1500-A04.inc`, `CE150.inc`, `CE158.inc`; `PC1600.inc`, `PC1600-NEW.inc`, `PC1600-OLD.inc`,
`PC1600-LH5803.inc`, `PC1600-LH5803-NEW.inc`, `PC1600-LH5803-OLD.inc` (the ROMs' names, as Calc-U-SDK has them in
`machines/*/include/`). An `.include` of a bare file name that neither the including file's folder nor a `-I`
folder holds takes the built-in file of that name, the name compared without case. Its path, in messages and the
debug info, is `<cuasm>/NAME.inc`: no file system's. `.incbin` takes no built-in file.

Not in the language: macro loops (`.rept`, `.irp`), `.area`, `.globl`, relocation, `.end`, `.list`/`.nolist`, `.align`.

## 6. Outputs, banks and phases

- Without `.bank`, everything goes to the main output: `cuasm X.asm` writes `X.bin`.
- `.bank NAME` starts an output with its own address space, written to `X-NAME.bin` (or `-o NAME=file`).
  A later `.bank NAME` continues it; options given again must be the same. A new bank's location counter starts at
  `base=`, else 0.
- An output starts at `base=`, else at its lowest written byte, and ends at `start + size=`, else after its highest
  written byte. Gaps take the fill byte (default 0xFF).
- An output with no bytes and no `size=` is not written.

**Rules at the edges.**

- `.org` may set any address 0..0xFFFF, also inside a bank. What must lie inside the output are the **bytes**: a byte
  below `base=` or at `base + size` or beyond is an error, reported at the statement that writes it.
- **Written** bytes are those of instructions, `.db`, `.dw`, `.ds`, `.incbin` and `.case`. Gaps are filled only when
  the output is written, so a fill byte never counts as written: a backward `.org` may put bytes into any gap,
  never onto a written byte. Written ranges are kept per output, by load address.
- `.phase RUN` … `.dephase`: labels and `$` use RUN, the bytes stay where they are (the load position). Listings
  show `load>run`; the debug info records the phase. Inside a phase, `.org`, `.bank` and another `.phase` are
  errors, so a phase lies in one output and is never nested. `.dephase` without `.phase`, and a `.phase` still
  open at the end of the source, are errors.
- **Cross-bank references.** An instruction that names a label of another output gets a warning when the two
  outputs' address ranges overlap (`-Wno-cross-bank` turns it off). An output's range is the one above, from its
  start to its end, known once pass 1 has placed every byte. The main output takes part like a bank (named `main`
  in the warning). Only labels count: constants, with or without `@ bank`, data and `bank(…)` do not warn.

**Values needed in pass 1** (`.org`, `.ds` count, `.bank` options, `.phase`, `.incbin` offset and length) must come
from constants and labels defined *before* the statement.

## 7. Banks of symbols

A constant can carry a bank: `B3RDSK = 0x4008 @ 3`, and `bank(B3RDSK)` is 3. A label's bank is the `number=` of
its `.bank`: `.bank B08, number=8` makes `bank(label)` 8. `bank()` of a symbol without one is an error.
Listings show banked values as `3:4008`.

## 8. Diagnostics

`file:line:col: error|warning|note: message`, then the source line and a caret; notes follow the same way
("first defined here"). Errors do not stop the run; up to 100 are reported (`--max-errors`). They are sorted by
their place in the source as assembled: an included file's lines stand where it is included (where it is included
twice, its first place counts), and diagnostics without a place come last. The exit code is 1 on any error, and then
nothing is written.

**In a macro expansion** a diagnostic is placed at the call line, in the source as written (the caret under the
call), with one note per level: `in macro NAME` at the body line, then `called from macro OUTER` for each enclosing
call. Notes it has anyway ("first defined here") are placed the same way. It sorts by the call line.

## 9. Output files

> **Loadable files are not supported at present.** cuasm writes each output as its plain bytes, `X.bin` and
> `X-BANK.bin`, whatever the `.machine`; `sde` makes the form the machine loads (`sde put X.asm`, or
> `sde convert -d MACHINE --start-address A X.bin`). `-f load` and `--name` are errors that say so; `-f bin` and
> `--raw` are accepted and change nothing. The rows and paragraphs marked *Not supported at present* describe the
> loadable files as cuasm wrote them, kept for when the support returns.

| File | Option | Content |
|---|---|---|
| `X.bin`, `X-BANK.bin` | always | the bytes of each output, gaps filled |
| `X.tap`, `X-BANK.tap` | with `.machine pc1401` … `pc1421`, `-f load` | *Not supported at present.* the loadable file: a `CSAVE M` tape image (name, start address, the bytes with their checksums), built by sharpdx |
| `X.ce158.bin`, `X-BANK.ce158.bin` | with `.machine pc1500`, `pc1500a` (or `pc1600` and `.cpu lh5801`/`lh5803`), `-f load` | *Not supported at present.* the loadable file: the CE-158's 27-byte header (name, start address, length, run address from `.entry`) and the bytes, built by sharpdx; what `sde put` sends |
| `X.pc1600.bin`, `X-BANK.pc1600.bin` | with `.machine pc1600` and `.cpu z80` or `z80u`, `-f load` | *Not supported at present.* the loadable file: the PC-1600's 16-byte header (length, start and run address of 24 bits with the bank in the top byte; no name) and the bytes, built by sharpdx; what `sde put` sends. The load bank is the output's `number=` (0 without one, at most 255); the run bank is `bank()` of the `.entry` symbol, else the load bank |
| `X.lst` | `--list` | every source line with address and bytes (4 per row), includes and banks marked, skipped lines and macro expansions shown (§10, §11), symbols by name and by value |
| `X.sym` | `--sym` | `.SYMBOLS:` then `HHHH name` per symbol in 0..FFFF, by address (the format Calc-U reads); see below |
| `X.dbg.json` | `--debug` | `calcu-asm-debug` version 1, below |

**Which files.** *Not supported at present.* With a `.machine`, each output is written as its loadable file; an output with `size=` is a ROM
image and stays a plain `.bin`. `-f bin`, `-f load` or `-f bin,load` choose for every output, and `--raw` is
`-f bin`. `-f load` without `.machine` is an error. `--debug` always writes the plain file too, because the debug
info names it. A loadable file keeps its extension: `-o FILE` chooses the name in front of it (`-o w.bin` gives
`w.tap`), and an `-o` that already ends in it names the loadable file, the plain file then getting `.bin`.

**The name.** *Not supported at present.* The name in a loadable file's header is `--name NAME`, else the source's stem, in upper case. A PC-1403 tape
name holds at most 7 characters of the PC-1403 character set: a longer name is cut with a warning, any other
character is an error. A CE-158 file name holds at most 16 characters of printable ASCII: a longer name is cut
with a warning, any other character is an error. The PC-1600 file's header has no name.

`calcu-asm-debug` version 1:

```json
{
  "format": "calcu-asm-debug", "version": 1, "tool": "cuasm 0.1.0", "cpu": "none",
  "machines": ["pc1500", "pc1500a"], "mem": {"mem": ["ce161"]}, "entry": null, "entry_bank": null, "usage": [],
  "breakpoints": [],
  "sources": [{"id": 0, "path": "COUNT.asm", "md5": "…"}],
  "outputs": [{"bank": null, "number": null, "file": "COUNT.bin", "start": 32816, "size": 52, "md5": "…"}],
  "lines_fields": ["output", "run_addr", "len", "source", "line", "col"],
  "lines": [[0, 32816, 1, 0, 18, 9]],
  "phases": [{"output": 0, "load": 34900, "run": 31488, "size": 40}],
  "symbols": [{"name": "START", "value": 32816, "bank": null, "output": 0, "kind": "label", "source": 0, "line": 18}]
}
```

- `machines`, `mem`, `entry`, `entry_bank`, `usage` and `breakpoints` are the program's metadata (§5), for a reader that has only
  this record: the `.machine` names in order (`[]` without one), the modules of each slot directive given
  (`mem`, `mem1`, `mem2`), `.entry` and `bank()` of its symbol (or `null`), the `.usage` lines with their values, the `.breakpoint` addresses (`[{"value", "bank"}]`, `bank` the
  `bank()` of a bare symbol, else `null`). They came after version 1's first readers: a record without them says nothing about them.
- `lines` has one entry per source line that produced bytes; `line` and `col` are 1-based, `col` is the column of
  the mnemonic or directive. A macro call's expansion maps to the call line (the outermost call, `col` of the
  macro name): one entry per run of adjacent bytes in one output, normally one per call, so a debugger steps over a
  call like one instruction. Skipped lines (§10) map nothing.
- Symbols defined in a macro expansion carry the call line's `source` and `line`.
- `symbols[].kind` is `label`, `local` or `const`; `output` is set for labels; `bank` is the number of §7,
  `null` for a symbol without one (a label in an output without `number=`, a constant without `@`).
- *Not supported at present.* `outputs[].loadable` is present when a loadable file was written beside the
  output: `{"file", "format", "header_len"}`. `format` is `pc1403-tap`, `ce158` or `pc1600`; `header_len` is the
  length of a header in front of the unchanged bytes, `null` for the tape, whose checksums are interleaved.
- `phases` has one record per `.phase` … `.dephase`: the output, the load and run address of its first byte, and
  its `size` in bytes. Two phases give two records.

`X.sym` lists every label, local label (by its full name `Global.local`) and constant whose value is 0..0xFFFF,
sorted by value and then by name; other values are left out. The format has no bank: symbols of different banks at
the same address each get their line, and the bank is in the debug info.
- Every path in it (`sources[].path`, `outputs[].file`, `outputs[].loadable.file`) is relative to the directory of
  the `.dbg.json`, so a reader finds the files from that file alone, wherever the assembler ran. A source on another
  root (another drive) keeps its absolute path.

## 10. Conditional assembly

```
        .if     EXPR            ; or .ifdef NAME, .ifndef NAME
        …
        .elif   EXPR            ; any number of them
        …
        .else                   ; at most one, the last branch
        …
        .endif
```

- **When.** Conditions are decided while the source is read, line by line, before pass 1. A line in a branch not
  taken (a *skipped* line) does not exist for the rest of the assembler: no bytes, no symbols, no `.include`, no
  macro definition or call, no diagnostics. Skipped lines are not parsed; only their first word is looked at, to
  follow the nesting.
- **What a condition may use:** numbers, characters, the operators and functions of §4 (`bank()` of a constant),
  constants defined **above** the line, and names given with `-D`. A value is true when it is not 0. Errors:
  - a name not defined above the line ("`X` is not defined above this line; `.ifdef X` tests whether it is"):
    defined later does not count;
  - a label, also through a constant whose value needs one: a label's address is known only after the conditions
    are decided (a check on addresses is an `.assert`);
  - `$`.
- **`-D NAME=value`** (and `-D NAME`, which is `NAME=1`) reaches conditions even without a `NAME ?=`; with one, the
  condition sees the `-D` value, as everything does. A `-D` that only a condition reads counts as used. Outside
  conditions nothing changes: an operand needs the `?=`.
- **`.ifdef NAME` / `.ifndef NAME`** test whether NAME is a symbol (label, constant, or `.x` in the current scope)
  defined above, or given with `-D`. `defined(NAME)` is the same test as a value, so conditions combine:
  `.if defined(A) && !defined(B)`. Macro names are not symbols.
- **`machine(NAME)`** is 1 when a `.machine` above names NAME, **`mem(MODULE)`**, `mem1(MODULE)` and
  `mem2(MODULE)` when the slot's directive above names MODULE (§5); a name that is no machine, or no module of the
  slot, is an error. So the placement can follow from the setting the source names:
  ```asm
          .machine pc1500             ; or pc1500a
          .mem     ce161              ; none without a module; or ce155, ce163f
          .if      machine(pc1500a)
          .org     0x7C01             ; the PC-1500A's machine-code area
          .elif    mem(ce161)
          .org     0x00C5
          .else
          .org     0x40C5
          .endif
  ```
- **`.elif`** is evaluated only when no branch before it was taken; in a skipped block nothing is evaluated. When a
  condition has an error, no branch of its `.if` is taken.
- **Form.** A condition directive stands alone: no label on its line. Nesting has no limit.
- **Balance.** An `.if` is closed in the file that opens it (an include, the main source) and, in a macro, in the
  same body. Errors: `.elif`, `.else` or `.endif` without `.if`; `.elif` or `.else` after `.else`; an `.if` still
  open at the end of its file.
- **Anything may be conditional:** instructions, data, labels, constants (`?=` too), `.org`, `.bank`, `.phase`,
  `.cpu`, `.machine`, `.include`, macro definitions and calls. Two branches may define the same name.

Listing: a skipped line shows `skip` in the address column. A condition line shows its value, `=1` or `=0`, in the
bytes column (blank when it was not evaluated).

## 11. Macros

```
        .macro  NAME [param {, param}]
        …body…
        .endm

        NAME    [arg {, arg}]
```

**Definition.**

- `NAME` is a name without a dot. It may not be a mnemonic or a register of the current CPU, in any case (checked
  at the definition and, for macros defined before it, at `.cpu`). Macro names are case-sensitive and kept apart
  from symbols: a macro and a constant may share a name.
- Parameters are distinct names without a dot, not registers or mnemonics of the current CPU.
- The body is every line up to `.endm`, kept as text. Its lines are lexed at the definition (a lexer error is
  reported there), and these are errors: a `.macro` in a body (no nested definitions), an `.include` in a body,
  condition directives that do not balance within the body, a label on the `.macro` or `.endm` line, a `.macro`
  without `.endm` in the same file, an `.endm` without `.macro`.
- A macro exists from its definition on, in every file. A call above the definition is an error that names it.
- Defining a macro again with the same parameters and the same body text is allowed (an include read twice); a
  different definition is an error. There is no way to remove a macro.

**Call.** A statement whose word is a macro name: `[label:] NAME args`. A label on the call line gets the address
where the expansion starts. `NAME = …` is a constant, never a call.

- **Arguments** are the text after the name up to the comment, split at the commas that are not inside `( )`, a
  string or a character literal, each trimmed. There must be one per parameter; an empty argument is an error. A macro without parameters is called with
  nothing after its name (`F`); `F ,` and `F a,` are errors.
- **Local names in an argument** are made full at the call: `.loop`, passed in the scope of `COPY`, arrives as
  `COPY.loop`.

**Expansion.** Each body line, with every parameter replaced by its argument, is read as if it stood in place of
the call.

- Replacement is by whole names, outside strings, character literals and comments, and it is plain text: write
  `(n)` in the body where precedence matters (`.db (n) * 2`). A `Global.local` name is not replaced. The one place
  inside a string: the `{…}` values of a `.usage` text (`.usage "CALL &{at}"`).
- **Locals.** In a body, a `.name` (label or constant) belongs to the expansion, not to the caller's scope. Its full
  name is `NAME#N.name`, where N counts the expansions of that macro from 1 in the order of assembly; listings,
  `.sym` and debug info show it so. Any other label in a body is an ordinary label: a second expansion that
  defines it again is an error. An expansion does not change the caller's scope.
- Conditions in a body are decided at each expansion and can test the arguments (constants and `-D` only).
- `$` in an expanded statement is the address of that statement.
- A body may call macros (looked up when it is expanded), nested up to 32 deep. A macro that calls itself, directly
  or through others, is an error. Expansions that grow beyond 1,000,000 lines in all are an error.

Listing: the call line shows its address; the expanded lines follow it without a line number, with address and
bytes, the text after a `+` per level of nesting. A definition is listed as written, without addresses.

Example, the PC-1600's far call:

```asm
        .macro  farcall target
        .assert hasbank(target), "farcall needs a constant with a bank: use call"
        rst     0x20
        .db     hasbank(target) ? bank(target) : 0      ; one error, not two
        .dw     target
        .endm

B3RDSK  = 0x4008 @ 3
        farcall B3RDSK          ; E7 03 08 40
```

## 12. Disassembler

The library's decoder (`cuasm::disasm`) reads machine code from the same tables the assembler encodes with and
writes it in this syntax; `cuasm disasm` runs it over a binary image (`cuasm --help`).

**The invariant.** `decode(cpu, addr, bytes)` gives one instruction (`Insn`: mnemonic, operands, length, bytes,
control flow, static target, `undoc`, `data`), or `Need(n)` when `bytes` ends before it does. `render(cpu, &insn,
names)` writes it, and the text assembles under the same `.cpu`, at the same address, to the same bytes:
`assemble(render(decode(b))) == b[..len]`. Whatever would not is written as its bytes with the instruction in a
comment, `.db 0xED, 0x4C ; neg` (`data` set; `; unknown opcode` when there is none):

| CPU | Written as `.db` | Why |
|---|---|---|
| `sc61860` | an unknown opcode; an alternative opcode of a mnemonic (`nopw` CD, `liih` 73, …) | the assembler writes each mnemonic with one opcode |
| `lh5801`, `lh5803` | an unknown opcode; a backward branch over 0 bytes (`9E 00`) | the assembler picks a branch's direction from its target, and a 0-byte branch goes forward |
| `z80`, `z80u` | a duplicate opcode (ED 4C, a second `neg`; the ED copies of `retn`, `im`, `ld (nn), hl`, `ld hl, (nn)`; the DD/FD CB copies of `bit`) | one opcode per instruction assembles |
| `z80` | an undocumented instruction (`ld a, ixh` …) | only `.cpu z80u` assembles it |
| `z80`, `z80u` | DD or FD before an opcode without an index form: `.db 0xDD`, then the opcode alone; ED before an opcode outside the set: both bytes | the CPU ignores the prefix (or runs the two bytes as a no-op); no mnemonic writes them |
| `none` | every byte | |

`undoc` marks an undocumented instruction (it runs, but no manual lists it): under `z80u`, and the LH5801's V-register
rows and its vector calls `vej 0xF8` … `vej 0xFE` (calls through FFF8 … FFFE, after Jeff Birt's opcode tables), it is
still an instruction that assembles.

**Spellings.** Bytes are `0xNN`, words and addresses `0xNNNN` (upper-case digits); a bit number, `im`'s mode, the
count of `ptc` and the `0` of `out (c), 0` are decimal. Z80: `(ix + 0x00)`, `(iy - 0x01)` (the sign and the
distance; an index without a displacement is never printed as `(ix)`), ports `(0x40)`. LH5801: ME1 `#(0xF00A)`,
vectors `vej 0xC0`. A relative jump prints its target address; one that wraps around the address space prints the
target as it lies outside 0..0xFFFF (`jr -0x6E` at 0x0010), which assembles to the same bytes. SC61860 relative
jumps keep their opcode's direction (`jrnzm 0x3FFE`, `jrnzp 0x4003`), not the direction-free `jrnz`, so they
reassemble whatever the distance; LH5801 branches are printed without a direction (`bch 0x4004`), as the assembler
chooses it.

**SC61860 jump tables.** A linear decode cannot tell the `.case` entries after `dtc` from code, so it decodes
them as instructions. A caller that knows where a table is (a tracer, the `ptc` before it, whose count gives the
number of entries) decodes each 3-byte entry with `decode_case(addr, bytes)`: `.case 0x41, HANDLER`.

**Names.** `render` prints a word by name where the names (`Names`: a closure, a map or `NoNames`) give one: jump
and call targets, 16-bit immediates, absolute addresses, `.case` addresses; and a Z80 port where `Names::port`
gives one (`out (P_CGC), a`; the closures and maps give none). It never names a byte immediate or an LH5801 ME1
address (another address space). The name must be a symbol the assembling source defines.
`cuasm disasm --names FILE` reads the names from a `.sym`, a `.dbg.json` or a cuasm source (assembled; locals are
left out, as are names that are registers of the CPU). When a value has several names, the kind and the width the
source writes a constant's value with choose: `0x15` (up to 2 hex or 8 binary digits, or a character) is written
as a byte, `0x0015` (3–4 hex or 9–16 binary digits) as a word, a decimal number or an expression has no width.
A word takes a label first, then a constant written as a word, one without a width, one written as a byte; a Z80
port takes a constant written as a byte, one without a width, one written as a word, and never a label. So
`EXROMCAL = 0x0015` names `call 0x0015` and `P_SERU = 0x15` names `out (0x15), a`. Among equals the first one read
wins, in the order of the files. A `.sym` does not tell labels from constants (its names count as labels) and a
`.dbg.json` does not say how a value is written (its constants have no width): neither names a port. The text defines what it uses: `NAME = 0x…` for a name outside the range or inside an instruction,
`NAME:` lines for the others.
