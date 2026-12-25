#!/usr/bin/env bash
# Builds the browser version: packaging/web/dist/ opens with any static server
# (e.g. `python3 -m http.server -d packaging/web/dist`) or together with a machine: `sts net-card --demo --web packaging/web/dist`. Needs:
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version <the wasm-bindgen version in Cargo.lock>
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$HERE/../.."
cargo build -p sts-ui --release --target wasm32-unknown-unknown
rm -rf "$HERE/dist" && mkdir -p "$HERE/dist"
wasm-bindgen --target web --no-typescript --remove-name-section --out-dir "$HERE/dist" --out-name sts-ui \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/sts-ui.wasm"
cp "$HERE/index.html" "$HERE/../../crates/sts-ui/assets/icon.png" "$HERE/dist/"
gzip -9kn "$HERE"/dist/*   # the network card and `sts net-card --web` serve the compressed files
echo "Ready: $HERE/dist"
