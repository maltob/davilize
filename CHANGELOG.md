# Changelog

Notable changes to Davilize, newest first. Versions follow [Semantic Versioning](https://semver.org/). The stable surface is the report file format ([docs/reports.md](docs/reports.md#compatibility)) and the command line ([docs/cli.md](docs/cli.md)).

## Unreleased

### Added
- The command line has a written contract: commands, flags, accepted values and exit codes are listed in [docs/cli.md](docs/cli.md) and checked by a test, so a change that removes or renames any of them fails the build.
- Report compatibility fixtures: reports saved by 0.1 and 0.3 are opened and re-saved by the test suite, and must keep every field.
- [Getting started](docs/getting-started.md) guide.

### Security
- Dataset SQL in a report is checked before it runs. Only a single read-only query over the report's own datasets and sources is accepted, with an allowlist of functions; file access, `COPY`, `ATTACH`, settings and table functions are refused. This applies to the CLI, the desktop app and the browser. A report that used anything outside the allowlist now fails with a query error (exit 4) that names what was refused.
- The CDN scripts in exported HTML carry Subresource Integrity hashes.

### Fixed
- Windows: DuckDB extension installs no longer race when several connections start at once.
- Charts redraw when the app switches between light and dark themes.
- Contrast of dimmed chart types, and a visible focus ring on the title fields.

### Upgrading from 0.3
- Reports open unchanged. If a report's dataset SQL now fails the check, rewrite it as a plain `SELECT` over the report's datasets, or move the logic into calculated fields.

## 0.3.0 (2026-11-30)

### Added
- Chart recommendations: the chart gallery marks the types that suit the chosen fields and dims the ones that can't draw them.
- Style options: horizontal bars, stacked, grouped and 100% bars, smooth lines, points, value labels and legend position.
- New chart types: area, pie and donut, KPI (and gauge), histogram, combo, box plot, treemap and waterfall.
- SVG, PNG and PDF exports draw every chart type.

### Upgrading from 0.2
- Reports open unchanged. New style options are optional and are written only when set.

## 0.2.0 (2026-11-29)

### Added
- Web version on DuckDB-Wasm, self-hosted with a service worker so it works offline after the first visit; files kept in the browser's private storage.
- Tableau (`.twb`, `.twbx`) and Power BI (`.pbit`, `.pbix`, project folder) import and export.
- Dataset joins, report scheduling (`davilize schedule`), dashboards with shared filters.
- CSV type detection from the first 100 values.
- A redesigned chart builder.

## 0.1.0 (2026-11-21)

First release: the DuckDB engine, the `davilize` CLI (`inspect`, `run-sql`, `refresh`, `publish`, `serve`) and the desktop app.
