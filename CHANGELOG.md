# Changelog

Notable changes to Davilize, newest first. Versions follow [Semantic Versioning](https://semver.org/). The stable surface is the report file format ([docs/reports.md](docs/reports.md#compatibility)) and the command line ([docs/cli.md](docs/cli.md)).

## Unreleased

### Added
- Davilize is licensed under the Apache License 2.0. Downloads include the licence and the notices of the software they contain.

### Fixed
- Updated packages with known vulnerabilities: `serde_json` (crafted JSON could crash the program), and `p521` and `curve25519-dalek` (used for SFTP).

## 0.6.5 (2026-12-14)

### Added
- A filter's "is one of" condition is a searchable list of the column's values to tick. A filter on a text field starts this way.
- Each filter has a button that removes it, as fields on the other shelves do.
- A field can be renamed in a chart: click it on its shelf and fill in **Name in the chart**. New charts of the same dataset use that name too.
- A key under the chart types explains the dot (suits these fields) and the dashed outline (needs other fields).

### Changed
- Axis titles, legends, tooltips, table headers, chart descriptions and Excel headers use readable names: "Average of total outlayed amount" instead of `avg_total_outlayed_amount`. CSV and Parquet exports keep the column names.
- Automatic chart titles say what is measured first: "Sum of revenue by region". Charts that are already saved keep their titles.
- Axes shorten numbers from a million ("2B") without a number format.
- A table chart uses the height of the window, and is as wide as its content.
- Filters apply to "Each row" or to "Totals" (were "Rows" and "After totals").
- A filter's label shows all of its text, on several lines if needed, with up to five values written out. Its tooltip lists them all.
- A filter that is still waiting for a value no longer stops the chart with an error: it applies once it has one, and is left out of saved and exported reports until then.

### Fixed
- The filter window scrolled sideways when the data had a long column name.
- The note that the app works offline covered the chart tabs.
- Close values on an axis with large numbers could have the same label.

## 0.6.4 (2026-12-13)

### Added
- Number formats: **Number format** in the chart panel writes a field as money (17 currencies), a percentage (of fractions such as 0.25, or of numbers such as 25) or a grouped number, with a choice of decimals and shortening ("$108.9B"). It applies to axes, labels, tooltips, tables, KPI cards, images, HTML and PDF, and as a cell format in Excel. A field added to a new chart starts with the format another chart of the same dataset gives it. Power BI and Tableau exports do not carry formats yet.
- A filter that compares whole values (is, is not, is any of) lists the column's own values as you type, the most common first.

### Changed
- A scatter plot with more than 10,000 points draws a sample that always includes the lowest and highest values of each colour and any point that stands apart from the others. It used to draw up to 50,000 evenly spaced rows, which could miss outliers, took longer to draw, and could mislead when data repeats at a regular interval. Excel export still lists up to 50,000 rows.
- A box plot over more than 50,000 rows is sampled in a similar way, so it keeps each category's lowest and highest values.

### Fixed
- In the browser, adding a data file while unsaved work over a large file was still reopening could fail with "No files found that match the pattern" and discard that work. These steps now wait for each other, the page says it is reopening the report, and work that cannot be reopened is kept, with a button to choose its data files again.
- Tables in the app no longer show binary rounding noise such as 56015341610.729996.

## 0.6.2 (2026-12-13)

### Changed
- In the browser, CSV, JSON, Excel and geographic files are read into memory once instead of again for every chart, so charts over large files appear several times faster. Very large files (about 1 GB in all) are still read from disk by each query.
- In the browser, queries run on several cores where the browser allows it: from the second visit, or from the first on a host that sends the headers in the site's `_headers` file. Elsewhere the engine without threads is used, as before.
- The web version's largest files (the DuckDB engines and the spatial extension) are stored compressed and unpacked in the browser, so no file is over 25 MiB and hosts such as Cloudflare Pages can take the site.
- Charts with more than 5,000 rows are drawn on a canvas, which is faster.

### Fixed
- In the browser, a scatter chart or box plot over more than about 86,000 rows could fail with "unreachable" or show an uneven sample.

## 0.6.1 (2026-12-12)

### Fixed
- Opening a SQLite source could crash the desktop app on Linux, because DuckDB's SQLite extension called a different copy of SQLite in the same process.

## 0.6.0 (2026-12-11)

### Added
- Interactive reports: one HTML file that opens the report in a browser with its dashboards, parameters and filters working. **Export > Interactive report** in the app, or `davilize export --format interactive`. By default the file loads the engine from the Davilize site; `--offline` (or "Interactive report, offline") packs it in, about 20 MB, and the page then makes no network requests. Database datasets are carried as their rows; no secret is written.
- Click to filter: in a dashboard's Preview and in interactive reports, clicking a bar, slice or point filters the other charts; Ctrl-, Cmd- or Shift-click picks more values.
- Files read from a URL: a file source's path may be an `https://`, `http://` or public `s3://` URL for Parquet, CSV and JSON. Parquet is read in byte ranges, so only what a chart needs is downloaded. In the app: **Add > Web data**, "A data file, read as needed". Interactive reports keep such sources as URLs instead of packing them.
- **File > Refresh data** reads every source again, in the desktop app and the web version.
- Linked folders in the web version (Chrome and Edge): **Add > Linked folder** reads a folder's files in place, so Refresh data picks up changes. The link survives a reload, after the browser asks once more.

## 0.5.2 (2026-12-08)

### Added
- Live database connections in Tableau and Power BI export (`davilize export --live`, and "live database" entries in the app's Export menu): datasets over Postgres and MySQL/MariaDB stay connected to the server instead of being saved as CSV files. The server, port, database and user are written; the password never is.
- Import reads live Postgres and MySQL connections back: Power BI `PostgreSQL.Database` / `MySQL.Database` queries and Tableau `postgres` / `mysql` connections, including Custom SQL and joins between database tables.

### Fixed
- `run-sql --help` mentions MySQL/MariaDB connection strings.

## 0.5.1 (2026-12-07)

### Changed
- Tableau and Power BI export also save datasets over database and web sources as CSV snapshots beside the export, instead of leaving them out.

## 0.5.0 (2026-12-07)

### Added
- IP addresses: `INET` casts (IPv4 and IPv6, CIDR networks), `host`, `family`, `network`, `broadcast`, `netmask` and the `<<=` / `>>=` containment operators in calculated fields and dataset SQL.
- IP lookup joins: match an address to a CIDR network (`ip_in_network`) or to a first-and-last address range (`ip_in_range`), for VPN lists, ASNs or GeoIP databases. The join editor offers "IP in network" and "IP in range". DuckDB's `inet` extension loads only when a report needs it.
- MySQL and MariaDB database sources (desktop app and CLI).
- Web sources: a URL returning JSON or CSV, with the rows found by path, paging by next link, page number or offset, and sign-in by user name and password, bearer token, API key or Microsoft account. Microsoft Graph works with one click in **Add > Web data**. The web version reads sites that allow requests from web pages.
- The desktop app asks for a missing connection secret or Microsoft sign-in and keeps it in the system keychain; the CLI keeps reading `DAVILIZE_CONN_<NAME>`, with a client secret for Microsoft sign-ins.
- Tableau and Power BI export save datasets those tools cannot rebuild (custom SQL, IP lookups) as CSV files beside the export, and point the exported file at them, with a warning.

## 0.4.2 (2026-12-06)

### Added
- State and province maps for the United States, Canada, Australia, Brazil, China, India, Indonesia, Russia and South Africa, by name or code (Natural Earth admin-1, public domain, bundled). Each map column is read as countries or regions, whichever more of its values name.
- Map projection option: Mercator or Equal Earth.
- Power BI map, filled map, shape map and Azure map visuals import as maps; Tableau maps export with geographic roles (a filled map for places, points with longitude and latitude) and import back.
- Power BI export colours a country map by its measure with the same viridis scale as Davilize (a three-colour gradient fill rule), as Power BI saves conditional formatting, instead of a warning to set it by hand.
- The web version's Help lists what needs the desktop app or the command line, with a link, and a PostgreSQL source says where to get them.

### Fixed
- A map's text summary in exports counts only the places drawn, as the app does.

## 0.4.1 (2026-12-06)

### Added
- Maps draw over world country outlines (Natural Earth, public domain, bundled at two levels of detail, so they work offline), in the light or dark theme's colours. A style option turns them off.
- Country maps: a column of country names or ISO codes on Columns colours those countries, with no geo file needed. Power BI export makes these a filled map.
- Maps are fitted to their data, and countries to their mainland, so a map of Europe stays on Europe.

## 0.4.0 (2026-12-06)

### Added
- Excel workbooks (`.xlsx`) and geographic files (GeoJSON, GeoPackage, shapefile, KML, FlatGeobuf) as data sources, with DuckDB's spatial functions in dataset SQL and calculated fields.
- Map chart: shapes from a geographic file, or points from longitude and latitude, in the app and in every export. Power BI export turns point maps into a map visual and shape maps into a table; Tableau export uses circles.
- "Has the words" filter (`matches`), which finds other forms of a word, and a search box that ranks a dataset's rows by its text columns.
- Time zones: `timezone()` and `TIMESTAMPTZ`; sessions run in UTC on every platform.
- The web version reads Parquet, imports a Power BI file's data model, and writes PNG and PDF with the same renderer as the desktop. It runs DuckDB 2.0.1, like the desktop; its text-search and spatial extensions load the first time a report needs them.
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
