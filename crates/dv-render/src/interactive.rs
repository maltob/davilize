//! The interactive report: one HTML file that carries a report and its data, and runs it in the
//! browser with the same engine as the web version (DuckDB-Wasm and dv-wasm). Readers can switch
//! dashboards, change parameters and filters, and click a chart to filter the others, with
//! nothing installed and nothing uploaded.
//!
//! The engine either loads from the Davilize site when the file is opened ([`Viewer::Site`],
//! a small file that needs internet), or travels inside the file ([`Viewer::Inline`], about
//! 20 MB, works offline). This module plans what data goes in ([`plan`]) and writes the page
//! ([`page`]); the caller runs the queries, because only it has an engine.
//!
//! Data and engine files are stored gzip-compressed and base64-encoded in `<script>` elements
//! of unknown type, which the browser never runs; the page's loader decodes them.

use std::io::Write;

use dv_core::{FileFormat, Report, Source, SourceKind};

use crate::html::{escape_html, json_for_script};

/// The site the engine loads from by default.
pub const SITE: &str = "https://maltob.github.io/davilize/";

/// A table the interactive report carries: the rows of `relation` in the exporting engine,
/// without the `exclude` columns, stored as the Arrow file source `name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedTable {
    pub name: String,
    pub relation: String,
    pub exclude: Vec<String>,
}

/// What an interactive report holds: the report as the viewer opens it, and the tables to fill.
#[derive(Debug, Clone)]
pub struct Plan {
    pub report: Report,
    pub tables: Vec<PlannedTable>,
}

/// The file name of a table's data inside the page.
pub fn table_file(name: &str) -> String {
    format!("{name}.arrow")
}

/// Works out the data an interactive report needs. A file read from a URL stays a URL. Every
/// other file and web source is carried as the
/// rows it reads, under its own name, so the datasets, joins and calculated fields on top of it
/// run again in the browser. A database cannot be reached from the page, so each dataset that
/// reads one is carried as its rows instead (without its calculated fields, which the viewer
/// computes), and the database source is dropped.
pub fn plan(report: &Report) -> Plan {
    let mut out = report.clone();
    let mut tables = Vec::new();
    let taken = |out: &Report, name: &str| {
        out.sources.iter().any(|s| s.name == name) || out.datasets.iter().any(|d| d.name == name)
    };
    let mut databases = Vec::new();
    out.sources.clear();
    for source in &report.sources {
        match &source.kind {
            SourceKind::Database { .. } => databases.push(source.name.clone()),
            // A file on the web stays a URL: the page reads it itself, in byte ranges, so a
            // large file is not packed into the report.
            SourceKind::File { path, .. } if dv_core::remote_url(path).is_some() => {
                out.sources.push(source.clone());
            }
            _ => {
                tables.push(PlannedTable {
                    name: source.name.clone(),
                    relation: source.name.clone(),
                    exclude: Vec::new(),
                });
                out.sources.push(arrow_source(&source.name));
            }
        }
    }
    for index in 0..out.datasets.len() {
        let dataset = &out.datasets[index];
        if !databases.contains(&dataset.source) {
            continue;
        }
        let mut name = format!("{}_data", dataset.name);
        while taken(&out, &name) {
            name.push('_');
        }
        tables.push(PlannedTable {
            name: name.clone(),
            relation: dataset.name.clone(),
            exclude: dataset
                .calculated_fields
                .iter()
                .map(|f| f.name.clone())
                .collect(),
        });
        out.sources.push(arrow_source(&name));
        let dataset = &mut out.datasets[index];
        dataset.source = name;
        dataset.sql = None;
    }
    Plan {
        report: out,
        tables,
    }
}

fn arrow_source(name: &str) -> Source {
    Source {
        name: name.to_string(),
        kind: SourceKind::File {
            path: table_file(name).into(),
            format: FileFormat::Arrow,
        },
    }
}

/// The SQL that reads a planned table's rows in the exporting engine.
pub fn table_sql(table: &PlannedTable) -> String {
    let q = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
    let exclude = if table.exclude.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = table.exclude.iter().map(|n| q(n)).collect();
        format!(" EXCLUDE ({})", names.join(", "))
    };
    format!("SELECT *{exclude} FROM {}", q(&table.relation))
}

/// `batches` as one Arrow IPC stream.
pub fn ipc(batches: &[arrow::record_batch::RecordBatch]) -> Result<Vec<u8>, String> {
    let schema = match batches.first() {
        Some(b) => b.schema(),
        None => std::sync::Arc::new(arrow::datatypes::Schema::empty()),
    };
    let mut writer = arrow::ipc::writer::StreamWriter::try_new(Vec::new(), &schema)
        .map_err(|e| e.to_string())?;
    for batch in batches {
        writer.write(batch).map_err(|e| e.to_string())?;
    }
    writer.into_inner().map_err(|e| e.to_string())
}

/// The engine files for an offline page, from a folder laid out like the Davilize site.
pub fn read_assets(site_dir: &std::path::Path) -> Result<Vec<Vec<u8>>, String> {
    INLINE_ASSETS
        .iter()
        .map(|(_, path)| {
            let file = site_dir.join(path);
            std::fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))
        })
        .collect()
}

