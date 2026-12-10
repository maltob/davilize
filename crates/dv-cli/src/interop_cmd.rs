//! `davilize import` and `davilize export`: Tableau and Power BI files.

use std::path::{Path, PathBuf};

use clap::ValueEnum;
use dv_core::Report;
use dv_engine::Engine;
use dv_interop::{ExportOptions, Format, ImportOptions, InteropError};
use serde_json::json;

use crate::{CliError, CliResult, EXIT_INPUT, EXIT_OUTPUT, Log};

#[derive(Clone, Copy, ValueEnum)]
pub enum InteropFormat {
    /// Tableau workbook (XML).
    Twb,
    /// Packaged Tableau workbook, with the data files inside.
    Twbx,
    /// Power BI template; open it in Power BI Desktop and save as .pbix.
    Pbit,
    /// Power BI Project folder (TMDL model + PBIR report).
    Pbip,
    /// Power BI Desktop file: the tables with a snapshot of their CSV data, and their relationships.
    Pbix,
    /// Interactive report: one HTML page with the report and its data, which runs in a browser.
    /// It loads its engine from the Davilize site unless --offline.
    Interactive,
}

impl InteropFormat {
    fn format(self) -> Format {
        match self {
            InteropFormat::Twb => Format::Twb,
            InteropFormat::Twbx => Format::Twbx,
            InteropFormat::Pbit => Format::Pbit,
            InteropFormat::Pbip => Format::Pbip,
            InteropFormat::Pbix => Format::Pbix,
            InteropFormat::Interactive => unreachable!("written by export_interactive"),
        }
    }
}

fn interop_error(err: InteropError, code: u8) -> CliError {
    CliError {
        code,
        message: err.to_string(),
    }
}

/// Imports `input` and writes the report to `out`. Data files found inside the
/// input are unpacked next to `out`.
pub fn import_file(input: &Path, out: &Path, log: &Log) -> CliResult<()> {
    let out_dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let engine = Engine::new()?;
    let check = |field: &str, expression: &str| {
        engine
            .check_calculated_expression(field, expression)
            .map_err(|e| e.to_string())
    };
    let options = ImportOptions {
        check_expression: Some(&check),
    };
    let imported =
        dv_interop::import(input, &out_dir, &options).map_err(|e| interop_error(e, EXIT_INPUT))?;
    imported.report.save(out).map_err(|e| CliError {
        code: EXIT_OUTPUT,
        message: e.to_string(),
    })?;
    for warning in &imported.warnings {
        log.warn(warning, json!({}));
    }
    log.info(
        &format!(
            "imported {} into {}: {} source(s), {} dataset(s), {} visual(s), {} dashboard(s), {} warning(s)",
            input.display(),
            out.display(),
            imported.report.sources.len(),
            imported.report.datasets.len(),
            imported.report.visuals.len(),
            imported.report.dashboards.len(),
            imported.warnings.len()
        ),
        json!({
            "report": out.display().to_string(),
            "warnings": imported.warnings.len(),
            "data_files": imported.files.len(),
        }),
    );
    Ok(())
}

/// Where an offline interactive report gets the engine files it carries.
pub enum ViewerFiles<'a> {
    /// Loaded from the Davilize site when the page opens (not offline).
    Site,
    /// Downloaded from the Davilize site now.
    Download,
    /// Read from a folder laid out like the site (a web build's output).
    Folder(&'a Path),
}

/// Writes the interactive report for `input` to `out`.
pub fn export_interactive(
    input: &Path,
    out: &Path,
    viewer: ViewerFiles<'_>,
    log: &Log,
) -> CliResult<()> {
    let report = Report::load(input)?;
    let report_dir = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let fail = |code: u8| move |message: String| CliError { code, message };
    let assets = match viewer {
        ViewerFiles::Site => None,
        ViewerFiles::Folder(dir) => {
            Some(dv_render::interactive::read_assets(dir).map_err(fail(EXIT_INPUT))?)
        }
        ViewerFiles::Download => {
            let paths: Vec<&str> = dv_render::interactive::INLINE_ASSETS
                .iter()
                .map(|(_, p)| *p)
                .collect();
            Some(
                dv_engine::web::download_assets(dv_render::interactive::SITE, &paths)
                    .map_err(fail(EXIT_INPUT))?,
            )
        }
    };
    let engine = Engine::new()?;
    engine.register_report(&report, &report_dir)?;
    let html = dv_render::interactive::build(
        &report,
        |sql| engine.query(sql).map_err(|e| e.to_string()),
        assets.as_deref(),
    )
    .map_err(fail(EXIT_INPUT))?;
    std::fs::write(out, &html)
        .map_err(|e| fail(EXIT_OUTPUT)(format!("cannot write {}: {e}", out.display())))?;
    log.info(
        &format!("wrote {} ({} KB)", out.display(), html.len() / 1024),
        json!({ "path": out.display().to_string(), "bytes": html.len(), "offline": assets.is_some() }),
    );
    Ok(())
}

/// Exports the report at `input` as `format` to `out`.
pub fn export_file(
    input: &Path,
    format: InteropFormat,
    out: &Path,
    live: bool,
    log: &Log,
) -> CliResult<()> {
    let report = Report::load(input)?;
    let report_dir = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    // A .pbix stores calculated columns with their data, and datasets Power BI and Tableau
    // cannot rebuild (SQL, IP lookups) are saved as CSV files: the engine computes both.
    let snapshots = dv_interop::snapshots(&report, format.format(), out);
    let exported = if matches!(format, InteropFormat::Pbix) || !snapshots.is_empty() {
        let engine = Engine::new()?;
        engine.register_report(&report, &report_dir)?;
        let write = |s: &dv_interop::Snapshot| {
            engine
                .write_csv(&s.dataset, &s.exclude, &s.path)
                .map_err(|e| e.to_string())
        };
        let compute = |dataset: &str, column: &str| {
            engine
                .column_text(dataset, column)
                .map_err(|e| e.to_string())
        };
        let describe = |dataset: &str| {
            engine
                .schema(dataset)
                .map(|columns| {
                    columns
                        .into_iter()
                        .map(|c| (c.name, dv_interop::model_type(&c.data_type).to_string()))
                        .collect()
                })
                .map_err(|e| e.to_string())
        };
        let targets = |connection: &str| dv_engine::resolve_connection(connection).ok();
        let options = ExportOptions {
            column_values: Some(&compute),
            dataset_columns: Some(&describe),
            write_snapshot: Some(&write),
            connection_targets: live.then_some(&targets as dv_interop::ConnectionTargets<'_>),
        };
        dv_interop::export_with(&report, &report_dir, format.format(), out, &options)
    } else {
        dv_interop::export(&report, &report_dir, format.format(), out)
    }
    .map_err(|e| interop_error(e, EXIT_OUTPUT))?;
    for warning in &exported.warnings {
        log.warn(warning, json!({}));
    }
    log.info(
        &format!(
            "exported {} to {} ({} warning(s))",
            input.display(),
            out.display(),
            exported.warnings.len()
        ),
        json!({ "output": out.display().to_string(), "warnings": exported.warnings.len() }),
    );
    Ok(())
}
