#!/usr/bin/env bash
# Puts the DuckDB extensions listed in scripts/duckdb-extensions.txt into
# app/public/duckdb-extensions/<version>/wasm_eh/, where the web version loads them from.
# Downloads are cached in target/duckdb-extensions/ and checked against their SHA-256, so a
# rebuild needs no network and a changed file is refused.
set -euo pipefail
cd "$(dirname "$0")/.."

# The DuckDB version inside the pinned @duckdb/duckdb-wasm (SELECT version() in the page).
DUCKDB_VERSION=v2.0.1
PLATFORM=wasm_eh
CACHE="target/duckdb-extensions/$DUCKDB_VERSION/$PLATFORM"
OUT="app/public/duckdb-extensions/$DUCKDB_VERSION/$PLATFORM"

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

mkdir -p "$CACHE"
rm -rf app/public/duckdb-extensions
mkdir -p "$OUT"
while read -r name _mode hash; do
  case "$name" in ''|'#'*) continue ;; esac
  file="$name.duckdb_extension.wasm"
  if [ ! -f "$CACHE/$file" ] || [ "$(sha256 "$CACHE/$file")" != "$hash" ]; then
    echo "downloading the DuckDB $name extension ($DUCKDB_VERSION)"
    curl -sSfL -o "$CACHE/$file.part" "https://extensions.duckdb.org/$DUCKDB_VERSION/$PLATFORM/$file"
    mv "$CACHE/$file.part" "$CACHE/$file"
  fi
  actual="$(sha256 "$CACHE/$file")"
  if [ "$actual" != "$hash" ]; then
    echo "error: $file has SHA-256 $actual, expected $hash" >&2
    rm -f "$CACHE/$file"
    exit 1
  fi
  cp "$CACHE/$file" "$OUT/$file"
done < scripts/duckdb-extensions.txt
