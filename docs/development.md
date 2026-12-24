# Developing cuasm

This file describes the layout of the repository, how to build and test cuasm, and what a release checks. The
[manual](manual.md) describes how to use cuasm. [syntax.md](syntax.md) holds the normative rules of the syntax.

## Build cuasm

```sh
cargo build --release           # writes target/release/cuasm
target/release/cuasm --help
```

## Repository layout

| Path | Content |
|---|---|
| `crates/cuasm` | The library: the lexer, the parser, the passes, the CPUs (`src/cpu/`), the listing, the JSON output, the converters (`src/convert/`), the decoder (`src/disasm.rs`), and the JSON request and answer API (`src/request.rs`, feature `request`). The doc comment of `src/request.rs` is the specification of the API. The library does no file I/O. |
| `crates/cuasm-cli` | The `cuasm` binary: a file-system resolver, the options, and the commands `convert`, `disasm` (`src/disasm.rs`), and `include`. |
| `crates/cuasm/include` | The built-in includes (`src/builtin.rs`), exported from the ROM-Dev projects. Never edit them here. |
| `crates/cuasm-wasm` | The library in WebAssembly, for the VS Code extension of the SDK. It is a thin wrapper: `assemble` calls `cuasm::request`. |
| `tools/build-wasm.sh` | Builds `cuasm-wasm` into `target/cuasm-wasm/` and `target/cuasm-wasm.tar.gz`. The tarball is a release asset. |
| `tables/` | The instruction table of each CPU. `crates/cuasm/build.rs` reads them. |
| `crates/cuasm/tests/golden` | Golden sources, with their listing, debug info, symbols, diagnostics, and bytes. |
| `oracle/` | Checks against the corpora in the sibling repositories, and against the recorded answers of other assemblers and disassemblers (`oracle/expected/`). |
| `docs/` | The [manual](manual.md), the [syntax](syntax.md), and this file. |

## Run the tests

```sh
cargo test                                   # unit and golden tests, and a 2-second fuzz run
CUASM_BLESS=1 cargo test golden              # rewrites the golden files: review the diff
CUASM_FUZZ_SECS=3600 cargo test --release fuzz -- --nocapture   # the one-hour fuzz run
cargo build --release && python3 oracle/dumps.py   # the corpus dumps as data-only sources, all IDENTICAL
tools/build-wasm.sh && node oracle/wasm.js           # checks that the WASM build writes what the CLI writes
```

The other scripts in `oracle/` each say in their header what they check. `release.yaml` lists all of them under
`checks`:

- For each CPU, a sweep against the recorded answers of an old assembler, and a round trip through a decoder:
  `sc61860_*`, `lh5801_*`, and `z80_*`.
- The converters on old corpora: `convert_*`.
- The disassembler: `disasm_*`.

The scripts have these requirements:

- `tools/build-wasm.sh` needs the target `wasm32-unknown-unknown` (`rustup target add wasm32-unknown-unknown`). It
  also needs the wasm-bindgen CLI at the version that `crates/cuasm-wasm/Cargo.toml` pins
  (`cargo install wasm-bindgen-cli --version … --locked`).
- `oracle/wasm.js` needs node.
- The oracle scripts run the release build. They read the ROM-Dev checkouts from `CUASM_SHARP`, which defaults to
  `~/Development/sharp`. They read the SDK checkout from `CUASM_SDK`, which defaults to `../Calc-U-SDK`.
- The Emscripten build in `release.yaml` needs the target `wasm32-unknown-emscripten` and `emcc` on the `PATH`.

## Try a change in the consumers before a release

The consumers get cuasm only through releases (see [Releases](#releases)). To try a change in them before a
release, run the ReleaseIt command `release train --local`. The `release-train.yaml` in `../Calc-U` defines the
train (`train:` in `release.yaml`). The command builds the checkouts as they are, in pin order:

1. cuasm: the binary and `target/cuasm-wasm` (`local_build` in `release.yaml`).
2. sde, against this checkout. A cargo patch in its `target/train-local/` points sde here (`tools/pin-cuasm.sh
   --local`, `tools/build-local.sh`).
3. Calc-U-SDK. Its `toolchain/` takes the binary and the WASM build of this checkout (`CUASM_DIR`,
   `CUASM_WASM_DIR`).
4. The Calc-U-1600 and Calc-U-1403 apps, against that libsharpdx, in `build/local-<n>`
   (`tools/sharpdx/refresh.sh --local`, `tools/run_qt.sh <n> --local`).

The local train has these properties:

- It does not use git or GitHub.
- Every override lives in a git-ignored place. No pin, manifest, lock file, or vendored library changes, so a local
  build cannot reach a release.
- `--check` first requires every checkout to be clean.
- `--strict` also requires every checkout to be pushed, as the other `release train` commands do before they start.
- `--only`, `--skip`, and `--from` select the members.

A changed built-in include still needs the real re-pin of the SDK. The `tools/check` of the SDK reports it.

## Update the built-in includes

The ROM-Dev projects generate the include files of the machines from their annotated ROMs:

- PC-1403-ROM-Dev: `disasm/tools/export-inc.py` writes `PC1261.inc`, `PC1350.inc`, `PC1360.inc`, `PC1401.inc`, `PC1403.inc`, `PC1421.inc`
  and `PC1460.inc`;
  its `disasm/tools/export-asm.py` copies them here, with the listings it publishes.
- PC-1600-ROM-Dev: `tools/export-inc-lh5801.py` and `tools/export-inc-pc1600.py` write the files for the PC-1500,
  the CE-150, the CE-158, and the PC-1600; run them with `--export`.

Either way they write into `crates/cuasm/include/<machine>/`.
Never edit the copies here.

- `oracle/includes.py`, which `release.yaml` runs, checks that the copies are current. It also checks that the
  templates of the SDK assemble without `-I`.
- A new or a removed file needs its line in `src/builtin.rs`.

The files travel one way, along the pins of the release train:

1. From ROM-Dev to cuasm, through `--export` (PC-1403-ROM-Dev: `export-asm.py`).
2. From cuasm to Calc-U-SDK. The pin `update` of the SDK runs `cuasm include --export machines`. The `tools/check`
   of the SDK compares `machines/*/include/` with the pinned cuasm.
3. From cuasm to sde, and from sde to Calc-U, inside the cuasm library.

The SDK never sends the files back here, so the train has no cycle.

## Keep the manual in step

`docs/manual.md` is the manual for users. `docs/syntax.md` stays the normative specification. A change to the
syntax or to the CLI updates both files.

`python3 oracle/manual.py` assembles every ```` ```asm ```` block of the manual and of the README. An HTML comment
before a block marks it as `skip`, `cpu NAME`, or `error "text"`. The header of the script describes the markers.

To build the PDF of the manual, run `tools/manual-pdf.sh`. It writes `target/cuasm-manual.pdf` through pandoc and
Typst. mermaid-cli renders the Mermaid diagrams. `tools/manual-pdf/` is a copy of md2pdf.

- The script needs pandoc, typst, and node.
- Run `npm ci` in `tools/manual-pdf/` once.
- The `build-manual` job of the release workflow builds the PDF for every release.

## Releases

`release.yaml` (ReleaseIt) lists the checks that run on the Mac before a pre-release. Then `release`
starts `.github/workflows/release.yml`, which only builds the assets. `release` collects them and publishes the
GitHub pre-release. Nothing else starts the workflow.
[macOS signing and notarization](../.github/macos-signing.md) describes how the release signs the macOS binary.
