//! Import and export of Tableau and Power BI files.
//!
//! Conversions are best effort: anything the Davilize model cannot express is
//! reported as a warning instead of failing the whole conversion.

pub mod expr;
pub mod fsx;
pub mod live;
mod powerbi;
mod tableau;
mod util;

use std::path::{Path, PathBuf};

use dv_core::Report;

/// What can go wrong while importing or exporting.
#[derive(Debug, thiserror::Error)]
pub enum InteropError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{0}")]
    Archive(String),
    #[error("{0}")]
    Format(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("the converted report is not valid: {0}")]
    Invalid(String),
}

pub(crate) fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> InteropError + '_ {
    move |source| InteropError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// A file format this crate can read or write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Tableau workbook (XML).
    Twb,
    /// Packaged Tableau workbook (zip with data files).
    Twbx,
    /// Power BI report file; import reads the report layout only.
    Pbix,
    /// Power BI template (zip with the model schema and report layout).
    Pbit,
    /// Power BI Project folder (TMDL model + PBIR report).
    Pbip,
}

impl Format {
    /// Detects the format of an existing file or folder.
    pub fn detect(path: &Path) -> Option<Format> {
        if fsx::is_dir(path) {
            return Some(Format::Pbip);
        }
        Self::from_extension(path)
    }

    /// Detects a format from the extension alone (for files that do not exist yet).
    pub fn from_extension(path: &Path) -> Option<Format> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "twb" => Some(Format::Twb),
            "twbx" => Some(Format::Twbx),
            "pbix" => Some(Format::Pbix),
            "pbit" => Some(Format::Pbit),
            "pbip" => Some(Format::Pbip),
            _ => None,
        }
    }
}

/// Checks a translated expression against the engine's calculated-field rules.
/// Arguments: field name and expression. `Err` carries the reason.
pub type ExpressionCheck<'a> = &'a dyn Fn(&str, &str) -> Result<(), String>;

#[derive(Default, Clone, Copy)]
pub struct ImportOptions<'a> {
    /// When set, every translated expression is passed through it and dropped
    /// (with a warning) if it is refused.
    pub check_expression: Option<ExpressionCheck<'a>>,
}

/// The outcome of an import.
#[derive(Debug)]
pub struct Imported {
    pub report: Report,
    /// Things that could not be converted, one sentence each.
    pub warnings: Vec<String>,
    /// Data files written next to the report (unpacked from the workbook).
    pub files: Vec<PathBuf>,
}

/// The outcome of an export.
#[derive(Debug)]
pub struct Exported {
    /// Every file or folder written.
    pub files: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

/// Imports a Tableau or Power BI file (or Power BI Project folder).
///
/// Data files found inside packaged workbooks are unpacked into `out_dir`, and the
/// report's source paths are relative to it, so save the report there.
pub fn import(
    path: &Path,
    out_dir: &Path,
    options: &ImportOptions<'_>,
) -> Result<Imported, InteropError> {
    let format = Format::detect(path).ok_or_else(|| {
        InteropError::Unsupported(format!(
            "{}: not a Tableau (.twb, .twbx) or Power BI (.pbix, .pbit, project folder) file",
            path.display()
        ))
    })?;
    crate::fsx::create_dir_all(out_dir).map_err(io_err(out_dir))?;
    let imported = match format {
        Format::Twb | Format::Twbx => tableau::import(path, out_dir, options)?,
        Format::Pbix | Format::Pbit | Format::Pbip => {
            powerbi::import(path, format, out_dir, options)?
        }
    };
    imported
        .report
        .validate()
        .map_err(|e| InteropError::Invalid(e.to_string()))?;
    Ok(imported)
}

/// Computes the values of a calculated column: `(dataset, column)` to one text cell per
/// row, or why it cannot. A `.pbix` stores calculated columns with their data, so the
/// exporter needs an engine to evaluate them; without one such a report cannot be
/// exported to `.pbix`.
pub type ColumnValues<'a> = &'a dyn Fn(&str, &str) -> Result<Vec<String>, String>;

/// The model type for a DuckDB column type, as the engine names it.
pub fn model_type(duckdb_type: &str) -> &'static str {
    let t = duckdb_type.to_ascii_uppercase();
    match t.as_str() {
        "BOOLEAN" => "boolean",
        "TINYINT" | "SMALLINT" | "INTEGER" | "BIGINT" | "HUGEINT" | "UTINYINT" | "USMALLINT"
        | "UINTEGER" | "UBIGINT" => "int64",
        "FLOAT" | "DOUBLE" | "REAL" => "double",
        "DATE" => "dateTime",
        _ if t.starts_with("DECIMAL") => "double",
        _ if t.starts_with("TIMESTAMP") => "dateTime",
        _ => "string",
    }
}

