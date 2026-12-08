# Changelog

## [0.9.0] - 2026-12-08
- **The manual** (`docs/manual.md`): getting started, the command line (assembling, `disasm`, `convert`), the
  language with examples and diagrams, the CPUs. Every release carries it as a PDF, `cuasm-manual.pdf`, and the
  platform archives as Markdown. `oracle/manual.py` assembles every example in it. The README is now a short
  introduction; building and testing moved to `docs/development.md`.
- **`.usage "TEXT"`** (new): how to start the program once it is loaded, one line per directive, for tools such as
  `sde`, which show it after a `put`. `{expr}` puts in a value in hex, `{expr:d}` in decimal; macro parameters are
  replaced inside the braces. Metadata only (`Assembly::usage`): no output changes.
- **`.entry` under `.machine pc1403`** is accepted (it was an error): metadata only, the program's start address in
  `Assembly::entry` for tools such as `sde`'s "To start it, type CALL &XXXX" hint. The tape (`X.tap`) has no run
  address and does not change.
- **Library:** the unused placeholders for CPUs and machines still to come are gone: `cuasm::cpu::PLANNED`,
  `cuasm::cpu::planned` and the field `cuasm::machine::Machine::milestone`; with `.entry` allowed everywhere, the
  field `Machine::runs` goes too. Messages and output are unchanged.

## [0.7.0] - 2026-12-08
- **The request/answer API in the library:** `cuasm::request` (feature `request`, off by default, brings serde) assembles
  from a JSON request through a read callback and answers in JSON, as cuasm-wasm did: `run(request, read)` and
  `capabilities()`. cuasm-wasm is now a thin wrapper around it, and sharpdx's `cuasm_assemble` (sharpdx 0.4.6, for Calc-U)
  calls the same code, so both bindings give the same answer. The spec moved to the module's documentation.

## [0.6.0] - 2026-12-08
- The library is also checked for `wasm32-unknown-emscripten` (sharpdx's C library links it for Calc-U's Web
  engines). Rust consumers fetch cuasm from its SHA-1 mirror `Calc-U-Asm-sha1` (Cargo cannot fetch this
  SHA-256 repository); `tools/sha1-mirror.sh` updates it after a release.
- **LH5801/LH5803:** the opcodes F8, FA, FC and FE are undocumented vector calls `vej 0xF8` … `vej 0xFE` (through
  FFF8 … FFFE, as Jeff Birt's opcode tables list them and Calc-U-1600's core runs them): they assemble, and the
  disassembler writes them as `vej` with `undoc` set instead of `.db ; unknown opcode`. The tasm converter keeps
  `VEJ (F8)` … `VEJ (FE)` as `vej`.