/// Writes the interactive page for `report`: plans it, reads each table with `query` (SQL in
/// the engine that has the report open), and loads the engine from [`SITE`], or with `assets`
/// (the files of [`INLINE_ASSETS`], in order) carries it.
pub fn build<E: From<String>>(
    report: &Report,
    mut query: impl FnMut(&str) -> Result<Vec<arrow::record_batch::RecordBatch>, E>,
    assets: Option<&[Vec<u8>]>,
) -> Result<String, E> {
    let planned = plan(report);
    let mut tables = Vec::with_capacity(planned.tables.len());
    for table in &planned.tables {
        let batches = query(&table_sql(table))?;
        tables.push((table.name.clone(), ipc(&batches)?));
    }
    Ok(match assets {
        None => page(&planned.report, &tables, &Viewer::Site(SITE)),
        Some(files) => {
            if files.len() != INLINE_ASSETS.len() {
                return Err(E::from(
                    "one file is needed for each engine asset".to_string(),
                ));
            }
            let named: Vec<(&str, &[u8])> = INLINE_ASSETS
                .iter()
                .map(|(n, _)| *n)
                .zip(files.iter().map(Vec::as_slice))
                .collect();
            page(&planned.report, &tables, &Viewer::Inline(&named))
        }
    })
}

/// Where the page gets the engine.
pub enum Viewer<'a> {
    /// From a site (ending in `/`) that serves `viewer/` and `pkg/` as the Davilize site does.
    Site(&'a str),
    /// Carried in the page: `(name, bytes)` for each of [`INLINE_ASSETS`].
    Inline(&'a [(&'a str, &'a [u8])]),
}

/// The engine files an offline page carries, by name, with their path on the site.
pub const INLINE_ASSETS: &[(&str, &str)] = &[
    ("viewer.js", "viewer/viewer.js"),
    ("viewer.css", "viewer/viewer.css"),
    ("duckdb.wasm", "viewer/duckdb.wasm"),
    ("duckdb-worker.js", "viewer/duckdb-worker.js"),
    ("pkg/dv_wasm.js", "pkg/dv_wasm.js"),
    ("pkg/dv_wasm_bg.wasm", "pkg/dv_wasm_bg.wasm"),
];

/// Gzip at the default level: fast, and the engine files shrink to about a third.
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    // Writing to a Vec cannot fail.
    let _ = encoder.write_all(bytes);
    encoder.finish().unwrap_or_default()
}

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Breaks long base64 text into lines, which editors and diff tools cope with better.
fn wrapped(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 76 + 1);
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 76 == 0 {
            out.push('\n');
        }
        out.push(c);
    }
    out
}

