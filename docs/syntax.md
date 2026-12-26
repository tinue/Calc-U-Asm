# Calc-U-Asm Syntax Reference

This file is the normative reference for the source language of Calc-U-Asm. The
[Calc-U-Asm Manual](https://github.com/tinue/Calc-U-Asm/blob/main/docs/manual.md) explains the same rules with
examples and describes the command line, `cuasm`.

One syntax covers every CPU. Only the mnemonics and the operand forms differ.

These names are case-insensitive: mnemonics, register names, directives, functions, `.bank` options, CPU names,
machine names, and module names. `.CPU SC61860` is valid. Lower case is the convention. Symbols and macro names
are case-sensitive.

## 1. Lines

```
[label:]… [mnemonic operands | .directive args] [; comment]
NAME = expression [@ bank]             [; comment]
NAME ?= expression                     [; comment]
```

- A source is UTF-8 text. Characters outside ASCII can stand only in comments.
- A **label** ends in a colon. A mnemonic can therefore start in column 0, and a label can stand alone on its line.
- A **comment** runs from `;` to the end of the line. A `;` inside a string or a character literal does not start
  a comment.
- A **constant** cannot share its line with a label.
- An **identifier** matches `[A-Za-z_][A-Za-z0-9_]*` and has any length. It holds at most one dot. The dot stands
  at the start of a local name (`.loop`) or between a global name and a local name (`COPY.loop`, §2).
- A register name of the current CPU cannot be a symbol, in any case. With the register `a`, neither `a` nor `A`
  can be a label or a constant.
- **Each name is defined once.** A label defined twice is an error. A label and a constant with the same name are an
  error. A constant can be defined again only with the same value (§5).

## 2. Local labels

A name that starts with `.` belongs to the last global label above it. After `COPY:`, the name `.loop` is
`COPY.loop`. The full name `COPY.loop` refers to the label from anywhere. Listings, symbol files, and debug info use
the full name.

- A local name above the first global label is an error.
- A constant does not start a new scope. `.x = 3` defines the local constant `Global.x`.
- The name of a directive (§5) cannot be a local name, in any case. The exceptions are `.mem`, `.mem1`, and `.mem2`:
  they are directives only as the first word of a statement.

## 3. Literals

| Form | Example | Rule |
|---|---|---|
| decimal | `23`, `1_000` | |
| hex | `0x7C01` | The only hex form. |
| binary | `0b1010_0101` | The only binary form. |
| character | `'A'`, `'\n'`, `'\x1B'` | Exactly one byte, with a value of 0..255. |
| string | `"COUNT\0"` | Only as a whole `.db` item. |

In every form, `_` can stand between two digits. `0x_FF`, `1__0`, and `100_` are errors.

The escapes are `\\`, `\"`, `\'`, `\0`, `\n`, `\r`, `\t`, and `\xNN`. `\xNN` takes exactly two hex digits
(0x00..0xFF). Characters and strings are written in printable ASCII (0x20..0x7E). Every other byte, `'\xFF'`
included, needs an escape.

A string is a `.db` item of its own. `.db "AB", 0` is valid. `"A" + 1`, `.dw "AB"`, and `X = "A"` are errors.

`$` is the current address and has no other meaning (§4).

The forms of other assemblers are errors, and each message names the Calc-U-Asm form. Examples are `$7C01`, `7C01H`,
`%1010`, `&7C`, the sdas `.` for the current address, `<x`, `>x`, `EQU`, `ORG`, `DB`, `defb`, and `.ascii`.

## 4. Expressions

Values are 64-bit signed integers in two's complement. The operators have the precedence of C. This list goes from
the highest precedence to the lowest:

1. Unary `-`, `+`, `~`, and `!`.
2. `*`, `/`, and `%`. Division truncates toward zero.
3. `+` and `-`.
4. `<<` and `>>`. The count must be 0..63. `>>` is arithmetic and fills with the sign bit, so `-8 >> 1` is `-4`.
5. `<`, `<=`, `>`, and `>=`.
6. `==` and `!=`.
7. `&`.
8. `^`.
9. `|`.
10. `&&`. It does not evaluate its right side when the left side is 0.
11. `||`. It does not evaluate its right side when the left side is not 0.
12. `c ? a : b`.

The comparison operators, `!`, `&&`, and `||` give 0 or 1.

| Function | Value |
|---|---|
| `lo(x)` | `x & 0xFF` |
| `hi(x)` | `(x >> 8) & 0xFF` |
| `bank(sym)` | The bank number of the symbol (§7). |
| `hasbank(sym)` | 1 when the symbol has a bank number. 0 when it has none. |
| `defined(NAME)` | Only in conditions (§10). |
| `machine(NAME)` | Only in conditions (§10). |
| `mem(MODULE)`, `mem1(MODULE)`, `mem2(MODULE)` | Only in conditions (§10). |

`hasbank()` of an undefined symbol is an error. `bank()` and `hasbank()` can name a symbol that is defined further
down, except in a value that pass 1 needs (§6).

**No silent truncation.** A value that does not fit its field is an error. The message names the value and the
field.

- A byte field takes −128..255. Byte fields are `.db` items, the fill value of `.ds`, the byte operands of a CPU,
  and the key of `.case`.
- A word field takes −32768..65535. Word fields are `.dw` items, the word operands of a CPU, and the address of
  `.case`.
- An operand that a CPU encodes in another way has the range of its encoding. The range of a relative jump applies
  to the distance, not to the target address. The other ranges are listed below.

| CPU | Operand | Range |
|---|---|---|
| `sc61860` | `lp` | 0..63 |
| `sc61860` | `cal` | 0..0x1FFF |
| `lh5801` | `vej` | An even value in 0xC0..0xFE. 0xF8..0xFE are undocumented (§12). |
| `z80` | `(ix + d)` | −128..127 |
| `z80` | `rst` | A multiple of 8 in 0x00..0x38. |
| `z80` | `im` | 0..2 |
| all | a bit number | 0..7 |

`lo()` and `hi()` always give 0..255.

A result outside the 64-bit range is an error. These cases are errors:

- `x << n` when the result is not x·2ⁿ. `1 << 63` is an error because 2⁶³ does not fit. `-1 << 63`, the most
  negative value, is valid.
- Unary `-` of the most negative value.
- `+`, `-`, `*`, or `/` when the result overflows.
- Division by zero.

**Forward references.** A symbol can be used above its definition wherever its value is needed only in pass 2. Pass
2 computes instruction operands, `.db`, `.dw`, `.case`, `.assert`, and constants. The values that pass 1 needs are
the exception (§6).

**`$`** is the address of the start of the statement. In a constant, `$` is the address where the constant is
defined: `LEN = $ - TEXT`.

## 5. Directives

| Directive | Meaning |
|---|---|
| `.cpu NAME` | Chooses the CPU. See [`.cpu`](#cpu). |
| `.machine NAME [, NAME…]` | Names the machines that the program is for. See [`.machine`](#machine). |
| `.mem MODULE [, MODULE…]`, `.mem1 …`, `.mem2 …` | Names the memory module that the program needs in a slot. See [`.mem`, `.mem1`, and `.mem2`](#mem-mem1-and-mem2). |
| `.entry ADDR` | Sets the run address. See [`.entry`](#entry). |
| `.usage "TEXT"` | Adds one line on how to start the program. See [`.usage`](#usage). |
| `.breakpoint ADDR [, ADDR…]` | Names addresses where a debugger stops once. See [`.breakpoint`](#breakpoint). |
| `.org ADDR` | Sets the location counter and the position in the current output. 0..0xFFFF. A forward `.org` leaves a gap, which the fill byte of the output fills. A backward `.org` can go into a gap. Bytes that a backward `.org` puts onto written bytes are an error. |
| `.bank NAME [, size=N] [, base=A] [, fill=B] [, number=K]` | Starts or continues an output with its own address space (§6). |
| `.phase ADDR`, `.dephase` | Assembles for the run address ADDR while the bytes continue at the load position (§6). `.org` and `.bank` are errors inside a phase. |
| `.include "file"` | Reads another source file in place of the line. See [`.include`](#include). |
| `.incbin "file" [, offset [, len]]` | Writes the bytes of a file. |
| `.db`, `.byte` | Writes bytes. Takes a comma-separated list of at least one item. Each item is an expression, which is a byte field, or a string. |
| `.dw`, `.word` | Writes 16-bit words in the byte order of the CPU. Takes a comma-separated list of at least one expression. |
| `.ds N [, fill]` | Writes N bytes of `fill`. The default is the fill byte of the output. The bytes count as written. |
| `.case K, ADDR` | Writes a jump-table entry: the byte K, then the big-endian word ADDR. Valid only under `.cpu sc61860`. |
| `.assert expr [, "message"]` | Reports an error when expr is 0. Pass 2 checks it. |
| `.if EXPR`, `.elif EXPR`, `.else`, `.endif` | Conditional assembly (§10). |
| `.ifdef NAME`, `.ifndef NAME` | Conditional assembly on whether NAME is defined (§10). |
| `.macro NAME [param, …]` … `.endm` | Defines a macro (§11). |
| `NAME = expr [@ bank]` | Defines a constant, with an optional bank number (§7). `bank` is an expression whose value is the bank number. It is not a `.bank` name. |
| `NAME ?= expr` | Defines a constant that `-D NAME=value` replaces. It takes no `@ bank`. |

### `.cpu`

`.cpu NAME` comes once, before the first written byte. `.org`, `.bank`, and `.phase` can come before it (§6).
`--cpu` can stand in for it. When the source and the command line both name a CPU, the two names must agree.

| Name | Byte order | Instructions |
|---|---|---|
| `none` | little-endian | None. Data only. |
| `sc61860` | big-endian | The SC61860 instructions. |
| `lh5801`, `lh5803` | big-endian | The LH5801 instructions. `lh5803` is an alias. |
| `z80` | little-endian | The documented Z80 instructions. |
| `z80u` | little-endian | The documented and the undocumented Z80 instructions. |

Z80 instructions use the Zilog spelling: `ld a, (ix + 0x12)`, `ex af, af'`, `jr nz, .loop`, `in a, (0x40)`.
`(ix)` is `(ix + 0)`.

The undocumented instructions include `ld a, ixh`, `sll b`, `in (c)`, `out (c), 0`, `rlc (ix + 2), b`, and
`res 3, (iy - 1), a`. `.cpu z80` refuses them with a message that names them. `ixh`, `ixl`, `iyh`, and `iyl` are
register names under both `z80` and `z80u`.

When the CPU runs one instruction from several opcodes, only one of the opcodes assembles. For example, ED 44 and
ED 4C are both `neg` (§12).

### `.machine`

`.machine NAME [, NAME…]` names the machines that the program is for. Each name is one model. The list can stand on
one line or on several `.machine` lines. A name given twice is an error. Each name needs a matching `.cpu`:

| Machine | `.cpu` |
|---|---|
| `pc1260`, `pc1261`, `pc1262`, `pc1350`, `pc1360`, `pc1401`, `pc1402`, `pc1403`, `pc1403h`, `pc1421`, `pc1460`, `pc1475` | `sc61860` |
| `pc1500`, `pc1500a` | `lh5801` |
| `pc1600` | `z80` or `z80u`. For the PC-1500 side of the PC-1600, `lh5801` or `lh5803`. `lh5803` says that the program needs the PC-1600. |

`.machine` is metadata for the tools that load the program. Calc-U-Asm writes the plain bytes for every machine (§9).
`sde` uses the machine to choose the file format that the machine loads. An emulator can check its model against
the list. A condition below `.machine` can test it with `machine(NAME)` (§10).

`--machine` and the `machine` field of a request replace every `.machine` line of the source.

### `.mem`, `.mem1`, and `.mem2`

A slot directive names the memory module that the program needs in a slot:

| Directive | Slot | Modules |
|---|---|---|
| `.mem` | the slot of the PC-1500 and the PC-1500A | `ce151`, `ce155`, `ce161`, `ce1638`, `ce163f` |
| `.mem1` | slot 1 of the PC-1600 | the `.mem` modules and `ce1600m` |
| `.mem2` | slot 2 of the PC-1600 | `ce161`, `ce1638`, `ce163f`, `ce1600m`, `ce1601m`, `superramr4`, `cus256` |
| `.mem1` | the slot of the PC-1350 | the RAM cards `card8k` and `card16k` |
| `.mem1`, `.mem2` | slot 1 and slot 2 of the PC-1360 and the PC-1475 | the RAM cards by size: `card2k`, `card4k`, `card8k`, `card16k`, `card32k`; on the PC-1475 also `card64k` |
| `.mem1` | the slot of the PC-1460 | the RAM cards of the PC-1360 |

- A module name has no dash. A RAM card is named by its size alone, whatever Sharp's number of the card.
- Several modules for one slot mean that any of them is enough.
- Without a directive for a slot, the program needs no module in that slot.
- A slot directive needs a `.machine` that has the slot, and each module must fit the slot in one of the machines.
- The lists hold the modules that the emulators know.

A slot directive is metadata, like `.machine`. Calc-U-Asm checks the names and passes them on. A condition below a slot
directive can test it with `mem(MODULE)`, `mem1(MODULE)`, or `mem2(MODULE)` (§10).

`--mem`, `--mem1`, and `--mem2` replace the directives of their slot. The `mem`, `mem1`, and `mem2` fields of a
request do the same. The value `none` means no module.

### `.entry`

`.entry ADDR` sets the run address of the program, 0..0xFFFF. It comes once. It is metadata: Calc-U-Asm writes no file
header. Tools such as `sde` put the run address into the header of the file that they make, so the machine starts the
program after it loads it.

- `.entry` is for every machine. For `pc1360` to `pc1421` the run address goes into the CE-140F header of `X.ce140f.bin`.
  Calc-U-1600 reads it from there, for a PC-1401 too.
- A tape of these machines has no run address. There, `.entry` is only the address for the `CALL &XXXX` hint of sde. The
  bytes of the tape do not change.
- Without `.machine`, `.entry` gives a warning.

### `.usage`

`.usage "TEXT"` is one line that tells a person how to start the program after it is loaded. Tools such as `sde` show
it after a `put`. An example is `.usage "X=[number of passes]: CALL &{ENTRY},X"`.

- `.usage` can repeat. Each directive is one line, in source order.
- `{expr}` is the value of any expression. Pass 2 evaluates it, so forward references are allowed. The value is
  written in upper-case hex with at least 4 digits and no prefix. The text supplies the `&`.
- `{expr:d}` writes the value in decimal.
- `{{` and `}}` write a literal brace.
- A negative value in hex form is an error.
- Without `.machine`, `.usage` gives a warning.

No `.bin` file holds the text, for any machine. The debug info holds it (§9.1).

### `.breakpoint`

`.breakpoint ADDR [, ADDR…]` names addresses where a debugger stops once. The Calc-U debugger sets the breakpoints
when it loads the program. It removes each breakpoint when the program hits it.

- Each address is 0..0xFFFF. Forward references are allowed.
- `.breakpoint` can repeat.
- No `.bin` file holds the addresses. The debug info lists them in source order (§9.1). For a bare symbol with a
  bank number, the debug info also holds `bank()` of the symbol.

### `.include`

`.include` reads a text file in place of the line, and includes nest. Calc-U-Asm looks for the file in this order:

1. The folder of the including file.
2. The `-I` folders, in order.
3. The built-in includes.

A file that is included again is read and assembled again. Its constants can therefore repeat with the same value.
A file that includes itself, directly or through other open files, is an error.

**Built-in includes.** Calc-U-Asm holds the include files of the machines, with the names from their ROMs. These are the
files that Calc-U-SDK has in `machines/*/include/`:

- `PC1261.inc` (also the PC-1260 and PC-1262), `PC1350.inc` (ROM version 1), `PC1350-V0.inc` (ROM version 0),
  `PC1360.inc`, `PC1401.inc` (also the PC-1402), `PC1403.inc` (also the PC-1403H), `PC1421.inc`, `PC1460.inc`,
  `PC1475.inc`
- `SC61860.inc`, which includes the one of these files that fits `.machine`, and adds the start address of the program
  area and macros for the display and the keyboard
- `PC1500.inc`, `PC1500-A01.inc`, `PC1500-A03.inc`, `PC1500-A04.inc`, `CE150.inc`, `CE158.inc`
- `PC1600.inc`, `PC1600-NEW.inc`, `PC1600-OLD.inc`, `PC1600-LH5803.inc`, `PC1600-LH5803-NEW.inc`,
  `PC1600-LH5803-OLD.inc`

A bare file name that is in neither the folder of the including file nor an `-I` folder takes the built-in file of
that name. The comparison ignores case. In messages and in the debug info, the path of a built-in file is
`<cuasm>/NAME.inc`, which is not a file system path. `.incbin` takes no built-in file.

### Constants defined twice

A constant can be defined again with the same value, as happens when an include is read twice. Another value is an
error. Calc-U-Asm compares the values after it evaluates them. `A = B + 1` twice is therefore valid wherever `B` is
defined, and so is `A = 3` after `A = 1 + 2`.

`-D NAME=…` for a constant defined with `=` is an error. A `-D` that no `?=` and no condition uses gives
a warning (§10).

### Not in the language

These directives and features do not exist in Calc-U-Asm: macro loops (`.rept`, `.irp`), `.area`, `.globl`,
relocation, `.end`, `.list`, `.nolist`, and `.align`.

## 6. Outputs, banks, and phases

- Without `.bank`, all bytes go to the main output. `cuasm X.asm` writes `X.bin`.
- `.bank NAME` starts an output with its own address space. Calc-U-Asm writes it to `X-NAME.bin`, or to the file that
  `-o NAME=file` names.
- A later `.bank NAME` continues the output. Options given again must have the same values.
- The location counter of a new bank starts at `base=`. Without `base=`, it starts at 0.
- An output starts at `base=`. Without `base=`, it starts at its lowest written byte.
- An output ends at its start plus `size=`. Without `size=`, it ends after its highest written byte.
- The fill byte fills the gaps. The default fill byte is 0xFF.
- The ranges of the options are `size=` 1..0x10000, `base=` 0..0xFFFF, `fill=` −128..255, and `number=` 0 or more.
- An output with no bytes and no `size=` is not written.

**Bytes outside an output.** `.org` can set any address 0..0xFFFF, also inside a bank. The bytes must lie inside
the output. Bytes below `base` are an error, and so are bytes at `base + size` or above. Calc-U-Asm reports the error
at the statement that writes the byte.

**Written bytes.** Instructions, `.db`, `.dw`, `.ds`, `.incbin`, and `.case` write bytes. Calc-U-Asm fills the gaps only
when it writes the output file, so a fill byte never counts as written. A backward `.org` can put bytes into any
gap, but never onto a written byte. Calc-U-Asm records the written ranges of each output by load address.

**Phases.** Between `.phase RUN` and `.dephase`, labels and `$` use the run address RUN. The bytes stay at the load
position. Listings show `load>run`. The debug info records the phase. These are errors:

- `.org`, `.bank`, or another `.phase` inside a phase. A phase therefore lies in one output and never nests.
- `.dephase` without `.phase`.
- A `.phase` that is still open at the end of the source.

**Cross-bank references.** An instruction that names a label of another output gets a warning when the address
ranges of the two outputs overlap. `-Wno-cross-bank` turns the warning off. The range of an output goes from its
start to its end, as defined above. Calc-U-Asm knows the ranges after pass 1 has placed every byte. The main output takes
part like a bank, with the name `main` in the warning. Only labels cause the warning. Constants do not cause it,
with or without `@ bank`. Data and `bank(…)` do not cause it either.

**Values that pass 1 needs.** These values must come from constants and labels that are defined above the
statement: the `.org` address, the `.ds` count, the `.bank` options, the `.phase` address, and the `.incbin` offset
and length.

## 7. Bank numbers of symbols

A constant can carry a bank number. With `B3RDSK = 0x4008 @ 3`, `bank(B3RDSK)` is 3. A label takes the `number=`
of its `.bank`. After `.bank B08, number=8`, `bank(label)` is 8. `bank()` of a symbol without a bank number is an
error. Listings show a value with a bank number as `3:4008`.

## 8. Diagnostics

A diagnostic has the form `file:line:col: error|warning|note: message`. The source line and a caret follow it.
Notes, such as "first defined here", follow in the same form.

- Errors do not stop the run. Calc-U-Asm reports up to 100 errors. `--max-errors` changes the limit.
- Calc-U-Asm sorts diagnostics by their place in the source as assembled. The lines of an included file stand where the
  file is included. When a file is included twice, its first place counts. Diagnostics without a place come last.
- On any error, the exit code of `cuasm` is 1, and it writes no file.

**In a macro expansion,** Calc-U-Asm places a diagnostic at the call line, in the source as written, with the caret
under the call. One note per level follows. The first note is `in macro NAME` at the body line. Each enclosing call
adds `called from macro OUTER`. Other notes of the diagnostic, such as "first defined here", get their places in the
same way. The diagnostic sorts by the call line.

## 9. Output files

> **Calc-U-Asm writes no loadable files at present.** It writes each output as its plain bytes, `X.bin` and
> `X-BANK.bin`, for every `.machine`. `sde` makes the file that the machine loads, with `sde put X.asm` or
> `sde convert -d MACHINE --start-address A X.bin`. `-f load` and `--name` are errors that say so. `-f bin` and
> `--raw` are accepted and change nothing. §9.3 describes the loadable files as Calc-U-Asm wrote them, for when the
> support returns.

| File | Option | Content |
|---|---|---|
| `X.bin`, `X-BANK.bin` | always | The bytes of each output, with the gaps filled. |
| `X.lst` | `--list` | Every source line with its address and its bytes, 4 bytes per row. Includes and banks are marked. Skipped lines (§10) and macro expansions (§11) are shown. The symbols follow, by name and by value. |
| `X.sym` | `--sym` | `.SYMBOLS:`, then `HHHH name` per symbol (§9.2). |
| `X.dbg.json` | `--debug` | The debug info, in the format `calcu-asm-debug` version 1 (§9.1). |

### 9.1 The debug info

```json
{
  "format": "calcu-asm-debug", "version": 1, "tool": "cuasm 1.0.0", "cpu": "none",
  "machines": ["pc1500", "pc1500a"], "mem": {"mem": ["ce161"]},
  "entry": null, "entry_bank": null, "usage": [], "breakpoints": [],
  "sources": [{"id": 0, "path": "COUNT.asm", "md5": "…"}],
  "outputs": [{"bank": null, "number": null, "file": "COUNT.bin", "start": 32816, "size": 52,
               "md5": "…"}],
  "lines_fields": ["output", "run_addr", "len", "source", "line", "col"],
  "lines": [[0, 32816, 1, 0, 18, 9]],
  "phases": [{"output": 0, "load": 34900, "run": 31488, "size": 40}],
  "symbols": [{"name": "START", "value": 32816, "bank": null, "output": 0, "kind": "label",
               "source": 0, "line": 18}]
}
```

**Metadata.** These fields hold the metadata of the program (§5), for a reader that has only this file:

| Field | Content |
|---|---|
| `machines` | The `.machine` names in order. `[]` without `.machine`. |
| `mem` | The modules of each slot directive given, under the keys `mem`, `mem1`, and `mem2`. |
| `entry` | The `.entry` address, or `null`. |
| `entry_bank` | `bank()` of the `.entry` symbol, or `null`. |
| `usage` | The `.usage` lines, with their values filled in. |
| `breakpoints` | The `.breakpoint` addresses, as `[{"value", "bank"}]`. `bank` is `bank()` of a bare symbol, else `null`. |

The metadata fields came after the first readers of version 1. A file without them says nothing about the metadata.

**Lines.** `lines` has one entry per source line that produced bytes.

- `line` and `col` are 1-based. `col` is the column of the mnemonic or the directive.
- The expansion of a macro call maps to the line of the outermost call, with `col` at the macro name. Each run of
  adjacent bytes in one output gets one entry, which is normally one entry per call. A debugger therefore steps
  over a call like one instruction.
- Skipped lines (§10) map to nothing.

**Symbols.**

- `symbols[].kind` is `label`, `local`, or `const`.
- `output` is set for labels.
- `bank` is the bank number (§7). It is `null` for a symbol without one: a label in an output without `number=`, or
  a constant without `@`.
- A symbol that a macro expansion defines carries the `source` and the `line` of the call line.

**Phases.** `phases` has one record per `.phase` … `.dephase` pair. The record holds the output, the load address
and the run address of the first byte, and the `size` in bytes. Two phases give two records.

**Paths.** Every path in the file is relative to the folder of the `.dbg.json` file: `sources[].path` and
`outputs[].file`. A reader therefore finds the files from the `.dbg.json` file alone, wherever the assembler ran. A
source on another root, such as another drive, keeps its absolute path. A built-in include keeps its name
`<cuasm>/NAME.inc` (§5).

### 9.2 The symbol file

`X.sym` lists every label, every local label, and every constant whose value is 0..0xFFFF. A local label appears
by its full name, `Global.local`. The lines are sorted by value, then by name. Symbols with other values are left
out. Calc-U reads this format.

The format has no bank numbers. Symbols of different banks at the same address each get their own line. The debug
info holds the bank numbers.

### 9.3 Loadable files (not supported at present)

Earlier versions of Calc-U-Asm wrote these loadable files, by the rules below. The current version writes none of
them.

| File | Condition | Content |
|---|---|---|
| `X.ce140f.bin`, `X-BANK.ce140f.bin` | `.machine pc1360` to `pc1421`, and `-f load` | The 16-byte CE-140F header, then the bytes. The header holds the length, the start address, and the run address from `.entry`. The header has no name. sharpdx builds it. `sde put` plays it as a tape. |
| `X.ce158.bin`, `X-BANK.ce158.bin` | `.machine pc1500` or `pc1500a`, or `pc1600` with `.cpu lh5801` or `lh5803`, and `-f load` | The 27-byte CE-158 header, then the bytes. The header holds the name, the start address, the length, and the run address from `.entry`. sharpdx builds it. `sde put` sends it. |
| `X.pc1600.bin`, `X-BANK.pc1600.bin` | `.machine pc1600` with `.cpu z80` or `z80u`, and `-f load` | The 16-byte PC-1600 header, then the bytes. The header holds the length, the start address, and the run address. Each address has 24 bits, with the bank number in the top byte. The header has no name. sharpdx builds it. `sde put` sends it. |

**Which files.** With a `.machine`, Calc-U-Asm writes each output as its loadable file. An output with `size=` is a ROM
image and stays a plain `.bin`. `-f bin`, `-f load`, and `-f bin,load` choose the form for every output. `--raw` is
`-f bin`. `-f load` without `.machine` is an error. `--debug` always writes the plain file too, because the debug
info names it.

**File names.** A loadable file keeps its extension. `-o FILE` chooses the name in front of the extension: `-o w.bin`
gives `w.ce140f.bin`. When the `-o` name already ends in the extension, it names the loadable file, and the plain file gets
`.bin`.

**The name in the header.** The name is `--name NAME`, else the stem of the source file, in upper case.

- A CE-158 file name holds at most 16 characters of printable ASCII.
- The CE-140F and PC-1600 headers have no name.

Calc-U-Asm cuts a longer name and gives a warning. Any other character is an error.

**Banks and the run address.**

- The load bank of a PC-1600 file is the `number=` of the output, at most 255. Without `number=`, the load bank is 0.
- The run bank is `bank()` of the `.entry` symbol. Without a bank number, the run bank is the load bank.
- Without `.entry`, the header says "no auto-start". The CE-158 header holds `0xFFFF`. The CE-140F header holds `0`. The PC-1600 header holds
  `FFFF` in the load bank.
- With several outputs, `.entry` goes into the output that holds the address. When ADDR is a symbol with a bank
  number, `.entry` goes into the output whose `number=` is that bank number.

**Debug info.** `outputs[].loadable` is present when Calc-U-Asm wrote a loadable file beside the output. It has the form
`{"file", "format", "header_len"}`. `file` is a path as in §9.1. `format` is `ce140f`, `ce158`, or
`pc1600`. `header_len` is the length of the header in front of the unchanged bytes.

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

**When conditions are decided.** Calc-U-Asm decides conditions while it reads the source, line by line, before pass 1.
A line in a branch that is not taken is a *skipped line*. A skipped line does not exist for the rest of the
assembler. It has no bytes, no symbols, no `.include`, no macro definition or call, and no diagnostics. Calc-U-Asm does
not parse skipped lines. It reads only their first word, to follow the nesting.

**What a condition can use.** A condition can use numbers, characters, the operators and functions of §4,
constants defined above the line, and names given with `-D`. `bank()` of a constant is allowed. A value that is not
0 is true. These are errors:

- A name that is not defined above the line. A definition further down does not count. The message is "`X` is not
  defined above this line; `.ifdef X` tests whether it is".
- A label, also through a constant whose value needs a label. The address of a label is known only after the
  conditions are decided. Use `.assert` to check an address.
- `$`.

**`-D NAME=value`** reaches conditions even without a `NAME ?=` line. `-D NAME` is `NAME=1`. When the source has a
`NAME ?=` line, the condition sees the `-D` value, as every other use does. A `-D` that only a condition reads
counts as used. Outside conditions, an operand needs the `?=` line to see the `-D` value.

**`.ifdef NAME` and `.ifndef NAME`** test whether NAME is defined above the line or given with `-D`. A defined name
is a label, a constant, or a `.x` in the current scope. `defined(NAME)` gives the same test as a value, so
conditions combine: `.if defined(A) && !defined(B)`. Macro names are not symbols.

**`machine(NAME)`** is 1 when a `.machine` above the line names NAME. **`mem(MODULE)`**, **`mem1(MODULE)`**, and
**`mem2(MODULE)`** are 1 when the directive of that slot above the line names MODULE (§5). A name that is not a
machine is an error. A module that the slot does not take is an error. The placement can therefore follow from the
setting that the source names:

```asm
        .machine pc1500             ; or pc1500a
        .mem     ce161              ; leave this line out without a module
        .if      machine(pc1500a)
        .org     0x7C01             ; the machine-code area of the PC-1500A
        .elif    mem(ce161)
        .org     0x00C5
        .else
        .org     0x40C5
        .endif
```

**`.elif`** is evaluated only when no branch above it was taken. In a skipped block, nothing is evaluated. When a
condition has an error, no branch of its `.if` is taken.

**Form.** A condition directive stands alone, with no label on its line. Nesting has no limit.

**Balance.** An `.if` is closed in the file that opens it, whether an include or the main source. In a macro, it is
closed in the same body. These are errors:

- `.elif`, `.else`, or `.endif` without `.if`.
- `.elif` or `.else` after `.else`.
- An `.if` that is still open at the end of its file.

**Scope.** Any line can be conditional: instructions, data, labels, constants (`?=` too), `.org`, `.bank`,
`.phase`, `.cpu`, `.machine`, `.include`, macro definitions, and macro calls. Two branches can define the same
name.

**Listing.** A skipped line shows `skip` in the address column. A condition line shows its value, `=1` or `=0`, in
the bytes column. The bytes column is blank when the condition was not evaluated.

## 11. Macros

```
        .macro  NAME [param {, param}]
        …body…
        .endm

        NAME    [arg {, arg}]
```

**Definition.**

- `NAME` is a name without a dot. It cannot be a mnemonic or a register name of the current CPU, in any case.
  Calc-U-Asm checks this at the definition. For macros defined before a `.cpu`, Calc-U-Asm checks it again at the `.cpu`.
- Macro names are case-sensitive. They are separate from symbols, so a macro and a constant can share a name.
- Parameters are distinct names without a dot. They cannot be register names or mnemonics of the current CPU.
- The body is every line up to `.endm`, kept as text. Calc-U-Asm lexes the body lines at the definition and reports a
  lexer error there.
- A macro exists from its definition on, in every file. A call above the definition is an error that names the
  definition.
- A macro can be defined again with the same parameters and the same body text, as happens when an include is read
  twice. A different definition is an error. A macro cannot be removed.

These are errors in a definition:

- A `.macro` in a body. Definitions do not nest.
- An `.include` in a body.
- Condition directives that do not balance within the body.
- A label on the `.macro` line or on the `.endm` line.
- A `.macro` without `.endm` in the same file.
- An `.endm` without `.macro`.

**Call.** A statement whose first word is a macro name is a call: `[label:] NAME args`. A label on the call line
gets the address where the expansion starts. `NAME = …` is a constant, never a call.

- **Arguments** are the text after the name, up to the comment. Calc-U-Asm splits the text at each comma that is not
  inside `( )`, a string, or a character literal, and trims each argument.
- A call needs one argument per parameter. An empty argument is an error.
- A macro without parameters is called with nothing after its name (`F`). `F ,` and `F a,` are errors.
- A local name in an argument gets its full name at the call. `.loop`, passed in the scope of `COPY`, arrives as
  `COPY.loop`.

**Expansion.** Calc-U-Asm replaces every parameter in each body line with its argument. It then reads the line as if the
line stood in place of the call.

- Replacement is by whole names, outside strings, character literals, and comments.
- Replacement is plain text. Write `(n)` in the body where precedence matters: `.db (n) * 2`.
- A `Global.local` name is not replaced.
- The one place where replacement reaches inside a string is the `{…}` values of a `.usage` text:
  `.usage "CALL &{at}"`.
- **Locals.** In a body, a `.name` label or constant belongs to the expansion, not to the scope of the caller. Its
  full name is `NAME#N.name`. N counts the expansions of that macro from 1, in the order of assembly. Listings,
  `.sym`, and debug info show this full name.
- Any other label in a body is an ordinary label. A second expansion that defines the label again is an error.
- An expansion does not change the scope of the caller.
- Conditions in a body are decided at each expansion. They can test the arguments, but only through constants and
  `-D` names.
- `$` in an expanded statement is the address of that statement.
- A body can call macros. Calc-U-Asm looks them up when it expands the body. Calls nest up to 32 levels deep.
- A macro that calls itself, directly or through other macros, is an error.
- Expansions that grow beyond 1,000,000 lines in total are an error.

**Listing.** The call line shows its address. The expanded lines follow it without a line number, each with its
address and bytes. The text of an expanded line follows one `+` per level of nesting. A definition is listed as
written, without addresses.

This example is the far call of the PC-1600:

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

The decoder of the library, `cuasm::disasm`, reads machine code from the same tables that the assembler encodes
with. It writes the code in this syntax. `cuasm disasm` runs the decoder over a binary image (`cuasm --help`).

**The invariant.** `decode(cpu, addr, bytes)` gives one instruction or `Need(n)`. `Need(n)` means that `bytes` ends
before the instruction does. The instruction, `Insn`, holds the mnemonic, the operands, the length, the bytes, the
control flow, the static target, `undoc`, and `data`. `render(cpu, &insn, names)` writes the instruction as text.
The text assembles under the same `.cpu`, at the same address, to the same bytes:
`assemble(render(decode(b))) == b[..len]`.

When the text would not assemble to the same bytes, `render` writes the bytes as `.db` and puts the instruction in a
comment: `.db 0xED, 0x4C ; neg`. `data` is then set. When there is no instruction, the comment is
`; unknown opcode`.

| CPU | Written as `.db` | Reason |
|---|---|---|
| `sc61860` | An unknown opcode. An alternative opcode of a mnemonic, such as `nopw` CD or `liih` 73. | The assembler writes each mnemonic with one opcode. |
| `lh5801`, `lh5803` | An unknown opcode. A backward branch over 0 bytes (`9E 00`). | The assembler picks the direction of a branch from its target, and a 0-byte branch goes forward. |
| `z80`, `z80u` | A duplicate opcode: ED 4C (a second `neg`), the ED copies of `retn`, `im`, `ld (nn), hl`, and `ld hl, (nn)`, and the DD CB and FD CB copies of `bit`. | One opcode per instruction assembles. |
| `z80` | An undocumented instruction, such as `ld a, ixh`. | Only `.cpu z80u` assembles it. |
| `z80`, `z80u` | DD or FD before an opcode without an index form: `.db 0xDD`, then the opcode alone. ED before an opcode outside the ED set: both bytes. | The CPU ignores the prefix, or runs the two bytes as a no-op. No mnemonic writes them. |
| `none` | Every byte. | |

`undoc` marks an undocumented instruction. Such an instruction runs, but no manual lists it. `undoc` is set for
every undocumented instruction and every duplicate opcode of the Z80, and for a DD, FD, or ED prefix that the CPU
ignores. It is set for the undocumented opcodes of the SC61860, such as `clra` (23). It is also set for the V-register
rows of the LH5801 and for its vector calls `vej 0xF8` to `vej 0xFE`, which call through FFF8 to FFFE. The LH5801 rows
follow the opcode tables of Jeff Birt. An instruction with `undoc` set still assembles, unless `data` is set too.

**Spellings.**

- Bytes are `0xNN`. Words and addresses are `0xNNNN`. Hex digits are upper case.
- A bit number, the mode of `im`, the count of `ptc`, and the `0` of `out (c), 0` are decimal.
- Z80 index operands are `(ix + 0x00)` and `(iy - 0x01)`: the sign and the distance. An index without a displacement
  is never printed as `(ix)`. Ports are `(0x40)`.
- LH5801 ME1 addresses are `#(0xF00A)`. Vectors are `vej 0xC0`.
- A relative jump prints its target address. When the jump wraps around the address space, the target prints as it
  lies outside 0..0xFFFF: `jr -0x6E` at 0x0010. That text assembles to the same bytes.
- SC61860 relative jumps keep the direction of their opcode: `jrnzm 0x3FFE`, `jrnzp 0x4003`. The decoder does not
  print the direction-free `jrnz`, so the text reassembles whatever the distance.
- LH5801 branches print without a direction: `bch 0x4004`. The assembler chooses the direction.

**SC61860 jump tables.** A linear decode cannot tell the `.case` entries after `dtc` from code, so it decodes them as
instructions. A caller that knows where a table is can decode each 3-byte entry with `decode_case(addr, bytes)`,
which gives `.case 0x41, HANDLER`. A tracer knows where a table is. So does the `ptc` before the table, whose count
gives the number of entries.

**Names.** `render` prints a word by name when the names give one. `Names` is a closure, a map, or `NoNames`.

- These words can get a name: jump and call targets, 16-bit immediates, absolute addresses, and `.case` addresses.
- A Z80 port gets a name when `Names::port` gives one, as in `out (P_CGC), a`. Closures and maps give no port names.
- A byte immediate never gets a name. An LH5801 ME1 address never gets a name, because ME1 is another address space.
- The name must be a symbol that the assembling source defines.

`cuasm disasm --names FILE` reads names from a `.sym` file, a `.dbg.json` file, or a Calc-U-Asm source. Calc-U-Asm assembles a
source to get its names. It leaves out local labels and names that are register names of the CPU.

When a value has several names, the kind of each name decides, and so does the width in which the source writes the
value of a constant:

- Up to 2 hex digits, up to 8 binary digits, or a character, such as `0x15`, is written as a byte.
- 3 or 4 hex digits, or 9 to 16 binary digits, such as `0x0015`, is written as a word.
- A decimal number or an expression has no width.

A word takes a name in this order: a label, a constant written as a word, a constant without a width, a constant
written as a byte. A Z80 port takes a name in this order: a constant written as a byte, a constant without a width,
a constant written as a word. A port never takes a label. With `EXROMCAL = 0x0015` and `P_SERU = 0x15`, `EXROMCAL`
names `call 0x0015` and `P_SERU` names `out (0x15), a`. Among equal names, the first one read wins, in the order of
the files.

A `.sym` file does not tell labels from constants, so its names count as labels. A `.dbg.json` file does not say how
a value is written, so its constants have no width. Neither file therefore names a port.

The output text defines the names that it uses. A name outside the range, or a name that falls inside an
instruction, becomes a `NAME = 0x…` line. The other names become `NAME:` lines.
