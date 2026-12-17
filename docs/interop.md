# Tableau and Power BI import and export

Davilize converts reports to and from Tableau and Power BI files. Conversion is
best effort: whatever the Davilize model cannot express is reported as a warning
(on stderr in the CLI, in the toast in the app), and the rest still converts.

**What has been checked in the real applications.** Exported `.pbix` and `.pbit` files
have been opened in Power BI Desktop, and their totals compared with Davilize's. Power BI
Project folders have not been opened there, and no export has been opened in Tableau
Desktop yet: those writers follow the file formats as documented and as seen in sample
files, and the tests round-trip every format through the importers and the engine. If an
application refuses a file, please report it with its error message.

## Commands

```powershell
davilize import <file|folder> --out report.dvz
davilize export report.dvz --format twb|twbx|pbit|pbip --out <path>
```

In the app, **Import...** (next to **Open report**) converts a file, saves the
report next to it (`<name>.dvz`, or `<name> (2).dvz` if that exists) and opens it.
The export list has the four formats below. A Power BI Project folder is imported
with the CLI.

| Format | Import | Export |
|---|---|---|
| Tableau `.twb` | yes | yes |
| Tableau `.twbx` | yes (CSV files inside are unpacked to `<name>_data/`) | yes (CSV files packed under `Data/`) |
| Power BI `.pbit` template | yes | yes |
| Power BI Project folder (TMDL + PBIR, `.pbip`) | yes | yes |
| Power BI `.pbix` | yes, model and pages, see below | yes: tables, data snapshot, relationships and calculated columns, see below |

## `.pbix`

A `.pbix` keeps its data model in `DataModel`, an XPress9-compressed Analysis Services
backup. Import decodes it (with the `ripbi-core` crate) and reads the model metadata: tables, calculated columns, DAX
measures, active relationships and the CSV file each table loads. Only the metadata is
read, never the data. Tables loaded from anything other than a CSV file, and DAX
calculated tables, are reported as warnings. If the model cannot be decoded, only the
report pages are imported, with placeholder `<table>.csv` sources and relationships
guessed from CSV files that sit next to the `.pbix`.

### Writing a `.pbix`

`davilize export report.dvz --format pbix --out report.pbix` writes the report's tables
with a **snapshot of their CSV data**, plus the pages and visuals. Power BI Desktop opens
the file, and its own engine returns the same results the CSV files give; refresh it in
Desktop to pick up later changes to the files.

What it stores:

- one table per dataset, with its columns, DAX measures and the Power Query that loads
  the CSV (so Refresh works);
