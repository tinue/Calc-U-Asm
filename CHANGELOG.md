# Changelog

## [1.6.0] - work in progress

## [1.5.0] - 2026-12-26
- **One include for every SC61860 model:** `SC61860.inc` includes the file of the model that `.machine` names, and adds
  the program start `PROG_START`, which follows the RAM card in `.mem1`, and the macros `clear_screen`, `show_text` and
  `wait_key`.
- **Breaking, includes:** the same ROM routine has the same name on each SC61860 model. `INP_KEY` is `WAIT_KEY_DISP`
  (`PC1401.inc`, `PC1421.inc`, `PC1261.inc`), `DISP_ON` and `DISP_OFF` are `LCD_ON` and `LCD_OFF`, `TEXT_TOP` is
  `BAS_START` (`PC1360.inc`, `PC1475.inc`), `PRINT_DISP` is `DISP_BUF_DRAW` (`PC1261.inc`).

## [1.4.0] - 2026-12-25
- **`cuasm convert --from zasm` and `--from sdas`** convert the call of a macro that an included file defines; they
  refused it as an unknown instruction.
- **PC-1475:** its include `PC1475.inc` is built in, `.machine pc1475` names it, and `.mem1` and `.mem2` its RAM cards, `card2k` to `card64k`.

## [1.3.0] - 2026-12-24
- **PC-1350:** its include `PC1350.inc` is built in, `.machine pc1350` names it, and `.mem1` its RAM card (`card8k`, `card16k`).
- **PC-1350 with ROM version 0** (`PEEK &FFF0` gives 206): its include is `PC1350-V0.inc`; `PC1350.inc` is version 1's.
- **PC-1460:** `.mem1` names its RAM card, `card2k` to `card32k`.

## [1.2.0] - 2026-12-22
- **PC-1460 and PC-1261 (also for the PC-1260 and PC-1262):** their includes are built in, `PC1460.inc` and `PC1261.inc`.
  `.machine` names each model: `pc1260`, `pc1261`, `pc1262`, `pc1460`. sde makes no file for them yet.

## [1.1.0] - 2026-12-18
- **PC-1401/1402, PC-1421 and PC-1360:** their includes are built in, `PC1401.inc`, `PC1421.inc` and `PC1360.inc` (one
  for both PC-1360 ROM versions), and `.machine pc1360` names the PC-1360.
- **RAM cards of the PC-1360:** `.mem1` and `.mem2` name them by size for its two slots: `card2k`, `card4k`, `card8k`,
  `card16k`, `card32k`. A module must fit the slot of a machine that `.machine` names.

## [1.0.0] - 2026-12-14
- **First stable release:** the assembler's output and the built-in includes are those of 0.9.5.
- **Exit code 2 for an unknown name** after `--cpu`, `--machine`, `--mem`, `--mem1`, `--mem2` or `convert --from`, as
  for every wrong command line; it was 1.
- **`&7C` and `&7C01`** give the error that names the cuasm form, `0x7C`, as `&70` already did; it said "invalid number".

## [0.9.5] - 2026-12-13
- **`PC1403.inc`:** `LDX_LCD_AA` (129D) is now `LDX_NUMTEXT`: it points into the number text, not at displayed LCD RAM.
  **Breaking:** a program that uses the old name must change it.
- **`PC1403.inc`:** every banked routine has its interface described; 36 new names, none removed or moved.
- **PC-1600 includes:** the CE-1600P (banks 4 and 5) is in, and the names that banks 3 and 6 shared have one name each
  (`LCDRDY_B3` …), so they are in too; more routine, port and RAM names; shorter descriptions. The LCD ports follow Sharp's numbering.
  **Breaking:** `P_LCD1C` is now `P_LCD12_CMD`, `P_LCD1S` `P_LCD2_STAT`, `P_LCD2S` `P_LCD1_STAT`.
- **PC-1500, CE-150, CE-158 and LH5803 includes:** reviewed against the ROM code; most of the new names are in
  `CE158.inc`.
  **Breaking:** names that said something else than the code does are replaced (`ARX_FRM_MEM` is now `ARX_2_MEM`,
  `CLOAD_ENTRY` `CLOAD_COM`; look the address up in the new file), and a few keep the name with a corrected address:
  `BCMD_NEXT` C705, `BCMD_STR` D9CE, `BCMD_LEN` D9DD, `BCMD_BEEP` E5C1, and in the LH5803 includes `CLR_SM_ARX` F75F.

## [0.9.4] - 2026-12-12
- **PC-1600 includes:** the descriptions of `LWIDTH` and `CGSET80` are corrected; no name or address changes.

## [0.9.3] - 2026-12-11
- **Fetch from Calc-U-Asm itself:** the repository is SHA-1, so Cargo and uv take it as a git dependency
  (`cuasm = { git = "https://github.com/tinue/Calc-U-Asm", tag = "…" }`); the mirror `Calc-U-Asm-sha1` is gone.

