# Davilize

A local-first business intelligence tool in the spirit of Tableau and Power BI. A Rust engine does the work, a desktop app (Tauri + React) is the designer, and a command-line tool refreshes the same reports headlessly, so a report built in the app can run on a schedule with no GUI.

Status: early (version 0.6). It works end to end on the paths listed below, but several parts have not been verified against real services. See [Status](#status).

**Try it in your browser:** <https://maltob.github.io/davilize/>, with no install. Your data stays on your machine; see [Web version](#web-version).

## What it does

- **Reads data** from CSV, Parquet, Arrow IPC, JSON and Excel (.xlsx) files, geographic files (GeoJSON, GeoPackage, shapefile, KML, FlatGeobuf), from SQLite, PostgreSQL, MySQL and MariaDB databases, and from web APIs that return JSON or CSV (with paging, and sign-in by password, token, API key or Microsoft account, for Microsoft Graph among others). Queries run in an embedded DuckDB, which spills to disk, so data larger than memory is fine. Aggregation is pushed down to SQL. Column types come from DuckDB's detection, and text columns in a CSV are also read as numbers or dates when their first 100 values say so (`$1,234.50`, `12%`, `(300)`, `n/a` among numbers, `Jan 5, 2025`); codes with leading zeros stay text. A chart never sums text: dropping a text field on a measure shelf counts it instead.
- **Designs reports** in the app: pick fields, drop them on shelves, and get a bar, line, area, combo, pie, treemap, scatter, histogram, box plot, heatmap, waterfall, map (of countries, states and provinces, geo file shapes or points, over bundled world outlines), KPI (or gauge) or table chart, with suggestions for which suits your fields. Add filters (on rows or on aggregates, including "has the words", which matches other forms of a word), calculated fields and typed parameters, and search a dataset's text columns from the data view.
- **Joins datasets** on matching columns, as inner, left, right or full joins, in the app or in the report file. A key can also look an IP address up in a CIDR network or an address range (VPN lists, ASNs, GeoIP databases), IPv4 or IPv6. A joined dataset can join others, and fields and charts use it like any other dataset.
- **Lays out dashboards** on a grid, with drag and keyboard editing and filters shared across visuals.
- **Exports** to HTML (interactive, optionally fully offline), SVG, PNG, PDF, CSV, Parquet and XLSX.
- **Publishes** a refreshed report to a folder, S3 (or S3-compatible storage) or SFTP, and can serve a folder over HTTP.
- **Refreshes from the CLI** with parameter overrides and stable exit codes, for cron or Task Scheduler.
- **Schedules** refreshes and publishes: a cron-style schedule in the report, run by `davilize schedule run` as a daemon or once with `--now` from Task Scheduler or cron.

A report is one deterministic JSON file (`.dvz`) that diffs cleanly and never holds credentials: secrets come from environment variables or, in the desktop app, the system keychain. See [docs/reports.md](docs/reports.md).

## Quick start

You need a recent Rust toolchain. The app also needs Node.js. On Linux, Tauri needs the WebKitGTK and GTK development packages; see `.github/workflows/ci.yml` for the list.

Build the CLI and try the examples:

```
cargo build --release -p dv-cli
target/release/davilize inspect examples/sample.csv
target/release/davilize refresh examples/sample.dvz --out out --format html,csv
target/release/davilize refresh examples/sample_dashboard.dvz --out out --format html --param region=South
```

The first build compiles DuckDB and takes several minutes.

Run the desktop app:

```
cd app
npm install
npm run tauri dev
```

## Command line

```
davilize inspect <file>                    Schema and column profile of a data file
davilize run-sql <file|report> "<sql>"     Run SQL over a data file or a report's datasets
davilize refresh <report> --out DIR --format html,svg,png,pdf,csv,parquet,xlsx
davilize publish <report> --target <folder|sftp://...|s3://...>
davilize serve <dir> [--refresh <report>]
davilize param list <report> [--json]      Show declared parameters
davilize schedule list <report>            Show schedules and their next run times
davilize schedule run <report> [--now]     Run schedules as a daemon, or once with --now
```

Exit codes: `0` ok, `2` usage, `3` input, `4` query or spec, `5` output, `6` publish or network. See the [command line reference](docs/cli.md) for every flag and the stability promise.

## Documentation

- [Getting started](docs/getting-started.md)
- [Command line reference and exit codes](docs/cli.md)
- [Changelog and upgrade notes](CHANGELOG.md)
- [Report files, datasets, filters, parameters and dashboards](docs/reports.md)
- [Publishing targets, credentials and the built-in server](docs/publishing.md)
- [Tableau and Power BI import and export](docs/interop.md)
- [Running scheduled reports](docs/scheduling.md)

## Layout

| Path | Contents |
|---|---|
| `crates/dv-core` | Report model, validation, errors |
| `crates/dv-engine` | DuckDB engine, connectors, spec-to-SQL compiler, calculated-field checks |
| `crates/dv-render` | Chart specs and exports (HTML, SVG, PNG, PDF, CSV, Parquet, XLSX) |
| `crates/dv-publish` | Folder, S3 and SFTP targets, static server |
| `crates/dv-cli` | The `davilize` binary |
| `app/` | Tauri shell (`src-tauri`) and React frontend (`src`) |
| `examples/` | Sample data and reports |

## Development

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
cd app && npx tsc --noEmit && npm test && npm run build
```

## Security notes

- Reports contain no secrets. Database sources hold a connection name, resolved from `DAVILIZE_CONN_<NAME>`. Publishing credentials come from environment variables only.
- Calculated-field expressions and dataset SQL are parsed by DuckDB and checked against an allowlist before any query runs, so a shared report cannot write or read files, attach databases or change settings.
- SFTP uses a pure-Rust client and checks host keys against `known_hosts`.

## Status

Verified: the Rust test suite, the CLI, HTML export and the desktop app on Windows, including the dashboard editor; the web version in Chromium, including interactive reports and click to filter; PostgreSQL, MySQL and MariaDB against live servers (in Docker); and `.pbix` and `.pbit` exports opened in Power BI Desktop, with query results matching Davilize's.

CI runs the tests, clippy and the format check on Windows, macOS and Linux. The `Security` workflow checks the Rust and npm packages for known vulnerabilities when they change, and once a week. A separate workflow builds the CLI and unsigned desktop installers (`.msi`, `.exe`, `.dmg`, `.deb`, `.rpm`, AppImage) on all three, as downloadable workflow artifacts. There are no signed or released installers and no auto-update yet.

Not yet verified: the installers and the app on macOS and Linux, publishing to a real S3 service or a live SFTP server, Power BI Project folders opened in Power BI Desktop, and Tableau exports opened in Tableau Desktop.

Not built yet: multi-user features, a Python bridge, and more connectors (Snowflake, BigQuery, Azure Blob, GCS).

## Web version

The same app runs in a browser at <https://maltob.github.io/davilize/>, with no install and no upload: queries run in [DuckDB-Wasm](https://github.com/duckdb/duckdb-wasm), and the rest of the engine is the Rust `dv-wasm` crate compiled to WebAssembly. It shares the SQL compiler, joins, calculated-field checks, chart specs, PNG and PDF renderer and HTML/XLSX writers with the CLI and the desktop app, so a report gives the same result everywhere.

Everything works in the browser except PostgreSQL, MySQL and MariaDB sources, publishing and scheduling; those need the desktop app or the CLI. Other differences:

- **Offline after the first visit**, which downloads about 13 MB. Nothing is requested from other sites. The text-search (1 MB) and spatial (7 MB) extensions are fetched the first time a report needs them, then kept.
- **Several cores:** queries use threads when the page is cross-origin isolated. The service worker arranges that from the second visit, which downloads a second engine (9 MB). A host that reads the site's `_headers` file, such as Netlify, allows it from the first visit. Without it, queries run on one core.
- **Large files:** CSV, JSON, Excel and geographic files are read into memory once, up to about 1 GB in all; Parquet is read as needed and suits large data best.
- **Hosting:** the built `site` folder is static files, none over 25 MiB, so GitHub Pages, Netlify and Cloudflare Pages can all take it. The largest are stored as `.gz` files that the page unpacks itself.
- **Files stay in this browser** (private storage), so pick a report's data files together with the `.dvz` the first time.
- **SQLite:** pick a file named after the report's connection (`sample_db.sqlite`). It is read into memory.
- **Saving and exports are downloads**, several files as one zip.
- **DuckDB 2.0.1** in both, but the browser uses a DuckDB-Wasm pre-release (`1.33.1-dev128`).
- **Tested in Chromium-based browsers only.**

```powershell
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli   # same version as wasm-bindgen in Cargo.lock
# scripts/build-site.sh sets the C compiler flags the .pbix writer needs (see scripts/wasm-env.sh)
cargo build --release -p dv-cli
bash scripts/build-site.sh       # writes ./site
```

Browser tests (Playwright, in `app/e2e`) open the built site and check the sample, a join, calculated fields, a SQLite source, every export format, a Tableau and Power BI import, persistence across a reload, and working offline with no requests to other sites. After `bash scripts/build-site.sh`, run `cd app && npx playwright test`; add `PW_CHANNEL=chrome` to use an installed Chrome instead of downloading a browser.

The `Web site` workflow builds the same folder, runs the browser tests, and deploys it to GitHub Pages on every push to `main`. In the repository settings, set Pages to deploy from GitHub Actions.

## Licence

Davilize is licensed under the [Apache License 2.0](LICENSE). The packages and data it contains are listed, with their licences, in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). After changing a dependency, write that file again with `python scripts/third-party-notices.py`; it stops if a package has a licence that hasn't been looked at.