- the data, encoded the way the engine stores it: strings in first-appearance
  dictionaries, whole numbers, decimals and dates in sorted dictionaries, booleans as
  0/1 (single segment, so up to 8,388,608 rows per table); blank cells are real blanks
  (a blank text cell is empty text, shown as "(Blank)"; a blank number, date or boolean is
  the engine's null id);
- relationships, with the hidden index table the engine builds for each, so Power BI
  uses them without any setup. A join on several keys gets a calculated key column on
  both tables (the keys joined with `|`) and one relationship on those columns;
- calculated columns: the DAX expression and its computed values. A `.pbix` holds the
  values, so the exporter needs an engine to evaluate them. The CLI and the app provide
  one; the library function `export` does not, and `export_with` takes an
  `ExportOptions::column_values` callback instead. A report with calculated columns
  exported without one stops with an error.
- datasets that cannot be flattened to a CSV file (custom SQL, or datasets built on
  one) as a snapshot of their rows. The CLI and the app run the dataset in the engine
  and store the result, with the rows also written inline in the table's Power Query
  so the file opens; Power BI cannot refresh such a table. The library needs
  `ExportOptions::dataset_columns` for this and otherwise skips the dataset with a
  warning. Large results make a large query: keep them to some thousands of rows.

Limits:

- Sources that are not CSV files are skipped with a warning, as for the other formats.
- Whole numbers and decimals go through a dictionary rather than the engine's value
  encoding, because the value encoding needs a hidden attribute hierarchy to answer
  `MIN` and `MAX` correctly. The result is the same; the file is somewhat larger.

How it was checked: a throwaway analysis engine (`msmdsrv.exe` from the Desktop install,
sent an `ImageLoad` for the `.pbix` and its `/DataModel` part, as Desktop does) loads the
file and answers DAX queries; the answers were compared with values computed from the CSV
files for every column type, and Desktop itself opened the files and returned the same.
The column file formats are byte-identical to the files Desktop wrote for the same sample
data.

## In the browser

The web version of the app (see the README) converts Tableau and Power BI files with the same
code, built for WebAssembly. The converters read and write through `dv_interop::fsx`, which is
`std::fs` natively and an in-memory file store in the browser; the page fills the store before an
import and collects the files an export wrote.

Works: import and export of `.twb`, `.twbx`, `.pbit` and Power BI Project folders (a folder
downloads as a zip), and `.pbix` import and export (data included). A `.pbix` data model is
decoded in memory by a patched `ripbi-core` (see `vendor/ripbi-core/PATCHED.md`), since the
released crate reads it through a file path and a scratch file.
Calculated fields from an imported file are checked against the allowlist in the page, one at a
time, and dropped with a warning when refused, as the desktop app does.

The `.pbix` writer needs SQLite and the XPress9 compressor, both C. SQLite comes from the
`sqlite-wasm-rs` crate (rusqlite's `ffi-sqlite-wasm-rs` feature), and the catalog is built in
memory and serialized, so no file is needed. XPress9 compiles with the small libc shim that the
`zstd-sys` crate already ships; `scripts/wasm-env.sh` points the C compiler at it and defines
`__rdtsc`, which XPress9 only uses to seed a statistics signature. Source that script before any
`cargo build --target wasm32-unknown-unknown` of `dv-wasm`. A `.pbix` built in the browser loads
in the Power BI engine and returns the same figures as the native writer.

## What converts

| Davilize | Tableau | Power BI |
|---|---|---|
| CSV source | text file connection | CSV query (`Csv.Document`) |
| Dataset | datasource | table |
| Join (equality keys) | join relation | relationship (one key; first kept) |
| Calculated field | calculation (row level) | calculated column (DAX) |
| Parameter | parameter | not exported; defaults replace it in filters |
| Bar, line, scatter, table | same marks | clustered column/bar, line, scatter, table |
| Heatmap | square mark | matrix (add conditional formatting) |
| Map of countries or states | Map mark, generated latitude and longitude, place on Detail with a geographic role (Country, or State for a field named like state, province or region) | filled map (a measure on Color becomes a tooltip with a viridis gradient fill rule with a middle colour, as Fill colors > fx > Gradient saves it) |
| Map of points | longitude and latitude with geographic roles | map |
| Map of geo-file shapes | circles, with a warning | table, with a warning |
| Filters, sort | filters, sort | filters, sort |
| Dashboard | dashboard (zones) | page |

Dashboard layouts are scaled between Davilize's grid and the other tool's coordinates.
Shared dashboard filters are applied to each visual in Power BI and are not exported
to Tableau.

Calculated fields are translated between DuckDB, Tableau and DAX for common
row-level expressions (`IF`/`CASE`, text, math, date and null functions). Anything with
aggregates, level-of-detail expressions, table calculations, `CALCULATE`, clock
functions or parameter references is skipped with a warning, except a calculation that
is exactly one aggregate (`SUM([Sales])`, `SUM(Sales[Amount])`), which becomes a measure
on the visuals that use it. Imported expressions are checked against the calculated-field
allowlist and dropped if refused.

## Datasets saved as CSV files

Power BI and Tableau cannot run a dataset's custom SQL or its IP lookups (an address in a
CIDR network or a range, see [reports](reports.md#ip-lookups)), and reports hold no
connection details for database and web sources. When exporting a `.twb`,
`.twbx`, `.pbit` or `.pbip`, the CLI, the app and the web version run such datasets in the
engine and save their rows as `<export name>.<dataset>.csv` beside the export (inside the
project folder for `.pbip`; packed inside a `.twbx`). The exported file reads that CSV
instead, with a warning naming it. Calculated fields are left out of the CSV and exported
as usual. A `.pbix` already stores SQL datasets as a snapshot, so only IP lookups are saved
this way for it, along with datasets over database and web sources. The rows are a snapshot: export again to refresh them.

Library users pass `ExportOptions::write_snapshot`; `dv_interop::snapshots` lists the files
it will be asked for. Without it the export goes ahead as before, with a warning.

## Live database connections

By default a dataset over a database is saved as a CSV file (above), so the export works for
anyone, with no access to the database. To keep Postgres and MySQL/MariaDB datasets connected
instead, export with `--live` (CLI) or one of the "live database" entries of the app's Export
menu (shown when the report has such a source). Not for `.pbix`, which always holds data.

- Power BI: each dataset becomes a table loaded by
  `Value.NativeQuery(PostgreSQL.Database("server:port", "db"), "<sql>")` (or
  `MySQL.Database`). MySQL and MariaDB need the MySQL Connector/NET on the Power BI computer.
- Tableau: each dataset becomes Custom SQL on a `postgres` or `mysql` connection.
- The server, port, database and user come from the connection reference
  (`DAVILIZE_CONN_<NAME>` or the app's keychain). The password is never written: Power BI or
  Tableau asks for it when the file is opened.
- The dataset's SQL is rewritten for the database: `"source"."table"` becomes the table
  name, and MySQL gets back-quoted identifiers. SQL only DuckDB understands (`::` casts,
  `EXCLUDE`, `GROUP BY ALL`, `QUALIFY`, `COLUMNS(...)`, `ILIKE` on MySQL), SQL that reads
  other datasets of the report, and connections that are not configured fall back to a CSV
  file, with a warning.

Importing reads these back: a `PostgreSQL.Database` or `MySQL.Database` query (native SQL or
a picked table) in Power BI, and a `postgres` or `mysql` connection (a table or Custom SQL)
in Tableau, become a database source and a SQL dataset. Each database gets its own
connection reference, and a warning gives the server details to set it to.

## What does not convert

- Sources other than CSV when exporting (Parquet, JSON, Arrow); datasets over databases
  and web sources become CSV snapshots (see above), or live queries for Postgres and
  MySQL (see [live connections](#live-database-connections)). SQL Server and other
  databases, and extracts (`.hyper`), are skipped when importing.
- Custom SQL datasets and IP lookups as live queries: they are exported as CSV snapshots
  (see above). Row limits, `is_null`-style edge filters in some forms, and
  measure aliases (the output name becomes `<agg>_<field>`).
- Chart types Davilize lacks (dual axis, funnel and others): imported as the nearest
  chart, with a warning. Power BI map, filled map, shape map and Azure map visuals, and
  Tableau maps, import as maps.
- Formatting, colors, hierarchies, quick table calculations and LOD expressions.
- Data paths are absolute in exported files; move the data and the path breaks.
