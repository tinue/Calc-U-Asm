# To do

Open items of cuasm. Items of the apps are in Calc-U's TODO files, the SDK's in its own.

## cuasm

- **Relative jumps across the end of memory:** `jrp 0x10002` at FFFC is written unwrapped; it reassembles, and
  Calc-U's tests rely on that. Decide whether a target past FFFF wraps or is an error.
- **LH5801 FD 08 / FD 4A:** cuasm assembles and decodes them as `ldx x` / `stx x`; Calc-U's LH5801 core treats them
  as illegal (2 bytes), and Calc-U's decoder sweep has an exception for them. Settle which is right on the hardware.
- **One mnemonic per opcode** (idea): SC61860 has duplicate opcodes with alternating names (`nopt` 68/6A, `liih`
  73/76/77, `nopw` CD/D3/D9). One name each, the duplicates decoded as `.db`, would make the tables simpler.
- **Not publishable as a crate:** `crates/cuasm/build.rs` reads `../../tables/`; a crates.io package would need the
  tables inside the crate.
- **SC61860 `.case` lines** are not covered by the disassembler's corpus gate (`oracle/disasm_corpus.py`): they carry no
  byte comment.

- **A source-level name for loadable files** (idea): the header name of a `.tap`, `.ce158.bin` or `.pc1600.bin`
  is the source's stem unless `--name` gives one. `instrquirks_1500a` (17 characters, the CE-158 takes 16) and
  `timerflags` (10, a PC-1403 tape 7) get a cut name with a warning when Calc-U or `sde` assemble the `.asm`; Calc-U
  has no `--name`. A directive (`.name`) would carry the name to every tool; renaming the files is the other way.
- **`cuasm disasm --help` and `cuasm convert --help`** answer "unknown option"; each should print the usage.
- **`cuasm convert --from tasm` refuses TASM's `SCF`** (`tasm5801.tab` defines it as FB, `sec`); `CALL`/`RET` convert.

## With the apps

- **A `.asm` loaded through Calc-U's GUI** (Load Program…, a drop) gets no debug info; only DAP carries it. Needs a
  design.
- **Calc-U's `CuasmListing`** merges the lines of several banks into one listing, with a warning.
- **sde** stores a `.asm` as text when it is put to a disk image or host drive, and `put --raw` sends the text. These
  are defaults that may be revisited.
