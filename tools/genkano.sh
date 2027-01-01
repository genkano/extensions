#!/bin/sh
# Installe dans target/genkano la version de Genkano où les extensions sont essayées.
set -eu
cd "$(dirname "$0")/.."
cargo install --quiet --locked --debug --root target/genkano --git https://github.com/Genkano/genkano \
    --tag "$(cat tools/genkano-version)" genkano-server
