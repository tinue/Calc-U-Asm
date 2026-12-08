# To do

Open items of cuasm. Items of the apps are in Calc-U's TODO files, the SDK's in its own.

## 0.9.0

- **Final releases** after the user's manual tests (Calc-U-SDK `MANUAL-TESTS.md`) of the v0.9.0-pre set: `--rc`
  and `--release` of cuasm, sharpdx and the SDK; then the Calc-U products, once libsharpdx is refreshed from
  sharpdx's final tag (that gives Calc-U `.usage`).

## cuasm

- **SHA-1 mirror:** Rust consumers fetch cuasm from `github.com/tinue/Calc-U-Asm-sha1` (`tools/sha1-mirror.sh` after
  every release), because Cargo cannot fetch SHA-256 repositories. Retire it once stable Cargo can: watch
  rust-lang/cargo#14942 (git2 0.22, libgit2 v2) and cargo#16939 (`-Zgit=sha256` on nightly first).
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
- **`.entry` and `.usage` in the JSON answer and `.dbg.json`:** neither carries them yet; add if a tool needs them.
- **`release.yaml`** lost the ROM-Devs' cuasm checks when their `cuasm-gate*.py` went: add each ROM-Dev's cuasm
  verification (`CUASM=$PWD/target/release/cuasm …`).
- **`-W size` does nothing:** the option is parsed (`Warnings::size`, the request's `warn_size`) but no check reads it,
  so it never gives a note. Implement the notes (`call X` could be `cal`, `jp` could be `jr`, …) or drop the option;
  the manual says it gives none.
- **`cuasm disasm --help` and `cuasm convert --help`** answer "unknown option"; each should print the usage.
- **`cuasm convert --from tasm` refuses TASM's `SCF`** (`tasm5801.tab` defines it as FB, `sec`); `CALL`/`RET` convert.

## With the apps

- **A `.asm` loaded through Calc-U's GUI** (Load Program…, a drop) gets no debug info; only DAP carries it. Needs a
  design.
- **Calc-U's `CuasmListing`** merges the lines of several banks into one listing, with a warning.
- **sde** stores a `.asm` as text when it is put to a disk image or host drive, and `put --raw` sends the text. These
  are defaults that may be revisited.
