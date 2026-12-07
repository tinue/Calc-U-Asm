# cuasm syntax

*Frozen 2026-12-07 after review. A change to what is written here is a decision of its own, recorded in PLAN.md
§13. Features PLAN.md has already decided (the later CPUs, `.machine` and `.entry`, loadable files) are added here
when they are built.*

One syntax for every CPU; only mnemonics and operand forms differ. Mnemonics, register names and directives are
case-insensitive and written in lower case; symbols are case-sensitive.

## 1. Lines

```
[label:]… [mnemonic operands | .directive args] [; comment]
NAME = expression [@ bank]             [; comment]
NAME ?= expression                     [; comment]
```

- A **label** ends in a colon, so a mnemonic may start in column 0 and a label may stand alone.
- A **comment** runs from `;` to the end of the line (a `;` inside a string or character literal is not one).
- A **constant** cannot share its line with a label.
- **Identifiers** are `[A-Za-z_][A-Za-z0-9_]*`, any length. A name that is a register of the current CPU, in any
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
| decimal | `23`, `1_000` | `_` may separate digits in every form |
| hex | `0x7C01` | the only hex form |
| binary | `0b1010_0101` | the only binary form |
| character | `'A'`, `'\n'`, `'\x1B'` | exactly one byte; its value 0..255 |
| string | `"COUNT\0"` | only as a whole `.db` item |

Escapes: `\\ \" \' \0 \n \r \t \xNN`, where `\xNN` takes exactly two hex digits (0x00..0xFF). Characters
and strings are written in printable ASCII (0x20..0x7E); every other byte, `'\xFF'` included, only through an escape.

A string is a `.db` item of its own: `.db "AB", 0` is fine; `"A" + 1`, `.dw "AB"` and `X = "A"` are errors.

`$` is the current address and nothing else. The old forms are errors that name the new one: `$7C01`, `7C01H`,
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

Functions: `lo(x)` = `x & 0xFF`, `hi(x)` = `(x >> 8) & 0xFF`, `bank(sym)` (§7).

**No silent truncation.** A byte field takes −128..255, a word field −32768..65535; anything else is an error that
names the value and the field. Byte fields are `.db` items, the `.ds` fill, a CPU's byte operands and the key of
`.case`; word fields are `.dw` items, a CPU's word operands and the address of `.case`. Operands a CPU encodes
otherwise have the range its encoding allows, given with the CPU: relative jumps (a distance, not a value), sc61860
`lp` 0..63 and `cal` 0..0x1FFF, and so on. `lo()` and `hi()` always give 0..255.

Any result outside the 64-bit range is an error: `<<` that loses bits (`1 << 63` included), `-` of the most
negative value, and `+ - * /` that overflow. Division by zero is an error.

**Forward references** are allowed wherever a value is only needed in pass 2: instruction operands, `.db`, `.dw`,
`.case`, `.assert` and constants. Values needed in pass 1 are the exception (§6).

**`$`** is the address of the start of the statement. In a constant it is the address where the constant is
defined: `LEN = $ - TEXT`.

## 5. Directives

| Directive | Meaning |
|---|---|
| `.cpu NAME` | Once, before the first byte. `--cpu` can stand in; when both are given they must agree. This build: `none` (data only, little-endian), `sc61860` (big-endian). Planned: `lh5801`, `lh5803` (M2), `z80` (M3). |
| `.machine NAME` | The target machine, once; it needs its CPU. It chooses the loadable file (§9) and the machine's fixed pseudo-instructions. This build: `pc1403` (with `.cpu sc61860`). Planned: `pc1500` (M2); `pc1600` (M3), which enables `farcall`. |
| `.org ADDR` | Sets the location counter and the place in the current output. Forward leaves a gap the output's fill byte closes; backward into bytes already written is an error, into a gap is allowed. 0..0xFFFF. |
| `.bank NAME [, size=N] [, base=A] [, fill=B] [, number=K]` | Starts or continues an output with its own address space (§6). |
| `.phase ADDR` / `.dephase` | Assemble for run address ADDR while the bytes continue at the load position. No `.org` or `.bank` inside. |
| `.include "file"` | Text include, nested; a cycle is an error. Looked up beside the including file, then in `-I` folders. |
| `.incbin "file" [, offset [, len]]` | The file's bytes. |
| `.db` (`.byte`) | Bytes: a comma-separated list of at least one item; each an expression (a byte field) or a string. |
| `.dw` (`.word`) | 16-bit words in the CPU's byte order: a comma-separated list of at least one expression. |
| `.ds N [, fill]` | N bytes of `fill` (default: the output's fill byte). They count as written. |
| `.case K, ADDR` | sc61860 only (an error with any other CPU): a jump-table entry, byte K then the big-endian word ADDR. |
| `.assert expr [, "message"]` | An error when expr is 0, checked in pass 2. |
| `NAME = expr [@ bank]` | A constant, optionally with a bank (§7). `bank` is an expression whose value is the bank number, not a `.bank` name. |
| `NAME ?= expr` | A constant whose value `-D NAME=value` replaces. It takes no `@ bank`. |

A constant may be defined again with the same value (an include read twice); another value is an error. Values are
compared once evaluated, so `A = B + 1` twice is fine wherever `B` is defined, and so is `A = 3` after `A = 1 + 2`.
`-D NAME=…` for a constant defined with `=` is an error; a `-D` no `?=` uses is a warning.

Not in the language: `.if`/`.else`, macros, `.area`, `.globl`, relocation, `.end`, `.list`/`.nolist`, `.align`.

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
their place in the source as assembled: an included file's lines stand where it is included (a file included again
by the same path is read once, §5), and diagnostics without a place come last. The exit code is 1 on any error, and then nothing is written.

