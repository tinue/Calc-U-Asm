# Developing cuasm

How the repository is laid out, how to build and test it, and what the release checks. Using cuasm is in the
[manual](manual.md); the syntax's normative rules are in [syntax.md](syntax.md).

## Build

```sh
cargo build --release           # target/release/cuasm
target/release/cuasm --help
```

## Layout

| Path | |
|---|---|
| `crates/cuasm` | the library: lexer, parser, passes, CPUs (`src/cpu/`), listing, JSON, converters (`src/convert/`), the decoder (`src/disasm.rs`), the JSON request/answer API (`src/request.rs`, feature `request`; its doc comment is the spec); no file I/O |
| `crates/cuasm-cli` | the `cuasm` binary: a file-system resolver, the options, `convert`, `disasm` (`src/disasm.rs`) and `include` |
| `crates/cuasm/include` | the built-in includes (`src/builtin.rs`), exported from the ROM-Dev projects: never edit them here |
| `crates/cuasm-wasm` | the library in WebAssembly for the SDK's VS Code extension: a thin wrapper: `assemble` calls `cuasm::request` |
| `tools/build-wasm.sh` | builds it into `target/cuasm-wasm/` and `target/cuasm-wasm.tar.gz`, the release asset |
| `tables/` | the instruction tables of each CPU, read by `crates/cuasm/build.rs` |
| `crates/cuasm/tests/golden` | golden sources and their listing, debug info, symbols, diagnostics and bytes |
| `oracle/` | checks against the corpora in the sibling repositories and the recorded answers of other assemblers and disassemblers (`oracle/expected/`) |
| `docs/` | the [manual](manual.md), the [syntax](syntax.md), this file |

## Tests

```sh
cargo test                                   # unit and golden tests, a 2-second fuzz run
CUASM_BLESS=1 cargo test golden              # rewrite the golden files (review the diff!)
CUASM_FUZZ_SECS=3600 cargo test --release fuzz -- --nocapture   # the one-hour fuzz run
cargo build --release && python3 oracle/dumps.py   # 69 corpus dumps as data-only sources, all IDENTICAL
tools/build-wasm.sh && node oracle/wasm.js           # the WASM build writes what the CLI writes
```

The other scripts in `oracle/` (each says what it checks in its header), all of them listed in `release.yaml`'s
`checks`: per CPU a sweep against an old assembler's recorded answers and a round trip through a decoder
(`sc61860_*`, `lh5801_*`, `z80_*`), the converters on old corpora (`convert_*`), and the disassembler
(`disasm_*`).

`tools/build-wasm.sh` needs `rustup target add wasm32-unknown-unknown` and the wasm-bindgen CLI of the version
`crates/cuasm-wasm/Cargo.toml` pins (`cargo install wasm-bindgen-cli --version … --locked`); `oracle/wasm.js`
needs node.

The oracle scripts run the release build. They read the ROM-Dev and SDK checkouts (`CUASM_SHARP`, default
`~/Development/sharp`; `CUASM_SDK`, default `../Calc-U-SDK`).

## Trying a change in the consumers

The consumers take cuasm only through releases (see *Releases*). To see a change in them before a release, run
ReleaseIt's `release train local` in `../Calc-U` (its `release-train.yaml`). It builds, from the checkouts as they
are and in pin order:

1. cuasm: the binary and `target/cuasm-wasm` (`local_build` in `release.yaml`).
2. sde: against this checkout, through a cargo patch in its `target/train-local/` (`tools/pin-cuasm.sh --local`,
   `tools/build-local.sh`).
3. Calc-U-SDK: its `toolchain/` takes this binary and WASM build (`CUASM_DIR`, `CUASM_WASM_DIR`).
4. The Calc-U-1600 and Calc-U-1403 apps: against that libsharpdx, in `build/local-<n>`
   (`tools/sharpdx/refresh.sh --local`, `tools/run_qt.sh <n> --local`).

It doesn't use git or GitHub. Every override lives in a git-ignored place: no pin, manifest, lock file or vendored
library changes, so a local build can't reach a release. `--check` first requires every checkout to be clean.
`--strict` also requires each one to be pushed, as `release train run` does before it starts. `--only`, `--skip`
and `--from` select members. A changed built-in include still needs the real re-pin of the SDK, and its
`tools/check` says so.

## The built-in includes

The machines' include files are generated in the ROM-Dev projects, from their annotated ROMs: PC-1403-ROM-Dev
(`disasm/tools/export-inc.py`, `PC1403.inc`) and PC-1600-ROM-Dev (`tools/export-inc-lh5801.py`,
`tools/export-inc-pc1600.py`: the PC-1500's, CE-150's, CE-158's and PC-1600's). Their `--export` writes them into
`crates/cuasm/include/<machine>/` here; `oracle/includes.py` (in `release.yaml`) checks that the copies are
current and that the SDK's templates assemble without `-I`. A new or removed file needs its line in
`src/builtin.rs`.

They travel one way, along the pins of the release train: ROM-Dev → cuasm → Calc-U-SDK (its pin `update` runs
`cuasm include --export machines`, and its `tools/check` compares `machines/*/include/` with the pinned cuasm),
sde → Calc-U. The SDK never sends them back here, so the train has no cycle.

## The manual

`docs/manual.md` is the user's manual; `docs/syntax.md` stays the normative spec. A change to the syntax or the CLI
updates both. `python3 oracle/manual.py` assembles every ```` ```asm ```` block of the manual and the README (an
HTML comment before a block marks it `skip`, `cpu NAME` or `error "text"`; the script's header says how).

The PDF: `tools/manual-pdf.sh` writes `target/cuasm-manual.pdf` through pandoc and Typst, with the Mermaid diagrams
rendered by mermaid-cli (`tools/manual-pdf/`, a copy of md2pdf). It needs pandoc, typst and node, and `npm ci` in
`tools/manual-pdf/` once. The release workflow's `build-manual` job builds it for every release.

## Releases

`release.yaml` (ReleaseIt) lists the checks run on the Mac before a pre-release; `.github/workflows/release.yml`
builds the platform binaries and `cuasm-wasm.tar.gz` on the pre-release tag and publishes the GitHub release.
