# cuasm syntax

*Draft for review (M0, 2026-12-06). Once reviewed it is frozen: a change after that is a decision of its own. Points
that go beyond PLAN.md §2–§3 are marked **(M0)**.*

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
- **Identifiers** are `[A-Za-z_][A-Za-z0-9_]*`, any length. A name that is a register of the current CPU cannot
  be defined as a symbol.

## 2. Local labels

A name that starts with `.` belongs to the last global label before it: `.loop` after `COPY:` is `COPY.loop`,
and `COPY.loop` reaches it from anywhere. Listings, symbol files and debug info use the full name. A local name
before the first global label is an error. A constant does not start a new scope; `.x = 3` defines the local
constant `Global.x`. **(M0)** A name holds at most one dot: `Global.local`.

## 3. Literals

| Form | Example | |
|---|---|---|
| decimal | `23`, `1_000` | `_` may separate digits in every form |
| hex | `0x7C01` | the only hex form |
| binary | `0b1010_0101` | the only binary form |
| character | `'A'`, `'\n'`, `'\x1B'` | the byte's value |
| string | `"COUNT\0"` | only as a whole `.db` item |

Escapes: `\\ \" \' \0 \n \r \t \xNN`. Other than through escapes, literals hold printable ASCII only.

`$` is the current address and nothing else. The old forms are errors that name the new one: `$7C01`, `7C01H`,
`%1010`, `&7C`, sdas `.` for the current address, `<x` and `>x`, `EQU`, `ORG`, `DB`, `defb`, `.ascii` and the like.

## 4. Expressions

64-bit signed. Precedence as in C, from high to low:

1. unary `-` `+` `~` `!`
2. `*` `/` `%` (division truncates toward zero)
3. `+` `-`
4. `<<` `>>` (arithmetic; the count must be 0..63)
5. `<` `<=` `>` `>=`
6. `==` `!=`
7. `&`
8. `^`
9. `|`
10. `&&` (does not evaluate its right side when the left is 0)
11. `||` (does not evaluate its right side when the left is not 0)
12. `c ? a : b`

Functions: `lo(x)` = `x & 0xFF`, `hi(x)` = `(x >> 8) & 0xFF`, `bank(sym)` (§7).

**No silent truncation.** A byte field takes −128..255, a word field −32768..65535; anything else is an error that
names the value and the field. Overflow of the 64-bit arithmetic and division by zero are errors.

**`$`** is the address of the start of the statement. In a constant it is the address where the constant is
defined: `LEN = $ - TEXT`.

## 5. Directives

| Directive | Meaning |
|---|---|
| `.cpu NAME` | Once, before the first byte. `--cpu` can stand in; when both are given they must agree. This build: `none` (data only, little-endian **(M0)**), `sc61860` (big-endian). Planned: `lh5801`, `lh5803` (M2), `z80` (M3). |
| `.machine NAME` | A machine's fixed pseudo-instructions. `pc1600` (with `.cpu z80`) enables `farcall` (M3). |
| `.org ADDR` | Sets the location counter and the place in the current output. Forward leaves a gap the output's fill byte closes; backward into bytes already written is an error, into a gap is allowed. 0..0xFFFF. |
| `.bank NAME [, size=N] [, base=A] [, fill=B] [, number=K]` | Starts or continues an output with its own address space (§6). |
| `.phase ADDR` / `.dephase` | Assemble for run address ADDR while the bytes continue at the load position. No `.org` or `.bank` inside. |
| `.include "file"` | Text include, nested; a cycle is an error. Looked up beside the including file, then in `-I` folders. |
| `.incbin "file" [, offset [, len]]` | The file's bytes. |
| `.db` (`.byte`) | Bytes: expressions, characters, strings. |
| `.dw` (`.word`) | 16-bit words in the CPU's byte order. |
| `.ds N [, fill]` | N bytes of `fill` (default: the output's fill byte). They count as written. |
| `.case K, ADDR` | sc61860 only: a jump-table entry, byte K then the big-endian word ADDR. |
| `.assert expr [, "message"]` | An error when expr is 0, checked in pass 2. |
| `NAME = expr [@ bank]` | A constant, optionally with a bank (§7). |
| `NAME ?= expr` | A constant whose value `-D NAME=value` replaces. |

A constant may be defined again with the same value (an include read twice); another value is an error.
`-D NAME=…` for a constant defined with `=` is an error **(M0)**; a `-D` no `?=` uses is a warning.

Not in the language: `.if`/`.else`, macros, `.area`, `.globl`, relocation, `.end`, `.list`/`.nolist`, `.align`.

## 6. Outputs, banks and phases

- Without `.bank`, everything goes to the main output: `cuasm X.asm` writes `X.bin`.
- `.bank NAME` starts an output with its own address space, written to `X-NAME.bin` (or `-o NAME=file`).
  A later `.bank NAME` continues it; options given again must be the same. A new bank's location counter starts at
  `base=`, else 0.
- An output starts at `base=`, else at its lowest written byte, and ends at `start + size=`, else after its highest
  written byte. Bytes below the base or past the size are errors. Gaps take the fill byte (default 0xFF).
- An output with no bytes and no `size=` is not written.
- `.phase RUN` … `.dephase`: labels and `$` use RUN, the bytes stay where they are. Listings show `load>run`; the
  debug info records the phase.
- **Cross-bank references.** An instruction that names a label of another bank whose address range overlaps its
  own gets a warning (`-Wno-cross-bank` turns it off). Data and `bank(…)` do not warn.

**Values needed in pass 1** (`.org`, `.ds` count, `.bank` options, `.phase`, `.incbin` offset and length) must come
from constants and labels defined *before* the statement.

## 7. Banks of symbols

A constant can carry a bank: `B3RDSK = 0x4008 @ 3`, and `bank(B3RDSK)` is 3. A label's bank is the `number=` of
its `.bank` **(M0)**: `.bank B08, number=8` makes `bank(label)` 8. `bank()` of a symbol without one is an error.
Listings show banked values as `3:4008`.

## 8. Diagnostics

`file:line:col: error|warning|note: message`, then the source line and a caret; notes follow the same way
("first defined here"). Errors do not stop the run; up to 100 are reported (`--max-errors`). They are sorted by
their place in the source. The exit code is 1 on any error, and then nothing is written.

## 9. Output files

| File | Option | Content |
|---|---|---|
| `X.bin`, `X-BANK.bin` | always | the bytes of each output, gaps filled |
| `X.lst` | `--list` | every source line with address and bytes (4 per row), includes and banks marked, symbols by name and by value |
| `X.sym` | `--sym` | `.SYMBOLS:` then `HHHH name` per symbol in 0..FFFF, by address (the format Calc-U reads) |
| `X.dbg.json` | `--debug` | `calcu-asm-debug` version 1, below |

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
- `symbols[].kind` is `label`, `local` or `const`; `output` is set for labels **(M0)**; `bank` is the number of §7.
- Source paths are as the assembler resolved them (relative to the working directory when given relatively).
