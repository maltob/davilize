# ripbi-core 0.13.0, patched

The [ripbi-core](https://github.com/bgarcevic/ripbi) 0.13.0 release from crates.io (MIT OR Apache-2.0), with tests, examples and docs removed. The workspace uses it through `[patch.crates-io]` in the root `Cargo.toml`.

One addition, so the browser can read a `.pbix` data model, which it holds in memory, not in a file:

- `ingest::semantic_model_from_archive_bytes(bytes, name)`: reads a PBIX/PBIT archive from memory (`src/ingest.rs`).
- `archive::model_from_bytes` and a shared `archive::model_from`, which is generic over the reader (`src/ingest/archive.rs`).
- `abf::load_in_memory`: decodes the compressed `DataModel` into a `Vec` in place of a `tempfile` (`src/ingest/abf/mod.rs`).

Nothing else changed. Drop the patch when upstream offers a bytes-based reader.
