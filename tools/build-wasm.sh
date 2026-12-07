#!/bin/sh
# Builds cuasm for the VS Code extension (PLAN §11, M1c): the library in WebAssembly with its Node.js glue, into
# target/cuasm-wasm/, and packs it as target/cuasm-wasm.tar.gz, the release asset the SDK's install.sh downloads.
#
# Needs the wasm32-unknown-unknown target (rustup target add wasm32-unknown-unknown) and the wasm-bindgen CLI of the
# version crates/cuasm-wasm pins (cargo install wasm-bindgen-cli --version <it> --locked).
set -eu
cd "$(dirname "$0")/.."
want=$(sed -n 's/^wasm-bindgen = "=\(.*\)"/\1/p' crates/cuasm-wasm/Cargo.toml)
have=$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2 || true)
if [ "$have" != "$want" ]; then
    echo "build-wasm: needs wasm-bindgen $want (have: ${have:-none}): cargo install wasm-bindgen-cli --version $want --locked" >&2
    exit 1
fi
cargo build --release --locked -p cuasm-wasm --target wasm32-unknown-unknown
out=target/cuasm-wasm
rm -rf "$out" target/cuasm-wasm.tar.gz
wasm-bindgen --target nodejs --no-typescript --out-dir "$out" target/wasm32-unknown-unknown/release/cuasm_wasm.wasm
cp LICENSE "$out/LICENSE"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
printf '{"name": "cuasm-wasm", "version": "%s"}\n' "$version" > "$out/version.json"
tar -C target -czf target/cuasm-wasm.tar.gz cuasm-wasm
ls -l "$out" target/cuasm-wasm.tar.gz