## 9. Output files

| File | Option | Content |
|---|---|---|
| `X.bin`, `X-BANK.bin` | without `.machine`, `-f bin`, `--raw` | the bytes of each output, gaps filled |
| `X.tap`, `X-BANK.tap` | with `.machine pc1403`, `-f load` | the loadable file: a `CSAVE M` tape image (name, start address, the bytes with their checksums), built by sharpdx |
| `X.lst` | `--list` | every source line with address and bytes (4 per row), includes and banks marked, symbols by name and by value |
| `X.sym` | `--sym` | `.SYMBOLS:` then `HHHH name` per symbol in 0..FFFF, by address (the format Calc-U reads); see below |
| `X.dbg.json` | `--debug` | `calcu-asm-debug` version 1, below |

**Which files.** With a `.machine`, each output is written as its loadable file; an output with `size=` is a ROM
image and stays a plain `.bin`. `-f bin`, `-f load` or `-f bin,load` choose for every output, and `--raw` is
`-f bin`. `-f load` without `.machine` is an error. `--debug` always writes the plain file too, because the debug
info names it. A loadable file keeps its extension: `-o FILE` chooses the name in front of it (`-o w.bin` gives
`w.tap`), and an `-o` that already ends in it names the loadable file, the plain file then getting `.bin`.

**The name** in a loadable file's header is `--name NAME`, else the source's stem, in upper case. A PC-1403 tape
name holds at most 7 characters of the PC-1403 character set: a longer name is cut with a warning, any other
character is an error.

`calcu-asm-debug` version 1:

```json
{
  "format": "calcu-asm-debug", "version": 1, "tool": "cuasm 0.1.0", "cpu": "none",
  "sources": [{"id": 0, "path": "COUNT.asm", "md5": "…"}],
  "outputs": [{"bank": null, "number": null, "file": "COUNT.bin", "start": 32816, "size": 52, "md5": "…"}],
  "lines_fields": ["output", "run_addr", "len", "source", "line", "col"],
  "lines": [[0, 32816, 1, 0, 18, 9]],
  "phases": [{"output": 0, "load": 34900, "run": 31488, "size": 40}],
  "symbols": [{"name": "START", "value": 32816, "bank": null, "output": 0, "kind": "label", "source": 0, "line": 18}]
}
```

- `lines` has one entry per source line that produced bytes; `line` and `col` are 1-based, `col` is the column of
  the mnemonic or directive.
- `symbols[].kind` is `label`, `local` or `const`; `output` is set for labels; `bank` is the number of §7,
  `null` for a symbol without one (a label in an output without `number=`, a constant without `@`).
- `outputs[].loadable` is present when a loadable file was written beside the output: `{"file", "format",
  "header_len"}`. `format` is `pc1403-tap`; `header_len` is the length of a header in front of the unchanged bytes,
  `null` for the tape, whose checksums are interleaved.
- `phases` has one record per `.phase` … `.dephase`: the output, the load and run address of its first byte, and
  its `size` in bytes. Two phases give two records.

`X.sym` lists every label, local label (by its full name `Global.local`) and constant whose value is 0..0xFFFF,
sorted by value and then by name; other values are left out. The format has no bank: symbols of different banks at
the same address each get their line, and the bank is in the debug info.
- Every path in it (`sources[].path`, `outputs[].file`, `outputs[].loadable.file`) is relative to the directory of
  the `.dbg.json`, so a reader finds the files from that file alone, wherever the assembler ran. A source on another
  root (another drive) keeps its absolute path.