/// The columns of a dataset as `(name, type)` pairs, with types named as the model
/// names them (`string`, `int64`, `double`, `dateTime`, `boolean`). A dataset that
/// cannot be flattened to a CSV file (custom SQL, say) is exported to `.pbix` as a
/// snapshot of its rows, which needs the engine that can run it.
pub type DatasetColumns<'a> = &'a dyn Fn(&str) -> Result<Vec<(String, String)>, String>;

/// Writes a dataset's rows to a CSV file (with a header row), leaving out the named
/// columns (its calculated fields, which the exported model computes itself). Called for
/// each [`Snapshot`] before the export is written.
pub type WriteSnapshot<'a> = &'a dyn Fn(&Snapshot) -> Result<(), String>;

/// Options for [`export_with`].
#[derive(Default)]
pub struct ExportOptions<'a> {
    pub column_values: Option<ColumnValues<'a>>,
    pub dataset_columns: Option<DatasetColumns<'a>>,
    /// Writes the datasets Power BI and Tableau cannot rebuild (see [`snapshots`]). Without
    /// it those datasets are exported as they are, with a warning.
    pub write_snapshot: Option<WriteSnapshot<'a>>,
    /// Keeps datasets over Postgres and MySQL/MariaDB sources connected to their database
    /// (except in a `.pbix`): looks a connection reference up and returns its connection
    /// string. Only the server, port, database and user are written, never the password.
    pub connection_targets: Option<ConnectionTargets<'a>>,
}

/// Returns the connection string of a connection reference, if it is configured.
pub type ConnectionTargets<'a> = &'a dyn Fn(&str) -> Option<String>;

/// A dataset exported as a CSV file of its rows, written next to the export: Power BI and
/// Tableau cannot run a custom SQL query or an IP lookup (an address in a network or range),
/// and reports hold no connection details for database and web sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub dataset: String,
    /// Columns to leave out: the dataset's calculated fields.
    pub exclude: Vec<String>,
    /// Where the CSV file goes.
    pub path: PathBuf,
}

/// The datasets of `report` that an export as `format` to `out` writes as CSV snapshots:
/// those joined by IP lookups, those reading a database or web source, and (except in a `.pbix`, which holds query results itself)
/// those defined by SQL. Files are named `<export name>.<dataset>.csv`, beside the export
/// (inside a Power BI Project folder).
pub fn snapshots(report: &Report, format: Format, out: &Path) -> Vec<Snapshot> {
    planned_snapshots(report, format, out, &live::LiveTables::new())
}

fn planned_snapshots(
    report: &Report,
    format: Format,
    out: &Path,
    live: &live::LiveTables,
) -> Vec<Snapshot> {
    let stem = out
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "export".to_string());
    let dir = match format {
        Format::Pbip => out.to_path_buf(),
        _ => out.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    report
        .datasets
        .iter()
        .filter(|d| {
            d.joins
                .iter()
                .flat_map(|j| &j.on)
                .any(|k| !k.matches.is_equal())
                || (d.sql.is_some() && format != Format::Pbix)
                || remote_source(report, d).is_some()
        })
        .filter(|d| !live.contains_key(&d.source))
        .map(|d| {
            let path = dir.join(format!("{stem}.{}.csv", d.name));
            Snapshot {
                dataset: d.name.clone(),
                exclude: d.calculated_fields.iter().map(|f| f.name.clone()).collect(),
                // Absolute where there is a working folder, as the report's relative paths are
                // resolved against the report's own folder, not this one.
                path: std::path::absolute(&path).unwrap_or(path),
            }
        })
        .collect()
}

/// The kind of the first source of `dataset` (its own or one it joins) that is not a
/// file: a database or web source, which an export cannot connect to.
fn remote_source<'r>(
    report: &'r Report,
    dataset: &dv_core::Dataset,
) -> Option<&'r dv_core::SourceKind> {
    std::iter::once(&dataset.source)
        .chain(dataset.joins.iter().map(|j| &j.with))
        .filter_map(|name| report.sources.iter().find(|s| &s.name == name))
        .map(|s| &s.kind)
        .find(|k| !matches!(k, dv_core::SourceKind::File { .. }))
}

