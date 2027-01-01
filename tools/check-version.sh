#!/bin/sh
# Les extensions sont compilées et essayées avec la même version de Genkano.
set -eu
cd "$(dirname "$0")/.."
version=$(cat tools/genkano-version)
for file in Cargo.toml extensions/Cargo.toml; do
    if grep 'Genkano/genkano"' "$file" | grep -vF "tag = \"$version\""; then
        echo "$file ne suit pas $version, écrite dans tools/genkano-version" >&2
        exit 1
    fi
done
