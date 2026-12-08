# cuasm

One assembler for the [Calc-U-SDK](../Calc-U-SDK): SC61860, LH5801/LH5803 and Z80 in one syntax, with a listing,
a `.SYMBOLS:` file and `calcu-asm-debug` JSON for the Calc-U debugger, and the disassembler that turns their machine
code back into that syntax. The plan is in [PLAN.md](PLAN.md), the syntax in [docs/syntax.md](docs/syntax.md).

**Status: milestone M4 (0.5.0) done.** SC61860 (PC-1403), LH5801/LH5803 (PC-1500, the PC-1600's second
CPU) and the Z80 (PC-1600) are done and released (M1–M3, 0.4.0). M4 adds the undocumented Z80 instructions
(`.cpu z80u`), the decoder in the library (`cuasm::disasm`) and `cuasm disasm`; its three gates pass.

## Build and use

```sh
cargo build --release
target/release/cuasm --list --sym --debug program.asm   # program.bin, .lst, .sym, .dbg.json
target/release/cuasm --help
```

## Disassembling

`cuasm disasm` turns a binary image back into cuasm source, a linear sweep that reassembles to the same bytes under
the same `.cpu`. Names come from `--names` (a `.sym`, a `.dbg.json` or a cuasm source such as an `.inc`; where
the file tells them apart, a label wins over a constant of the same address, and between constants the width the
source writes the value with: `0x0015` for an address, `0x15` for a Z80 port), `--data A-B` ranges are `.db`.
With this `hello.asm`,

```asm
        .cpu    z80
PUTCHAR = 0x0050
        .org    0x8000
START:  ld      hl, TEXT
.next:  ld      a, (hl)
        or      a
        ret     z
        call    PUTCHAR
        inc     hl
        jr      .next
TEXT:   .db     "HI", 0
```

```sh
target/release/cuasm --debug hello.asm                    # hello.bin, hello.dbg.json
target/release/cuasm disasm --cpu z80 --org 0x8000 --names hello.dbg.json --data 0x800C-0x800E hello.bin
```

```asm
; cuasm disasm --cpu z80 --org 0x8000 --names hello.dbg.json --data 0x800C-0x800E hello.bin
; Image: hello.bin  (15 bytes at 8000), MD5 4bfa02f44a2e704b1851ad2caca8ce0b
	.cpu z80
PUTCHAR          = 0x0050
	.org 0x8000
START:
	ld hl, TEXT                     ; 8000  210c80
	ld a, (hl)                      ; 8003  7e
	or a                            ; 8004  b7
	ret z                           ; 8005  c8
	call PUTCHAR                    ; 8006  cd5000
	inc hl                          ; 8009  23
	jr 0x8003                       ; 800A  18f7
TEXT:
	.db 0x48, 0x49, 0x00            ; 800C  484900
```

(`hello.asm`'s local label `.next` is not in the names: locals are left out.) `--json` writes one object per
instruction (`addr, len, bytes, text, mnem, ops, flow, target, undoc, data`), and with `--at 0x8006,…` only those
instructions. What the decoder guarantees and how it spells things is in [docs/syntax.md](docs/syntax.md) §12.

## Layout

| Path | |
|---|---|
| `crates/cuasm` | the library: lexer, parser, passes, CPUs (`src/cpu/`), listing, JSON, converters (`src/convert/`), the decoder (`src/disasm.rs`), the JSON request/answer API (`src/request.rs`, feature `request`; its doc comment is the spec); no file I/O |
| `crates/cuasm-cli` | the `cuasm` binary: a file-system resolver, the options, `convert` and `disasm` (`src/disasm.rs`) |
| `crates/cuasm-wasm` | the library in WebAssembly for the SDK's VS Code extension: a thin wrapper: `assemble` calls `cuasm::request` |
| `tools/build-wasm.sh` | builds it into `target/cuasm-wasm/` and `target/cuasm-wasm.tar.gz`, the release asset |
| `crates/cuasm/tests/golden` | golden sources and their listing, debug info, symbols, diagnostics and bytes |
| `oracle/` | checks against the corpora in the sibling repositories |

## Tests

```sh
cargo test                                   # unit and golden tests, a 2-second fuzz run
CUASM_BLESS=1 cargo test golden              # rewrite the golden files (review the diff!)
CUASM_FUZZ_SECS=3600 cargo test --release fuzz -- --nocapture   # the one-hour fuzz run
cargo build --release && oracle/m0_dumps.py  # M0 proof: 69 corpus dumps as data-only sources, all IDENTICAL
tools/build-wasm.sh && oracle/m1c_wasm.js     # M1c proof: the WASM build writes what the CLI writes
python3 oracle/m4_roundtrip.py && python3 oracle/m4_oracles.py && python3 oracle/m4_corpus.py  # M4's three gates
```

`tools/build-wasm.sh` needs `rustup target add wasm32-unknown-unknown` and the wasm-bindgen CLI of the version
`crates/cuasm-wasm/Cargo.toml` pins (`cargo install wasm-bindgen-cli --version … --locked`); `oracle/m1c_wasm.js`
needs node.

`oracle/m0_dumps.py` and the M4 scripts run the release build. `m0_dumps.py` and `m4_roundtrip.py` need the
ROM-Dev and SDK checkouts, `m4_corpus.py` the SDK's (`CUASM_SHARP`, default `~/Development/sharp`; `CUASM_SDK`,
default `../Calc-U-SDK`).

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE).
