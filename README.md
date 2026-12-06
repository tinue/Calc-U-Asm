# cuasm

One assembler for the [Calc-U-SDK](../Calc-U-SDK): SC61860, LH5801/LH5803 and Z80 in one syntax, with a listing,
a `.SYMBOLS:` file and `calcu-asm-debug` JSON for the Calc-U debugger. The plan is in [PLAN.md](PLAN.md), the
syntax in [docs/syntax.md](docs/syntax.md).

**Status: milestone M0.** The core (syntax, expressions, symbols, directives, banks, phases, outputs, listing,
debug info, diagnostics) works with the data-only CPU `none`. The real CPUs follow: SC61860 (M1), LH5801/LH5803
(M2), Z80 (M3).

## Build and use

```sh
cargo build --release
target/release/cuasm --list --sym --debug program.asm   # program.bin, .lst, .sym, .dbg.json
target/release/cuasm --help
```

## Layout

| Path | |
|---|---|
| `crates/cuasm` | the library: lexer, parser, passes, CPUs (`src/cpu/`), listing, JSON; no dependencies, no file I/O |
| `crates/cuasm-cli` | the `cuasm` binary: a file-system resolver and the options |
| `crates/cuasm/tests/golden` | golden sources and their listing, debug info, symbols, diagnostics and bytes |
| `oracle/` | checks against the corpora in the sibling repositories |

## Tests

```sh
cargo test                                   # unit and golden tests, a 2-second fuzz run
CUASM_BLESS=1 cargo test golden              # rewrite the golden files (review the diff!)
CUASM_FUZZ_SECS=3600 cargo test --release fuzz -- --nocapture   # the one-hour fuzz run
cargo build --release && oracle/m0_dumps.py  # M0 proof: 69 corpus dumps as data-only sources, all IDENTICAL
```

`oracle/m0_dumps.py` needs the ROM-Dev and SDK checkouts (`CUASM_SHARP`, default `~/Development/sharp`;
`CUASM_SDK`, default `../Calc-U-SDK`).

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE).