/// `report` with each snapshot's dataset read from its CSV file instead of rebuilt from
/// joins or SQL, plus a warning for each.
fn with_snapshots(
    report: &Report,
    snapshots: &[Snapshot],
    format: Format,
) -> (Report, Vec<String>) {
    let original = report;
    let mut report = report.clone();
    let mut warnings = Vec::new();
    let tool = match format {
        Format::Twb | Format::Twbx => "Tableau",
        _ => "Power BI",
    };
    for snapshot in snapshots {
        let mut name = format!("{}_snapshot", snapshot.dataset);
        while report.sources.iter().any(|s| s.name == name)
            || report.datasets.iter().any(|d| d.name == name)
        {
            name.push('_');
        }
        report.sources.push(dv_core::Source {
            name: name.clone(),
            kind: dv_core::SourceKind::File {
                path: snapshot.path.clone(),
                format: dv_core::FileFormat::Csv,
            },
        });
        if let Some(dataset) = report
            .datasets
            .iter_mut()
            .find(|d| d.name == snapshot.dataset)
        {
            let why = match remote_source(original, dataset) {
                Some(dv_core::SourceKind::Web { .. }) => "a web source",
                Some(_) => "a database",
                None if dataset.sql.is_some() => "a SQL query",
                None => "an IP lookup",
            };
            dataset.source = name;
            dataset.sql = None;
            dataset.joins.clear();
            let file = snapshot
                .path
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            warnings.push(format!(
                "dataset '{}' uses {why}, which {tool} cannot run: its rows were saved to {file} next to the export. Export again to refresh them",
                snapshot.dataset
            ));
        }
    }
    (report, warnings)
}

/// Exports a report. `report_dir` is the folder the report was loaded from (its
/// relative data paths are resolved against it). For Power BI Project output `out`
/// is a folder; otherwise it is the file to write.
pub fn export(
    report: &Report,
    report_dir: &Path,
    format: Format,
    out: &Path,
) -> Result<Exported, InteropError> {
    export_with(report, report_dir, format, out, &ExportOptions::default())
}

/// [`export`] with options.
pub fn export_with(
    report: &Report,
    report_dir: &Path,
    format: Format,
    out: &Path,
    options: &ExportOptions<'_>,
) -> Result<Exported, InteropError> {
    report
        .validate()
        .map_err(|e| InteropError::Invalid(e.to_string()))?;
    let mut warnings = Vec::new();
    let mut written = Vec::new();
    let made_live;
    let (report, live) = match options.connection_targets {
        Some(targets) if format != Format::Pbix => {
            let (changed, tables, notes) = live::plan(report, targets, options.dataset_columns);
            warnings = notes;
            made_live = changed;
            (&made_live, tables)
        }
        _ => (report, live::LiveTables::new()),
    };
    let snapshotted;
    let report = match options.write_snapshot {
        Some(write) => {
            let planned = planned_snapshots(report, format, out, &live);
            if format == Format::Pbip && !planned.is_empty() {
                std::fs::create_dir_all(out).map_err(|e| InteropError::Io {
                    path: out.to_path_buf(),
                    source: e,
                })?;
            }
            for snapshot in &planned {
                write(snapshot).map_err(|reason| {
                    InteropError::Invalid(format!(
                        "cannot save dataset '{}' for the export: {reason}",
                        snapshot.dataset
                    ))
                })?;
                written.push(snapshot.path.clone());
            }
            let (changed, mut notes) = with_snapshots(report, &planned, format);
            warnings.append(&mut notes);
            snapshotted = changed;
            &snapshotted
        }
        None => {
            for dataset in &report.datasets {
                if dataset
                    .joins
                    .iter()
                    .flat_map(|j| &j.on)
                    .any(|k| !k.matches.is_equal())
                {
                    warnings.push(format!(
                        "dataset '{}' looks IP addresses up in networks or ranges, which Power BI and Tableau cannot join on: its join was exported as equal columns",
                        dataset.name
                    ));
                }
            }
            report
        }
    };
    let mut exported = match format {
        Format::Twb => tableau::export(report, report_dir, false, out, &live),
        Format::Twbx => tableau::export(report, report_dir, true, out, &live),
        Format::Pbit => powerbi::export_pbit(report, report_dir, out, &live),
        Format::Pbip => powerbi::export_pbip(report, report_dir, out, &live),
        Format::Pbix => powerbi::export_pbix(report, report_dir, out, options),
    }?;
    // A packaged workbook holds its data: the snapshot is inside it.
    if format != Format::Twbx {
        exported.files.extend(written);
    }
    warnings.append(&mut exported.warnings);
    exported.warnings = warnings;
    Ok(exported)
}