/// The page: `report` (as [`plan`] returned it), `tables` (`(name, Arrow IPC stream)` for each
/// planned table) and the engine from `viewer`.
pub fn page(report: &Report, tables: &[(String, Vec<u8>)], viewer: &Viewer<'_>) -> String {
    let report_json = serde_json::to_value(report).unwrap_or_default();
    let mut blobs = String::new();
    for (name, bytes) in tables {
        blobs.push_str(&format!(
            "<script type=\"application/x-davilize-gzip\" data-dv-table=\"{}\">\n{}\n</script>\n",
            escape_html(name),
            wrapped(&base64(&gzip(bytes)))
        ));
    }
    let base = match viewer {
        Viewer::Site(url) => serde_json::Value::String((*url).to_string()),
        Viewer::Inline(assets) => {
            for (name, bytes) in *assets {
                blobs.push_str(&format!(
                    "<script type=\"application/x-davilize-gzip\" data-dv-asset=\"{}\">\n{}\n</script>\n",
                    escape_html(name),
                    wrapped(&base64(&gzip(bytes)))
                ));
            }
            serde_json::Value::Null
        }
    };
    let title = escape_html(&report.name);
    let version = env!("CARGO_PKG_VERSION");
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="generator" content="Davilize {version}">
<title>{title}</title>
<style>
body{{margin:0;font:15px/1.5 system-ui,sans-serif;background:#0f1115;color:#e6e8ee}}
@media (prefers-color-scheme: light){{body{{background:#f7f8fa;color:#1d2330}}}}
.dv-start{{max-width:40rem;margin:4rem auto;padding:0 1rem}}
</style>
</head>
<body>
<div id="root"><div class="dv-start" role="status"><h1>{title}</h1><p id="dv-status">Loading the report…</p></div></div>
<noscript><p class="dv-start">This report runs in your browser and needs JavaScript.</p></noscript>
<script type="application/json" id="dv-report">{report}</script>
{blobs}<script type="module">
const BASE = {base};
const status = (text) => {{ const el = document.getElementById("dv-status"); if (el) el.textContent = text; }};
const unpack = async (el) => {{
  const text = atob(el.textContent.replace(/\s+/g, ""));
  const bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}};
try {{
  const report = JSON.parse(document.getElementById("dv-report").textContent);
  const tables = [];
  for (const el of document.querySelectorAll("script[data-dv-table]")) tables.push({{ name: el.dataset.dvTable, bytes: await unpack(el) }});
  // Paths as the viewer asks for them, and where each one is on the site.
  const FILES = {{ "viewer.js": "viewer/viewer.js", "viewer.css": "viewer/viewer.css", "duckdb.wasm": "viewer/duckdb.wasm",
    "duckdb-worker.js": "viewer/duckdb-worker.js", "pkg/dv_wasm.js": "pkg/dv_wasm.js", "pkg/dv_wasm_bg.wasm": "pkg/dv_wasm_bg.wasm" }};
  const TYPES = {{ js: "text/javascript", css: "text/css", wasm: "application/wasm" }};
  const files = {{}};
  for (const [name, path] of Object.entries(FILES)) {{
    if (BASE) files[name] = BASE + path;
    else files[name] = URL.createObjectURL(new Blob([await unpack(document.querySelector(`script[data-dv-asset="${{name}}"]`))],
      {{ type: TYPES[name.split(".").pop()] }}));
  }}
  const assets = {{ files, extensions: BASE ? BASE + "duckdb-extensions" : null }};
  globalThis.DAVILIZE_ASSETS = assets;
  status("Starting the engine…");
  const css = document.createElement("link");
  css.rel = "stylesheet";
  css.href = files["viewer.css"];
  document.head.append(css);
  const viewer = await import(files["viewer.js"]);
  await viewer.start(document.getElementById("root"), {{ report, tables }});
}} catch (error) {{
  status("The report could not start: " + (error && error.message ? error.message : error) +
    (BASE ? ". It loads its engine from " + BASE + ", so it needs an internet connection." : ""));
  console.error(error);
}}
</script>
</body>
</html>
"#,
        report = json_for_script(&report_json),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_files_stay_urls() {
        let mut report = report();
        report.sources.push(Source {
            name: "big".into(),
            kind: SourceKind::File {
                path: "https://data.example.com/trips.parquet".into(),
                format: FileFormat::Parquet,
            },
        });
        let plan = plan(&report);
        assert!(plan.tables.iter().all(|t| t.name != "big"));
        let kept = plan
            .report
            .sources
            .iter()
            .find(|s| s.name == "big")
            .unwrap();
        assert_eq!(kept, report.sources.last().unwrap());
    }

    fn report() -> Report {
        serde_json::from_value(serde_json::json!({
            "version": 1, "name": "Shop <&> report",
            "sources": [
                { "name": "sales", "type": "file", "path": "sales.csv", "format": "csv" },
                { "name": "db", "type": "database", "kind": "postgres", "connection": "wh" },
                { "name": "api", "type": "web", "url": "https://example.com/x.json" }
            ],
            "datasets": [
                { "name": "orders", "source": "db", "sql": "SELECT * FROM \"db\".\"orders\"",
                  "calculated_fields": [{ "name": "double_units", "expression": "units * 2" }] },
                { "name": "joined", "source": "orders",
                  "joins": [{ "with": "sales", "on": [{ "left": "id", "right": "id" }] }] }
            ],
            "visuals": []
        }))
        .unwrap()
    }

    #[test]
    fn files_and_web_sources_travel_as_rows_and_database_datasets_as_their_rows() {
        let planned = plan(&report());
        let names: Vec<_> = planned
            .tables
            .iter()
            .map(|t| (t.name.as_str(), t.relation.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("sales", "sales"),
                ("api", "api"),
                ("orders_data", "orders")
            ]
        );
        assert_eq!(planned.tables[2].exclude, ["double_units"]);
        let r = &planned.report;
        assert!(r.sources.iter().all(|s| matches!(
            &s.kind,
            SourceKind::File { format: FileFormat::Arrow, path } if path.to_string_lossy() == table_file(&s.name)
        )));
        let orders = r.datasets.iter().find(|d| d.name == "orders").unwrap();
        assert_eq!(
            (orders.source.as_str(), orders.sql.is_none()),
            ("orders_data", true)
        );
        assert_eq!(
            orders.calculated_fields.len(),
            1,
            "the viewer computes calculated fields"
        );
        r.validate().unwrap();
    }

    #[test]
    fn the_page_escapes_the_report_and_carries_compressed_data() {
        let planned = plan(&report());
        let html = page(
            &planned.report,
            &[("sales".into(), b"rows".to_vec())],
            &Viewer::Site(SITE),
        );
        assert!(html.contains("<title>Shop &lt;&amp;&gt; report</title>"));
        assert!(
            !html.contains("Shop <&> report"),
            "the report JSON is escaped too"
        );
        assert!(html.contains(r#"data-dv-table="sales""#));
        assert!(html.contains(&format!("const BASE = \"{SITE}\";")));
        let offline = page(
            &planned.report,
            &[],
            &Viewer::Inline(&[("viewer.js", b"x")]),
        );
        assert!(offline.contains("const BASE = null;"));
        assert!(offline.contains(r#"data-dv-asset="viewer.js""#));
    }

    #[test]
    fn base64_and_gzip_round_trip_shapes() {
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(&gzip(b"hello")[..2], &[0x1f, 0x8b]);
    }
}
