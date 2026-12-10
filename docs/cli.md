# Command line reference

`davilize` runs reports with no GUI, for scripts, cron and Windows Task Scheduler. `davilize <command> --help` prints the full help for any command.

## Stability

From 1.0 the command line changes only by addition, within a major version:

- Commands, arguments, flags and the values a flag accepts are never removed or renamed.
- Exit codes keep their meaning.
- The JSON written by `--json`, `param list --json` and `schedule list --json` only gains fields.
- Default values of flags do not change.

Not covered: the wording of human-readable messages and help text, the table layout of `inspect` and `run-sql --format table`, and anything marked experimental.

The surface is recorded in [crates/dv-cli/tests/cli_contract.txt](../crates/dv-cli/tests/cli_contract.txt) and checked by `crates/dv-cli/tests/contract.rs`, which also checks each exit code. Removing anything from that file is a breaking change and needs a new major version. Additions update the file in the same change.

## Exit codes

| Code | Meaning | Examples |
|---|---|---|
| `0` | Success | |
| `2` | Usage | unknown command or flag, missing argument, a value a flag doesn't accept |
| `3` | Input | report or data file missing or unreadable, invalid report, unknown or badly typed `--param`, missing connection variable |
| `4` | Query or spec | SQL error, dataset SQL refused by the check, a visual that can't be built from its fields |
| `5` | Output | output folder can't be created, a file can't be written |
| `6` | Publish or network | target unreachable, credentials refused, upload failed, server can't bind |

`schedule run --now` exits with the code of the first failed schedule. A scheduler can retry on `6` and alert on the rest.

## Global options

| Option | |
|---|---|
| `--json` | Write log events to stderr as JSON lines, one object per event, with at least `level` and `msg`. |
| `-h`, `--help` | Print help. |
| `-V`, `--version` | Print the version. |

stdout carries results only (query output, JSON listings), so it can be piped. Logs and errors go to stderr.

## Commands

### `inspect <FILE>`
Schema and column profile of a CSV, Parquet, JSON, Arrow IPC, Excel or geographic file.

### `run-sql <INPUT> <SQL>`
Run SQL over a data file (a view named after the file stem) or over a `.dvz` report's sources and datasets.

| Option | |
|---|---|
| `--format table\|csv\|json` | Output on stdout. Default `table`. |
| `--param NAME=VALUE` | Bind a report parameter (repeatable). Available in SQL as `"param_<name>"()`. |

### `refresh <REPORT> --out <DIR>`
Run every visual and write outputs to `DIR` (created if missing).

| Option | |
|---|---|
| `--format csv,parquet,html,svg,png,pdf,xlsx` | Comma-separated. Default `csv`. Data and images are per visual; `html` and `xlsx` are one file per report. |
| `--offline --vendor-dir DIR` | Inline the vega libraries into the HTML. |
| `--param NAME=VALUE` | Override a parameter (repeatable). |

### `publish <REPORT> --target <URL>`
Refresh into a temporary folder, add `manifest.json`, and upload. Targets: a folder, `s3://bucket/prefix`, `sftp://user@host[:port]/path`. See [publishing.md](publishing.md).

| Option | |
|---|---|
| `--format html,xlsx,png,pdf,csv,parquet,svg` | Default `html`, which is always included. |
| `--dry-run` | List files, sizes and digests without connecting. |
| `--trust-new-host-key` | SFTP: record an unknown host key on first use. |
| `--offline --vendor-dir DIR`, `--param` | As for `refresh`. |

### `serve <DIR>`
Serve a folder over HTTP. See [publishing.md](publishing.md).

| Option | |
|---|---|
| `--port N` | Default `8080`; `0` picks a free port. |
| `--bind ADDR` | Default `127.0.0.1`. |
| `--refresh REPORT` | Re-run the report in the background and serve the newest output. |
| `--every SECONDS` | With `--refresh`. Default `300`. |
| `--format`, `--offline --vendor-dir`, `--param` | As for `refresh`; `--param` needs `--refresh`. |

### `import <FILE> --out <REPORT>`
Convert a Tableau or Power BI file into a `.dvz` report. What can't be converted is listed as warnings. See [interop.md](interop.md).

### `export <REPORT> --format twb|twbx|pbit|pbip|pbix|interactive --out <PATH> [--live] [--offline [--viewer-dir <DIR>]]`
Write a report as a Tableau workbook or Power BI file. With `--live`, datasets over Postgres and MySQL/MariaDB sources stay connected to the database instead of being saved as CSV files (not for `pbix`). See [interop.md](interop.md#live-database-connections).

`--format interactive` writes one HTML file that opens the report in a browser with its dashboards, parameters and filters working. By default the file is small and loads the Davilize engine from https://maltob.github.io/davilize/ when it opens. `--offline` packs the engine into the file instead (about 20 MB), downloading it from that site once at export time; `--viewer-dir <DIR>` reads it from a local web build (`app/dist`) rather than downloading. `--offline` is refused with any other format. See [publishing.md](publishing.md#interactive-reports).

### `param list <REPORT>`
List declared parameters. With `--json`, a JSON array on stdout.

### `schedule list <REPORT> [--count N]`
List schedules and their next `N` run times (default 3). With `--json`, a JSON array on stdout.

### `schedule run <REPORT>`
Run schedules as a daemon, or once with `--now`. See [scheduling.md](scheduling.md).

| Option | |
|---|---|
| `--now` | Run once and exit. |
| `--name NAME` | Only this schedule (repeatable). |
| `--trust-new-host-key`, `--offline --vendor-dir` | As for `publish`. |

## Environment

| Variable | |
|---|---|
| `DAVILIZE_CONN_<NAME>` | The secret for a report's connection reference `<NAME>`: a SQLite file path or a Postgres or MySQL connection string for a database source; `user:password`, a token or an API key for a web source; an app registration's client secret for a Microsoft sign-in (see [reports](reports.md#web-sources)). |
| `DAVILIZE_REFRESH_TOKEN` | Enables `POST /refresh` on `serve --refresh`. |
| `AWS_*` | S3 credentials, region and `AWS_ENDPOINT_URL`. |

Credentials are read from the environment only and never stored in a report.
