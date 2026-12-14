# Report files (`.dvz`)

A report is one JSON file, version 1. Output is deterministic (pretty-printed, fixed key order), so reports diff cleanly. Unknown versions are rejected. Sections default to empty when omitted, and newer optional fields are omitted when unused, so older files round-trip unchanged.

## Compatibility

A report saved by any earlier release opens in every later one, and saving it again keeps every field and value. Within file version 1, changes are additive only: a new field is optional, has a default, and is left out when unused. Removing or renaming a field, changing what a value means, or making a field required needs a new file version, and that release must still open version 1 files.

`crates/dv-core/tests/compat/` holds reports exactly as each release wrote them (`v0.1/`, `v0.3/`, ...), and the `compat` test opens and re-saves every one. Never edit those files; when a release adds report features, add a folder for it with a report that uses them. The command line's `compat` test (`crates/dv-cli/tests/compat.rs`) also runs the reports whose data is in local files, and checks that every chart still draws and gives the same rows as before.

Reports never contain secrets. A database or signed-in web source holds only a connection reference name. The CLI resolves it from the environment variable `DAVILIZE_CONN_<NAME>` (upper-cased, `-` as `_`); the desktop app reads that variable too, and otherwise asks once and keeps the secret in the system keychain (Windows Credential Manager, macOS Keychain, the Linux kernel keyring).

```json
{
  "version": 1,
  "name": "Sample sales",
  "sources":    [ ... ],
  "datasets":   [ ... ],
  "visuals":    [ ... ],
  "parameters": [ ... ],
  "dashboards": [ ... ]
}
```

Names (sources, datasets, visual ids, parameters, calculated fields) use only letters, digits, `_` and `-`. Sources and datasets share one namespace.

## Sources

```json
{ "name": "sales_csv", "type": "file", "path": "sample.csv", "format": "csv" }
{ "name": "warehouse", "type": "database", "kind": "postgres", "connection": "warehouse-prod" }
{ "name": "shop", "type": "database", "kind": "mysql", "connection": "shop-db" }
{ "name": "users", "type": "web", "url": "https://graph.microsoft.com/v1.0/users", "rows": "value",
  "auth": { "type": "microsoft", "client_id": "00000000-0000-0000-0000-000000000000" },
  "paging": { "type": "next_link", "path": "@odata.nextLink" } }
```