## [0.5.0] - 2026-12-08
- **Disassembler:** `cuasm disasm --cpu C IN.bin` turns a binary image back into cuasm source that reassembles to
  the same bytes (a linear sweep; `--org`, `--from`/`--to`, `--data A-B` ranges as `.db`), one `insn ; AAAA  bytes`
  line per instruction as the ROM sources write them. `--names` takes a `.sym`, a `.dbg.json` or a cuasm source
  (an `.inc`); of several names of an address a label wins over a constant, so a port constant no longer names a
  routine, and between constants the width the source writes the value with chooses (`EXROMCAL = 0x0015` for
  `call 0x0015`, `P_SERU = 0x15` for a Z80 port; the output's constants keep that width). Z80 ports are printed
  by name (`out (P_CGC), a`). `--json` gives one object per instruction (`addr, len, bytes, text, mnem, ops, flow,
  target, undoc, data`), `--at A,B,…` decodes only there. All 69 corpus ROM images round-trip.
- **The decoder in the library:** `cuasm::disasm` decodes one instruction of any CPU from the tables the assembler
  encodes with (`decode(cpu, addr, bytes)`: mnemonic, operands, length, control flow and target; `decode_case` for
  an SC61860 `.case` entry) and writes it in cuasm syntax (`render(cpu, &insn, names)`, words and Z80 ports by name where given).
  What would not assemble back to the same bytes (unknown and alternative opcodes, Z80 duplicates and stray
  prefixes, a 0-byte backward LH5801 branch) is written `.db 0x.., 0x.. ; mnemonic` and flagged. The rules and
  spellings are in `docs/syntax.md` §12.
- **Undocumented Z80 instructions:** `.cpu z80u` assembles them besides the documented set (`ld a, ixh`, `sll b`,
  `in (c)`, `out (c), 0`, `rlc (ix + 2), b`, `res 3, (iy - 1), a`); `.cpu z80` refuses them by name, and
  `.machine pc1600` takes either.
- **Disassembler gates** (in the release checks): every opcode of every CPU and prefix page with sampled operands
  round-trips (`oracle/m4_roundtrip.py`); the decoder agrees with z80dasm, lh5801.py and the SC61860 Ref CSV
  (recorded answers, `oracle/m4_oracles.py`); and it decodes all 184,311 instruction lines of the SDK's ROM
  sources as they are written, names and spellings aside (`oracle/m4_corpus.py`).

## [0.4.0] - 2026-12-08
- **Z80** (the PC-1600): `.cpu z80` with the documented instructions as Zilog writes them (`ld a, (ix + 0x12)`,
  `ex af, af'`, `bit 7, (iy + 5)`, `jr nz, .loop`, `rst 0x20`); words are little-endian.
- **zasm sources:** `cuasm convert --from zasm` turns a zasm source into cuasm syntax (`equ` → `=`, `defb`/`defm`
  → `.db`, `defw` → `.dw`, `defs` → `.ds`, `NNNNH` → `0xNNNN`, `#target`/`#code` → `.cpu z80` and `.org` or
  `.bank`, `#include`, conditions and macros; zasm's `sub a, b`, `ex hl, de` and `rst 1` in Zilog's spelling). It
  follows zasm where zasm is unusual: `defb 1234H` writes two bytes, `"AB"+80H` adds to the last byte, gaps under
  `#target bin` are 0x00; an expression zasm would group otherwise than C (zasm ranks `&` above `+`) is refused.
  The 14 PC-1600 and CE-1600P Z80 ROM sources convert and assemble to their dumps. A banked ROM routine's far-call
  macro (`B3RDSK macro` / `rst 20H` / `defb 03H` / `defw 4008H`, as the zasm `PC1600.inc` has them) becomes the
  banked constant `B3RDSK = 0x4008 @ 0x03` with the include's generic `farcall` macro, and a program's call
  `B3RDSK` becomes `farcall B3RDSK` (the converter reads the includes beside the source); `.cpu z80` takes an empty
  line before the first `org`, so line numbers stay. The SDK's PC-1600 templates, Calc-U-1600's host-drive ROM and
  its zasm listing fixtures convert to zasm's bytes and give the Calc-U debugger zasm's lines and symbols.
- **PC-1600 files:** with `.machine pc1600` and `.cpu z80` the program is written as a PC-1600 file
  (`X.pc1600.bin`: header and bytes, as `sde` sends it). Its addresses carry the bank in the top byte: the load bank
  is the `.bank`'s `number=` (0 without a `.bank`), the run bank that of the `.entry` symbol (`GO = 0x8000 @ 6`),
  else the load bank; without `.entry` the program does not start by itself.

## [0.3.0] - 2026-12-07
- **LH5801 and LH5803** (PC-1500, the PC-1600's second CPU): `.cpu lh5801` (or `lh5803`, the same instructions)
  with Sharp's mnemonics as sdaslh5801 writes them (`lda (x)`, `sta #(0xF00A)`, `ldi xh, hi(X)`, `vej 0xC0`), the
  undocumented V-register instructions included. A branch picks its forward or backward opcode from the target.
- **sdas sources:** `cuasm convert --from sdas` turns a sdaslh5801 source into cuasm syntax, line for line
  (`.area NAME (ABS)` → `.cpu lh5801`, `.ascii` → `.db "…"`, `.` → `$`, `<x`/`>x` → `lo(x)`/`hi(x)`, `n$` → `.Ln`,
  sdas's conditions and macros); what it cannot convert exactly it refuses with line and column. The PC-1500,
  CE-150, CE-158 and PC-1600 LH5803 ROM sources convert and assemble to their dumps.
- **TASM sources:** `cuasm convert --from tasm` turns a TASM 3.2 source for its `-5801` table into cuasm syntax:
  `#DEFINE` flags become `NAME ?= 1` (or `?= 0`), `#IFDEF` becomes `.if`, so `-D NAME=0/1` picks each variant;
  defines made of statements become macros, expression defines are inlined (the defines of included files are
  read); `a \ b` gives one line per statement; a later `.ORG` becomes a `.phase`, as TASM's binary output holds the
  bytes in the order assembled. Jeff Birt's PC-1500 ROM source (A01, A03, A04) and CE-158 sources convert and
  assemble to his binaries.
- **PC-1500 files:** with `.machine pc1500` (or `.machine pc1600` and `.cpu lh5803`) the program is written as a
  CE-158 file (`X.ce158.bin`: header and bytes, as `sde` sends it) to load into a PC-1500 or Calc-U-1600.
  `.entry ADDR` sets its run address, so the program starts after loading.

## [0.2.0] - 2026-12-07
- **cuasm in WebAssembly:** `cuasm-wasm.tar.gz`, a new release asset, holds cuasm as a WebAssembly module with its
  Node.js glue, for the Calc-U-SDK's VS Code extension: it assembles in memory and gives the same files and
  diagnostics as the `cuasm` program. Its answer also lists the symbols and macros, every use of a name and every
  include's file, for the extension's go to definition, references and hover.
- **Diagnostics:** an error writing a loadable file (such as a tape name the PC-1403 cannot show) and the warning
  for a shortened tape name point at the output's `.org` (or the macro call that holds it) and show the line, and
  `cuasm convert` shows each refused line with a caret under the column, as assembly errors do.

## [0.1.0] - 2026-12-07
- **First version:** `cuasm`, one assembler with one syntax (`docs/syntax.md`) for the Sharp pocket computers'
  CPUs, as a command-line program for macOS, Linux and Windows. This version: the SC61860 (PC-1403 and its family)
  and data-only sources (`.cpu none`).
- **Outputs:** the plain binary per output and bank, the readable listing (`--list`), the `.SYMBOLS:` table Calc-U
  reads (`--sym`) and the debug info for Calc-U's debugger (`--debug`, `calcu-asm-debug`).
- **PC-1403 tapes:** with `.machine pc1403` the program is written as a `CSAVE M` tape image (`X.tap`) to load into a
  PC-1403 or Calc-U-1403.
- **sc61 sources:** `cuasm convert --from sc61` turns a source of the SC61860 cross assembler sc61 into cuasm syntax,
  line for line; what it cannot convert exactly it refuses with line and column.
- **Conditional assembly and macros:** `.if`/`.elif`/`.else`/`.endif`, `.ifdef`/`.ifndef` decided while the source
  is read (`-D NAME` picks a variant), and text macros (`.macro NAME params` … `.endm`) with labels local to each
  expansion; errors in an expansion point at the call. `hasbank(sym)` tells whether a symbol has a bank.
- **Diagnostics** as `file:line:col: error|warning|note: message`, up to 100 errors per run; exit code 1 on any error.