## [0.9.2] - 2026-12-11
- **Each machine by name:** `.machine` names one model each (`pc1401`, `pc1402`, `pc1403`, `pc1403h`, `pc1421`,
  `pc1500`, `pc1500a`, `pc1600`) and takes a list. `pc1500` no longer includes the PC-1500A, nor `pc1403` the
  PC-1403H: name each machine the program runs on.
- **`.mem`, `.mem1`, `.mem2`** name the memory module a slot needs (`.mem ce161`); `machine(NAME)` and
  `mem(MODULE)` ask for them in a condition, so `.org` can follow from the machine and the module.
- **`--machine`, `--mem`, `--mem1`, `--mem2`** (and the request's `machine`, `mem`, `mem1`, `mem2`) stand in for the
  source's `.machine` and slot directives: one source, assembled for the machine and module a preset names.
- **The program's metadata for the loaders:** the request answer's `program` gives `machines` (for `machine`) and
  `mem`; the debug info (`.dbg.json`) gives `machines`, `mem`, `entry`, `entry_bank` and `usage`.
- **`.breakpoint ADDR [, ADDR…]`:** where a debugger stops, each once; metadata in the debug info (`breakpoints`) and
  the request answer's `program`, no bytes. Calc-U's debugger sets them when it loads the program.
- **`--max-errors=N`** works like `--max-errors N`, as `--cpu=`, `--machine=` and `--mem…=` already did.
- **"too many errors; stopped reporting after N"** is a note, no longer an error: the summary counts the errors shown
  (`--max-errors 2` gave "3 errors" after two).
- **Exit codes alike in every command:** an input that cannot be read (`disasm`'s image or `--names` file,
  `convert`'s source) or an empty image exits with 1, as the assembler's missing source does; 2 stays for a wrong
  command line and a file that cannot be written. `--help` lists the three codes.
- **The warnings for `.entry` and `.usage` without `.machine`** say what is missing: the machine a loader such as sde
  makes its file for (they spoke of a loadable file, which cuasm no longer writes).
- **"no form of `ld` takes these operands"** lists only the forms that take the first operand as written, when
  there are any, and at most 12 forms, then how many more (`ld (hl), (hl)` listed all 132 forms of `ld`).
- **`-W size` and the request's `warn_size` are gone:** no check ever gave the notes they promised. `-W size` is now
  an unknown warning, and a request with `warn_size` is refused.

## [0.9.1] - 2026-12-09
- **Built-in includes:** cuasm holds the machines' include files (`PC1403.inc`, `PC1500.inc`, `PC1600.inc` and
  the rest of the SDK's `machines/*/include/`), so `.include "PC1600.inc"` assembles without `-I` and without the
  SDK: in sde and Calc-U too, once they use this cuasm. A real file of that name still wins. `cuasm include` lists,
  prints or exports them.
- **`cuasm convert --from zasm`** converts `#define NAME value` (to `NAME ?= value`), a `#code` in each branch of
  an `#if`, and a segment name with a `.` (`#code M.BIN, A`), as the Zasm online assembler's PC-1600 programs write.

## [0.9.0] - 2026-12-08
- **Plain binaries only:** cuasm writes each output as its bytes, without a header or tape; `sde` makes the file the
  machine loads. `.machine`, `.entry` and the new `.usage` are metadata for it.
- **The manual** (`docs/manual.md`, and `cuasm-manual.pdf` with every release).

## [0.7.0] - 2026-12-08
- **The request/answer API** in the library (`cuasm::request`): JSON in, JSON out, shared by cuasm-wasm and
  sharpdx's `cuasm_assemble`.

## [0.6.0] - 2026-12-08
- **LH5801 vector calls** `vej 0xF8` … `vej 0xFE` (undocumented) assemble and disassemble.

## [0.5.0] - 2026-12-08
- **Disassembler:** `cuasm disasm` turns a binary back into cuasm source that reassembles to the same bytes.
- **Undocumented Z80 instructions** with `.cpu z80u`.

## [0.4.0] - 2026-12-08
- **Z80** (the PC-1600), and `cuasm convert --from zasm`.

## [0.3.0] - 2026-12-07
- **LH5801/LH5803** (the PC-1500, the PC-1600's second CPU), and `cuasm convert --from sdas|tasm`.

## [0.2.0] - 2026-12-07
- **cuasm in WebAssembly** (`cuasm-wasm.tar.gz`), for the Calc-U-SDK's VS Code extension.

## [0.1.0] - 2026-12-07
- **First version:** one assembler and syntax for the SC61860 (PC-1403), with listing, symbols, debug info,
  conditional assembly, macros and `cuasm convert --from sc61`.
