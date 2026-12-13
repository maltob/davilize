#!/usr/bin/env bash
# Puts the DuckDB extensions listed in scripts/duckdb-extensions.txt into
# app/public/duckdb-extensions/<version>/<platform>/, where the web version loads them from. The
# platforms are wasm_eh and, for the engine with threads, wasm_threads.
# Downloads are cached in target/duckdb-extensions/ and checked against their SHA-256, so a
# rebuild needs no network and a changed file is refused. The spatial extension (27 MB) is stored
# as a .gz file, which the page unpacks (app/src/web/packed.ts).
set -euo pipefail
cd "$(dirname "$0")/.."

# The DuckDB version inside the pinned @duckdb/duckdb-wasm (SELECT version() in the page).
DUCKDB_VERSION=v2.0.1

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

fetch() {
  local name="$1" platform="$2" hash="$3" actual
  local CACHE="target/duckdb-extensions/$DUCKDB_VERSION/$platform"
  local OUT="app/public/duckdb-extensions/$DUCKDB_VERSION/$platform"
  local file="$name.duckdb_extension.wasm"
  mkdir -p "$CACHE" "$OUT"
  if [ ! -f "$CACHE/$file" ] || [ "$(sha256 "$CACHE/$file")" != "$hash" ]; then
    echo "downloading the DuckDB $name extension ($DUCKDB_VERSION, $platform)"
    curl -sSfL -o "$CACHE/$file.part" "https://extensions.duckdb.org/$DUCKDB_VERSION/$platform/$file"
    mv "$CACHE/$file.part" "$CACHE/$file"
  fi
  actual="$(sha256 "$CACHE/$file")"
  if [ "$actual" != "$hash" ]; then
    echo "error: $file has SHA-256 $actual, expected $hash" >&2
    rm -f "$CACHE/$file"
    exit 1
  fi
  if [ "$name" = spatial ]; then gzip -9 -n -c "$CACHE/$file" > "$OUT/$file.gz"
  else cp "$CACHE/$file" "$OUT/$file"; fi
}

rm -rf app/public/duckdb-extensions
while read -r name _mode hash threads_hash; do
  case "$name" in ''|'#'*) continue ;; esac
  fetch "$name" wasm_eh "$hash"
  fetch "$name" wasm_threads "$threads_hash"
done < scripts/duckdb-extensions.txt
