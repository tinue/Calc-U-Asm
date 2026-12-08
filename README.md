# cuasm

One assembler for the [Calc-U-SDK](../Calc-U-SDK): SC61860, LH5801/LH5803 and Z80 in one syntax, with a listing,
a `.SYMBOLS:` file and `calcu-asm-debug` JSON for the Calc-U debugger, and the disassembler that turns their machine
code back into that syntax. The syntax is in [docs/syntax.md](docs/syntax.md).

CPUs: SC61860 (PC-1403), LH5801/LH5803 (PC-1500, the PC-1600's second CPU), Z80 (PC-1600; `.cpu z80u` adds the
undocumented instructions). `cuasm convert --from sc61|sdas|tasm|zasm` rewrites a source written for another
assembler into cuasm syntax.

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
| `oracle/` | checks against the corpora in the sibling repositories and the recorded answers of other assemblers and disassemblers (`oracle/expected/`) |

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

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE).
