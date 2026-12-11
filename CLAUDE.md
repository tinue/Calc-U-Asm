# Calc-U-Asm: working rules for Claude

cuasm is in maintenance: fixes and small features go onto the current `dev-X.Y.Z` branch, one at a time. Open items
are in TODO.md; docs/development.md says how to build and test.

## A change

- **Before a commit:** `cargo test`, `cargo clippy --all-targets -- -D warnings` (also with
  `--no-default-features -p cuasm`), `cargo fmt --check`; and the `oracle/` scripts that cover what changed
  (`release.yaml` runs them all; docs/development.md, *Run the tests*).
- **The syntax** is specified in `docs/syntax.md`; a change to it updates that file, the manual
  (`docs/manual.md`) and CHANGELOG.md. A change to the CLI updates the manual too. A new directive,
  function or mnemonic reaches the SDK's highlighting through `Calc-U-SDK/tools/cuasm-grammar.js` (regenerated
  there; `tools/check` fails while it is stale).
- **The consumers** see a change only after a release and their re-pin: Calc-U-SDK (`install.sh` pins the binary
  and cuasm-wasm), sharpdx (`~/Development/sharp/common/Sharp-Data-Exchange`, through the SHA-1 mirror) and through
  it Calc-U (libsharpdx). Check a change they will see there before releasing: `release train local` in
  `../Calc-U` builds all of them from the checkouts (no release, no GitHub; overrides only in git-ignored
  places), then the SDK's `tools/check`. `--check`/`--strict` first require clean/pushed checkouts.
- Never run the SDK's `python/run_tests.sh` unasked (it opens about 14 emulator windows).

## Release

The global rule (ReleaseIt `release`), then `tools/sha1-mirror.sh`, then re-pin the consumers (SDK, sharpdx, Calc-U).

## Where things are

- Code: `files.rs` → `lexer.rs` → `parser.rs` → `asm/` (`mod.rs`, `symbols.rs`, `load.rs`, `pass1.rs`,
  `pass2.rs`) → `listing.rs`, `json.rs`; `machine.rs`, `loadable.rs`; `cpu/`; `convert/`; `disasm`; `request`.
- Built-in includes: `crates/cuasm/include/`, exported from the ROM-Dev projects, never edited here
  (docs/development.md, *Update the built-in includes*).
- WASM: `cuasm-wasm`'s doc comment is the request/answer spec; the SDK extension's `cuasm.js` points to it.
- Corpora the oracles read: SC61860 `~/Development/sharp/PC-1403/PC-1403-ROM-Dev/disasm/rom/**/*.asm`; LH5801 and
  Z80 `../Calc-U-SDK/machines/pc1500|pc1600/disasm/**`.
