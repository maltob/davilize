# Getting started

This guide goes from a CSV file to a chart, then to a report that refreshes on a schedule. It takes about fifteen minutes and uses the files in [examples/](../examples).

## 1. Try it in the browser

Open <https://maltob.github.io/davilize/>. Nothing is installed and nothing is uploaded: the data engine runs in the page. The first visit downloads the engine (about 8 MB). After that the page works offline.

1. Choose **Open data** and pick a CSV, Parquet or JSON file. `examples/sample.csv` works well: orders with a date, region, product, units and revenue.
2. The fields appear on the left, split into **dimensions** (text and dates, used to group) and **measures** (numbers, added up).
3. Drag `region` to **Columns** and `revenue` to **Rows**. A bar chart appears. The chart gallery marks the types that suit these fields; try **Pie**, or keep **Bar** and set **Bars** to **Across** in the style options for horizontal bars.
4. Drag `order_date` to Columns instead, and the recommendation changes to a line.
5. Use **New chart** to make a second chart, then **New dashboard** to lay the visuals out on a grid. A filter added there applies to every visual on the dashboard.
6. **Save** downloads a `.dvz` report. It is a small JSON file that names the data files but doesn't contain them and never contains passwords.

The desktop app works the same way and can also read PostgreSQL, publish, and schedule. See [Quick start](../README.md#quick-start) to build it.

## 2. Run the report from the command line

Build the CLI once (the first build compiles DuckDB and takes several minutes):

```
cargo build --release -p dv-cli
```

Look at a data file:

```
davilize inspect examples/sample.csv
davilize run-sql examples/sample.csv "SELECT region, sum(revenue) FROM sample GROUP BY 1"
```

Refresh a report: every visual is re-run against the current data, and the outputs are written to a folder.

```
davilize refresh examples/sample.dvz --out out --format html,png,xlsx
```

`out/sample.html` is the whole report as one interactive page; there's a PNG per chart, and one workbook with a sheet per visual. Add `--offline --vendor-dir DIR` for an HTML page that works with no network.

## 3. Parameters

A report can declare typed parameters, used in filters and SQL. List them, then override any of them:

```
davilize param list examples/sample_params.dvz
davilize refresh examples/sample_params.dvz --out out --format html --param region=South --param top=3
```

A value of the wrong type, or outside the declared range, stops with exit code `3` before anything runs.

## 4. Publish and schedule

Publish the refreshed report to a folder, S3 or SFTP, with a manifest of file digests:

```
davilize publish examples/sample.dvz --target ./site --dry-run
davilize publish examples/sample.dvz --target ./site
davilize serve ./site
```

Credentials come from the environment only; see [publishing.md](publishing.md).

A report can carry its own schedules:

```
davilize schedule list examples/sample_scheduled.dvz
davilize schedule run examples/sample_scheduled.dvz --now
```

Run `schedule run --now` from Windows Task Scheduler or cron, or run `schedule run` without `--now` as a long-running process. [scheduling.md](scheduling.md) has ready-made Task Scheduler and cron lines.

## 5. Bring in existing work

Tableau workbooks and Power BI files convert to `.dvz` reports, and back:

```
davilize import sales.twbx --out sales.dvz
davilize export sales.dvz --format pbit --out sales.pbit
```

Anything that can't be converted is listed as a warning. See [interop.md](interop.md).

## Where next

- [Command line reference](cli.md): every command, flag and exit code.
- [Report files](reports.md): datasets, joins, filters, calculated fields, parameters, dashboards, and the compatibility promise.
- [Publishing](publishing.md) and [scheduling](scheduling.md).
