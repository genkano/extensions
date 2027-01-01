#!/bin/sh
# Installe dans target/genkano la version de Genkano où les extensions sont essayées, avec
# l'extension livrée qui relie les appareils ESPHome, donc les relais Bluetooth.
set -eu
cd "$(dirname "$0")/.."
version=$(cat tools/genkano-version)
source=target/genkano/source
if [ ! -d "$source" ]; then
    git clone --quiet --depth 1 --branch "$version" https://github.com/Genkano/genkano "$source"
elif [ "$(git -C "$source" describe --tags --exact-match 2>/dev/null)" != "$version" ]; then
    git -C "$source" fetch --quiet --depth 1 origin "refs/tags/$version:refs/tags/$version"
    git -C "$source" checkout --quiet "$version"
fi
CARGO_TARGET_DIR=$PWD/target/genkano-build
export CARGO_TARGET_DIR
cargo build --quiet --locked --manifest-path "$source/Cargo.toml" -p genkano-server
cargo build --quiet --locked --release --manifest-path "$source/extensions/Cargo.toml" -p esphome --target wasm32-wasip2
mkdir -p target/genkano/bin target/genkano/shipped
cp "$CARGO_TARGET_DIR/debug/genkano" target/genkano/bin/
cp "$CARGO_TARGET_DIR/wasm32-wasip2/release/esphome.wasm" target/genkano/shipped/
