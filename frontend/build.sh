#!/usr/bin/env sh
set -eu
cd "$(dirname "$0")"
cargo build --release --locked --target wasm32-unknown-unknown
rm -rf dist
wasm-bindgen --target web --no-typescript --out-dir dist --out-name veilgate target/wasm32-unknown-unknown/release/veilgate-dashboard.wasm
version=$(sha256sum dist/veilgate_bg.wasm dist/veilgate.js boot.js build.sh | sha256sum | cut -c1-16)
mkdir -p "dist/app/$version"
mv dist/veilgate.js dist/veilgate_bg.wasm dist/snippets "dist/app/$version/"
cp boot.js "dist/app/$version/"
sed "s|/boot.js|/app/$version/boot.js|" index.html > dist/index.html
cp assets/* dist/
