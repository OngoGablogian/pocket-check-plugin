#!/bin/sh
# Builds the Pocket-Check command-line tool AND the plugin in one go (macOS / Linux).
#   ./build.sh
# Results go in ./dist/ :
#   dist/Pocket-Check               the command-line tool
#   dist/plugin/plugin.wasm + .json the pupdate / Pocket Sync plugin
# Needs Rust (https://rustup.rs). The WebAssembly target is added automatically.
set -e
cd "$(dirname "$0")"

echo "== Tests"
cargo test -p pocket-check-core -p pocket-check-cli

echo "== Command-line tool"
cargo build -p pocket-check-cli --release

echo "== Plugin"
rustup target add wasm32-wasip1 >/dev/null
cargo build -p plugin --target wasm32-wasip1 --release

mkdir -p dist/plugin
cp target/release/Pocket-Check dist/
cp target/wasm32-wasip1/release/plugin.wasm target/wasm32-wasip1/release/plugin.json dist/plugin/
echo
echo "Done:"
find dist -type f | sed 's/^/  /'