- File formats: `csv`, `parquet`, `arrow`, `json`, `xlsx` (the first sheet, with a header row) and `geo` (GeoJSON, GeoPackage, shapefile, KML or FlatGeobuf, read with DuckDB's spatial extension; the geometry becomes a GeoJSON text column named `geom`). Relative paths resolve against the report's directory. A shapefile's `.shx`, `.dbf` and `.prj` files must sit beside it.
- A file's `path` may be a URL: `https://`, `http://` or `s3://` (a public bucket), for `parquet`, `csv` and `json`. The file is read where it is, not copied: Parquet is read in byte ranges, so a chart downloads only the columns and row groups its query needs. The web version and interactive reports need the server to allow requests from web pages (CORS). In the app, choose **Add > Web data** and "A data file, read as needed".
- Database kinds: `sqlite`, `postgres` and `mysql` (also MariaDB; `mariadb` is accepted as a name for it), attached read-only. Their connection is a SQLite file path, a Postgres connection string, or a MySQL one such as `host=db.example.com user=reader password=... database=shop port=3306`. Not in the web version, except SQLite.

### Web sources

A `web` source reads a URL that returns JSON or CSV when the report opens (and on every refresh). The rows are held in memory while the report is open.

- `url`: `https://` or `http://`. A user or password in the URL is refused: use `auth`.
- `format`: `json` (the default) or `csv`.
- `rows` (JSON): the dot-separated path to the array of rows, such as `data` or `result.items`. Without it, an array response is the rows; otherwise the first array named `value`, `data`, `items`, `results`, `records` or `rows`; otherwise the response is one row. Nested objects become struct columns.
- `auth`: how to sign in. The secret comes from the connection reference `connection` (the source's name when omitted):
  - `{ "type": "anonymous" }` (the default).
  - `{ "type": "basic" }`: the secret is `user:password`.
  - `{ "type": "bearer" }`: the secret is a token, sent as `Authorization: Bearer`.
  - `{ "type": "api_key", "header": "X-API-Key" }` or `{ "type": "api_key", "query": "api_key" }`: the secret is a key, sent in that header or URL parameter.
  - `{ "type": "microsoft", "client_id": "...", "tenant": "contoso.onmicrosoft.com", "scope": "..." }`: a Microsoft (Entra ID) account, for Microsoft Graph and other Microsoft APIs. `client_id` is your app registration (Entra admin center, with "Allow public client flows" on for the desktop sign-in). `tenant` defaults to `organizations` and `scope` to Microsoft Graph's `https://graph.microsoft.com/.default`. The desktop app signs you in with a code entered at Microsoft's page and keeps the sign-in in the keychain. The CLI and schedules sign in as the app instead: the secret is the app registration's client secret, and `tenant` must name your tenant.
- `paging`: how to read more pages, up to `max_pages` (default 100):
  - `{ "type": "next_link", "path": "@odata.nextLink" }`: each JSON page holds the next page's URL at that path (absolute or relative). Microsoft Graph uses `@odata.nextLink`.
  - `{ "type": "page", "param": "page", "start": 1 }`: a page number in a URL parameter, stopping at a page with no rows.
  - `{ "type": "offset", "param": "offset", "size": 100, "size_param": "limit" }`: a row offset, stopping at a page shorter than `size`.

In the app, choose **Add > Web data**. "Use Microsoft Graph" fills in the URL, rows and paging for Graph's users. The web version reads web sources too, but only from sites that allow requests from web pages (CORS); it keeps a secret only while the page is open, and a Microsoft sign-in needs the desktop app.

### Refreshing and linked folders

**File > Refresh data** reads every source again: files that changed, web sources and databases. Charts and tables redraw with the new rows.

The web version keeps a copy of each chosen file in the browser, so a refresh there sees the copy, not later edits. In Chrome and Edge, **Add > Linked folder** links a folder instead: the page reads its files in place, so Refresh data picks up changes, and each data file at the top of the folder is added. The link survives a reload; the browser then asks once more before the page may read the folder ("Reconnect folder").

## Datasets

A dataset is a named relation over one source. Without `sql` or `joins` it exposes the whole source. With `sql` it is the result of that query. With `joins` it is the source joined to other relations (see Joins below).

```json
{ "name": "sales", "source": "sales_csv", "sql": "SELECT * FROM sales_csv WHERE units > 0",
  "calculated_fields": [ ... ] }
```

Reports may come from other people, so a dataset's `sql` is checked before it runs, in the desktop app, the CLI and the web version. DuckDB parses it, and the syntax tree must be:

- exactly one `SELECT` query (joins, `WITH`, subqueries, `UNION`, `GROUP BY` and window functions are fine);
- reading only the report's sources and earlier datasets, its own CTEs, and a database source's tables as `"source"."table"`;
- using only the calculated-field functions (below), plus aggregates (`count`, `sum`, `avg`, `min`, `max`, `median`, `stddev`, `quantile_cont`, `string_agg`, ...), window functions (`row_number`, `rank`, `lag`, `lead`, ...), `current_date`, `now` and `regexp_*`.

Refused, with an error naming the dataset: other statements (`COPY`, `ATTACH`, `INSTALL`, `SET`, ...), table functions (`read_csv`, `read_text`, `glob`, ...), file paths used as tables, catalog-qualified or system tables, `getenv`, `current_setting`, parameters and recursive CTEs. The full list is in `crates/dv-sql/src/query.rs`.

### Joins

A dataset can join its source to other relations. `joins` is a list, applied in order. Each join combines the rows so far (the left side) with `with`, a source or an earlier dataset in the report.

```json
{ "name": "sales_managed", "source": "sales_csv",
  "joins": [
    { "with": "regions", "kind": "left",
      "on": [ { "left": "region", "right": "region" } ] }
  ] }
```

- `with`: the right-hand relation. A dataset's `source` and a join's `with` may name any source or any dataset defined earlier in the list. A later dataset, or the dataset itself, is refused.
- `kind`: `inner` (the default), `left`, `right`, or `full`. Unmatched rows on the other side are kept, with NULL for the columns that have no match.
- `on`: one or more equality conditions, all of which must hold. `left` names a column of the left side (the source, or the result of earlier joins). `right` names a column of `with`. Column names match case-insensitively. A missing column is an error that names the dataset and the column.
- Column names: left columns keep their names. A right column whose name collides with an existing column (ignoring case) is renamed `<with>_<column>`, and `_2`, `_3`, ... are added if that is taken too. For example, joining `regions` (`region`, `manager`) onto sales with a `region` column gives `regions_region` and `manager`.
- With `right` or `full`, left columns are NULL on rows that have no left match, including the join keys.
- A joined dataset cannot also set `sql`. Database sources expose several tables, so they cannot be joined directly. Join a dataset over them instead.
- Calculated fields apply to the joined result, as they do to any dataset.

`examples/sample_joined.dvz` is a complete report that uses this join, with `examples/regions.csv` as the second source.

#### IP lookups

A key can look an IP address up instead of matching it exactly, for example to label log lines with the VPN, ASN or country of a CIDR list or a GeoIP database. Set `match` on the key:

- `ip_in_network`: the address in `left` is in the network in `right`, written in CIDR notation (`10.0.0.0/8`, `2001:db8::/32`). A bare address is a network of one.
- `ip_in_range`: the address in `left` is between the addresses in `right` and `right_end`, as in GeoIP CSV files that list a first and last address per row.

```json
{ "name": "logs_by_network", "source": "logs",
  "joins": [
    { "with": "vpn_networks", "kind": "left",
      "on": [ { "left": "client_ip", "right": "cidr", "match": "ip_in_network" } ] },
    { "with": "geoip", "kind": "left",
      "on": [ { "left": "client_ip", "right": "first_ip", "right_end": "last_ip", "match": "ip_in_range" } ] }
  ] }
```

IPv4 and IPv6 both work. Columns may be text or `INET`; text that is not an address matches nothing. A range only matches addresses of its own family. `match` defaults to `equal`. In the app, choose "IP in network" or "IP in range" between a key's columns. IP lookups use DuckDB's `inet` extension, which loads when a report needs it (the web version downloads it once, then keeps it for offline use). Power BI and Tableau cannot join this way: see [interop](interop.md#datasets-saved-as-csv-files).

### Calculated fields

```json
{ "name": "net_revenue", "expression": "revenue * 0.9", "description": "optional" }
```

Each calculated field adds a column computed per row. A field may use the fields defined before it in the list. The expression is parsed by DuckDB, and the syntax tree is checked against an allowlist before any query runs. Anything else is refused with an error that names the field.

Allowed:
- Column references, constants, and `CASE` expressions.
- `CAST` to a built-in scalar type: BOOLEAN, TINYINT, SMALLINT, INTEGER, BIGINT, HUGEINT, the unsigned integer types, FLOAT, REAL, DOUBLE, DECIMAL, NUMERIC, VARCHAR, TEXT, STRING, CHAR, DATE, TIME, TIMESTAMP, INTERVAL.
- Operators: `+ - * / // % ^ ** ||`, comparisons (`= <> != < <= > >=`), `LIKE` and `ILIKE` forms, plus `AND`, `OR`, `NOT`, `IS [NOT] NULL`, `IN` and `BETWEEN`.
- Functions:
  - Math: abs, round, round_even, floor, ceil, ceiling, trunc, sqrt, cbrt, power, pow, exp, ln, log, log10, log2, mod, sign, pi, degrees, radians, sin, cos, tan, asin, acos, atan, atan2, greatest, least.
  - Text: length, char_length, lower, upper, trim, ltrim, rtrim, substring, substr, replace, concat, concat_ws, left, right, reverse, starts_with, ends_with, contains.
  - Conditional: coalesce, ifnull, nullif, if, iif.
  - Spatial (for `geo` sources): the `st_*` functions of DuckDB's spatial extension, such as st_area, st_centroid, st_x, st_y, st_distance, st_contains and st_geomfromgeojson.
  - IP addresses: casts to `INET` (an IPv4 or IPv6 address, or a CIDR network), `host`, `family` (4 or 6), `network`, `broadcast`, `netmask`, and the containment operators `<<=` (address in network) and `>>=` (network contains address). For example `TRY_CAST(client_ip AS INET) <<= CAST('10.0.0.0/8' AS INET)`. INET values compare, so `BETWEEN` tests a range.
  - Time zones: `timezone(zone, ts)`, and casts to `TIMESTAMPTZ`. Sessions run in UTC everywhere, so results do not depend on the computer's time zone.
  - Dates: year, month, day, hour, minute, second, dayofweek, dayofyear, weekday, week, quarter, date_part, date_trunc, datediff, date_diff, date_add, date_sub, make_date, strftime, strptime.

Refused: subqueries, window functions, `*`, aliases, bind parameters, aggregates and any function not listed (including table functions, `read_*`, `getenv`, `current_setting`, clock and random functions, and `repeat`, `lpad`, `rpad`, which can allocate unbounded memory). Also refused: comments (`--`, `/* */`), `;`, control characters, and expressions over 2000 characters.

The allowlist lives in `crates/dv-engine/src/calc.rs`. Change this document and that file together.

## Visuals

```json
{
  "id": "revenue_by_region", "title": "Revenue by region", "dataset": "sales",
  "chart": "bar",
  "encodings": { "x": "region", "y": "total_revenue", "color": null, "size": null },
  "dimensions": ["region"],
  "measures": [ { "field": "revenue", "agg": "sum", "alias": "total_revenue" } ],
  "filters": [ ... ],
  "sort": { "by": "total_revenue", "direction": "desc" },
  "limit": 10
}
```

- `chart`: `bar`, `line`, `area`, `combo`, `pie`, `treemap`, `scatter`, `histogram`, `boxplot`, `heatmap`, `waterfall`, `map`, `kpi`, `table`.
  - `map`: shapes, when `x` is the `geom` column of a `geo` source or names places: countries (by name, ISO 3166-1 alpha-2 or alpha-3 code, or numeric code) or states and provinces of the United States, Canada, Australia, Brazil, China, India, Indonesia, Russia and South Africa (by name, ISO 3166-2 code such as `US-CA`, or short code such as `CA`). The column decides: whichever kind more of its values name, and a short code shared by several countries goes to the country most of the column is in. Values that name no place are left out; or points, with longitude on `x` and latitude on `y`. `color` and `size` are optional. Drawn in a Mercator projection fitted to the data, over world country outlines from Natural Earth (public domain), finer when the map shows less than about a continent.
  - `scatter`: `x` against `y`, with optional `color` and `size`. Past 10,000 points a sample is drawn. It always includes the lowest and highest `x`, `y` and `size` of each colour (of the whole chart when there are very many colours) and any point that stands apart from the others; the rest are spread over the rows. A note under the title says how many are shown.
  - `boxplot`: the median, quartiles and outliers of `y`, with one box per value of `x`. Past 50,000 rows they come from a sample that always includes each box's lowest and highest values.
  - `pie`: the category is `x` and the slice size `y`; past 6 slices the smallest are summed as "Other".
  - `kpi`: one measure on `y`, shown as a single number (or a gauge, see `options`).
  - `combo`: bars for the measure on `y` and a line, on its own axis, for the measure on `size`, by the category on `x`.
  - `treemap`: one rectangle per category on `x`, its area sized by `y`.
  - `waterfall`: each category on `x` adds its `y` to a running total; a closing "Total" bar is added.
  - `boxplot`: the raw values of `y` (no measures: rows are not totalled), one box per value of `x` when set.
  - `histogram`: a number field grouped on `x` with its row count on `y` (e.g. `count_units`); values are binned when drawn.
- `options` (optional; left out when every option is at its default) sets how the chart looks:
  - `orientation`: `vertical` (default) or `horizontal` (bar).
  - `stack`: `stacked` (default), `grouped` or `percent` (bar and area with a `color` series).
  - `labels`: `true` prints each bar's value (bar). `hide_points`: `true` drops the dots (line). `smooth`: `true` curves the line (line, area).
  - `hide_basemap`: `true` leaves out the world country outlines (map).
  - `projection`: `mercator` (default; keeps shapes, best for a country or region) or `equal_earth` (keeps areas, best for the world) (map).
  - `donut`: `true` draws a ring (pie). `bins`: about how many bins (histogram, default 20).
  - `gauge`: `true` shows a KPI on a half-circle dial; `gauge_max` sets its end (default: a round number at or above the value).
  - `legend`: `right` (default), `bottom` or `none`.
  - `formats`: how numbers are written, by dataset column, for example `{ "revenue": { "style": "currency", "currency": "EUR" } }`. `style` is `number`, `currency`, `percent` (0.25 is written 25%) or `percent_value` (25 is written 25%). `currency` is a three-letter code (default `USD`), `decimals` is 0 to 6 (default: what suits the style) and `compact: true` shortens large numbers (1.2M). A column's format applies to its values and to their sum, average, minimum and maximum, not to a count. Axes shorten numbers from a million in any case. CSV and Parquet exports keep plain numbers; `twb` and Power BI exports leave formats out.
  - `names`: what the chart calls its fields in axis titles, legends, tooltips, table headers and Excel headers, by result column (a dimension, or a measure's output name), for example `{ "sum_revenue": "Net sales" }`. Without one, a readable form of the column name is used: "Recipient name" for `recipient_name`, "Sum of revenue" for the sum of `revenue`. The data, and the columns of CSV and Parquet exports, keep their own names. `twb` and Power BI exports leave names out.
- `agg`: `sum`, `avg`, `min`, `max`, `count`, `count_distinct`. Without an alias, the output column is `<agg>_<field>`.
- `sort.direction`: `asc` (default) or `desc`. Grouped results are tie-broken by the dimensions, so row order is stable.
- `limit`: a number, or `{"param": "name"}`.

### Filters

```json
{ "field": "region", "op": "in", "values": ["North", "South"] }
{ "field": "total_revenue", "op": "gt", "values": [1000], "scope": "aggregate" }
```

- `op`: `eq`, `ne`, `lt`, `le`, `gt`, `ge`, `in`, `between` (inclusive, exactly two values: lower then upper), `is_null`, `is_not_null` (no values), `matches` (row scope only: keeps rows whose text contains every word of the value, in any form, so "late delivery" matches "Late deliveries"; uses English stemming).
- `scope`: `row` (default, a `WHERE` on a dataset column, applied before grouping) or `aggregate` (a `HAVING` on a measure's output name, applied after grouping).
- A value is a literal (string, number, bool) or a parameter reference `{"param": "name"}`.

## Parameters

```json
{ "name": "top", "type": "integer", "default": 5, "min": 1, "max": 50, "description": "..." }
{ "name": "region", "type": "string", "allowed": ["North", "South"] }
```

- `type`: `string`, `number`, `integer`, `boolean`, `date` (`YYYY-MM-DD`). When absent, the type is taken from `default`, or `string` if there is none.
- A parameter with no `default` is required.
- `allowed` restricts the accepted values. `min` and `max` are inclusive bounds for number, integer and date parameters.
- Every `{"param": ...}` reference must name a declared parameter, or the report is invalid.

Values come from `--param NAME=VALUE` (repeatable) or the default. Each value is parsed and checked against the type and constraints. A bad value stops the run with exit code 3 and writes nothing.

## Dashboards

A dashboard places visuals on a grid and shares filters among them. A report without dashboards is unchanged.

```json
{
  "id": "overview", "title": "Overview", "columns": 12, "row_height": 80,
  "items": [
    { "visual": "revenue_by_region", "x": 0, "y": 0, "w": 6, "h": 4 },
    { "visual": "product_revenue", "x": 6, "y": 0, "w": 6, "h": 4 }
  ],
  "filters": [ { "field": "region", "op": "eq", "values": [ { "param": "region" } ] } ]
}
```

- `id`: unique among dashboards, same name rules as visual ids. `title` is shown above the grid.
- `columns`: 1 to 24, default 12. `row_height`: the height of one grid row in pixels, 20 to 400, default 80.
- `items`: each has `visual` (the id of a visual in the report), and `x`, `y` (0-based grid position, default 0), `w` and `h` (size in grid units, at least 1). Each visual appears at most once per dashboard. An item must fit inside `columns` (`x + w <= columns`), and items must not overlap.
- `filters`: shared filters, written like visual filters but row scope only (see below). Optional; omitted when empty.

A report's `dashboards` array is omitted when empty, so reports written before dashboards existed serialise unchanged. Validation failures (unknown or duplicate ids, a visual placed twice or outside the grid, overlapping items, grid sizes out of range, an aggregate-scope or malformed shared filter, an undeclared parameter) make the report invalid, which is exit code 3.

### Shared filter semantics

A dashboard filter applies to every visual on that dashboard whose dataset has a column named `field` (matched exactly). A visual whose dataset lacks that column is shown without the filter. A shared filter is added after the visual's own filters, and `{"param": ...}` values are bound with the report's parameters. Parameters stay global: one `--param region=North` applies to every dashboard.

A visual placed on two dashboards is rendered once per placement, each with that dashboard's filters, so the two charts can show different numbers.

### Click to filter

In a dashboard's Preview, and in an interactive report, clicking a mark (a bar, a slice, a point) filters the dashboard's other charts to that value; the clicked chart keeps all its marks and fades the others. Ctrl-, Cmd- or Shift-click adds or removes more values. The picks are shown above the grid with **Clear selections**. They are not saved in the report.

### Layout and other formats

- `refresh --format html` (and `publish` and `serve --refresh`, which write HTML) draws one section per dashboard. Each section has a heading and a CSS grid, with `grid-template-columns: repeat(columns, 1fr)` and `grid-auto-rows: <row_height>px`. Each chart sits in its cell, with its title, and resizes with the cell. At 700px wide or less, the grid becomes one column with the cells stacked top to bottom, then left to right.
- When a report has dashboards, the HTML page shows only the dashboards. Visuals that are on no dashboard are not shown.
- The other formats do not use dashboards. `csv`, `parquet`, `svg`, `png`, `pdf` and `xlsx` are written per visual, without dashboard filters or grid, exactly as for a report with no dashboards.

`examples/sample_dashboard.dvz` has two dashboards, a shared `region` parameter filter, and one visual on both dashboards:

```
davilize refresh examples/sample_dashboard.dvz --out out --format html --param region=South
```

## Schedules

A report can declare when it refreshes or publishes. The CLI runs the schedules (`davilize schedule`); see [scheduling.md](scheduling.md) for running them. A report without schedules omits the field.

```json
{ "name": "weekday_refresh", "cron": "30 7 * * 1-5", "action": { "type": "refresh", "out": "out" } }
{ "name": "morning_publish", "cron": "0 6 * * *", "formats": ["html", "xlsx"],
  "params": [ { "name": "region", "value": "South" } ],
  "action": { "type": "publish", "target": "sftp://deploy@example.com/var/www/reports" } }
```

- `name`: unique within the report, compared case-insensitively. Same name rules as visual ids.
- `cron`: five fields, `minute hour day-of-month month day-of-week`, in the machine's **local time**. Each field takes `*`, numbers, lists (`1,15`), ranges (`1-5`), steps (`*/15`, `1-5/2`), and month and day names (`jan`, `mon`). Day of week 0 and 7 are both Sunday. When the day-of-month and the day-of-week are both restricted (neither starts with `*`), a run happens when either one matches, as in standard cron. Six- and seven-field forms (with seconds or years) are rejected. A time that does not exist because of a daylight-saving change is skipped, and a date that never occurs (30 February) never runs.
- `enabled`: default `true`. A disabled schedule stays in the file and does not run. It is omitted from the JSON when `true`.
- `formats`: named as `--format` names them. For a refresh: `html`, `csv`, `parquet`, `svg`, `png`, `pdf`, `xlsx`, default `csv`. For a publish: `html`, `csv`, `parquet`, `png`, `pdf`, `xlsx`, default `html` (SVG is not published).
- `params`: `{ "name", "value" }` pairs for declared parameters. Each value is checked with the parameter's type and constraints; parameters not listed take their defaults.
- `action`: either `{ "type": "refresh", "out": "folder" }`, which writes the outputs into a folder, or `{ "type": "publish", "target": "..." }`, where the target is a folder, `file://`, `s3://` or `sftp://` (see [publishing.md](publishing.md)). A relative folder or local target is resolved against the report's folder.

Credentials never go in a schedule. A target with a password (`user:pass@host`) is rejected. Publish credentials come from environment variables, as described in [publishing.md](publishing.md#credentials), and they must be set for the process that runs the schedule.

Invalid schedules (a bad cron, a duplicate name, an undeclared or badly typed parameter, a target with a password) make the report invalid, which is exit code 3.

## CLI

```
davilize inspect <file>                    Schema and column profile of a data file
davilize run-sql <file|report> "<sql>"     Run SQL over a data file or a report's datasets
davilize refresh <report> --out DIR --format html,svg,png,pdf,csv,parquet,xlsx
davilize publish <report> --target <folder|sftp://...|s3://...>
davilize serve <dir>  [--refresh <report>]
davilize param list <report> [--json]      Show declared parameters
davilize schedule list <report> [--count N]  Show schedules and their next run times
davilize schedule run <report> [--name NAME] [--now]  Run schedules: as a daemon, or once with --now
```

`refresh`, `publish`, `run-sql` and `serve --refresh` accept `--param NAME=VALUE`. In `run-sql`, each parameter is also available as a macro `param_<name>()`. See [publishing.md](publishing.md) for targets and the server.

Exit codes: `0` ok, `2` usage, `3` input (including bad parameters), `4` query or spec, `5` output, `6` publish or network.

`examples/sample_params.dvz` shows filters on measures, calculated fields and parameters together:

```
davilize refresh examples/sample_params.dvz --out out --format html --param top=3 --param region=South
```
