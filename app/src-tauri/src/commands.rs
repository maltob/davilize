//! Tauri commands. Each one hands its work to a blocking thread, so a slow
//! query never stalls the webview. Logic lives in [`crate::service`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dv_core::{Dataset, DbKind, Filter, Parameter, Report, Source, Visual};
use tauri::State;

use crate::error::ApiError;
use crate::service::{
    self, AddedDataset, ColumnView, ConnectedDatabase, ExportFormat, ExportSummary, ImportedReport,
    OpenedReport, QueryTable, RenderedVisual,
};
use crate::state::AppState;

type Shared<'a> = State<'a, Arc<AppState>>;

/// Runs `work` on a blocking thread and returns its result.
async fn blocking<T, F>(work: F) -> Result<T, ApiError>
where
    F: FnOnce() -> Result<T, ApiError> + Send + 'static,
    T: Send + 'static,
{
    match tauri::async_runtime::spawn_blocking(work).await {
        Ok(result) => result,
        Err(err) => Err(ApiError::internal(format!("background task failed: {err}"))),
    }
}

/// Registers data files with the engine. `existing_names` are the report's current names.
#[tauri::command]
pub async fn add_data_files(
    state: Shared<'_>,
    existing_names: Vec<String>,
    paths: Vec<String>,
) -> Result<Vec<AddedDataset>, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let engine = state.lock_engine()?;
        service::add_data_files(&engine, &existing_names, &paths)
    })
    .await
}

/// Reads a `.dvz` file and replaces the engine's sources with the report's.
#[tauri::command]
pub async fn open_report(state: Shared<'_>, path: String) -> Result<OpenedReport, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let (engine, opened) = service::open_report(Path::new(&path))?;
        state.replace_engine(engine)?;
        Ok(opened)
    })
    .await
}

/// Reads the open report's data again (files changed on disk, web sources, databases).
/// `path` is the report's file, if saved, for resolving relative source paths.
#[tauri::command]
pub async fn refresh_report(
    state: Shared<'_>,
    report: Report,
    path: Option<String>,
) -> Result<OpenedReport, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let base = path
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf();
        let shown = path.unwrap_or_default();
        let (engine, opened) = service::reload_report(report, &shown, &base)?;
        state.replace_engine(engine)?;
        Ok(opened)
    })
    .await
}

/// Converts a Tableau (.twb, .twbx) or Power BI (.pbit, .pbix, project folder) file
/// to a `.dvz` saved next to it, then opens it like `open_report` does.
#[tauri::command]
pub async fn import_report(state: Shared<'_>, path: String) -> Result<ImportedReport, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let (engine, imported) = service::import_report(Path::new(&path))?;
        state.replace_engine(engine)?;
        Ok(imported)
    })
    .await
}

/// Validates and writes a `.dvz` file. Returns the stored report.
#[tauri::command]
pub async fn save_report(path: String, report: Report) -> Result<Report, ApiError> {
    blocking(move || service::save_report(Path::new(&path), &report)).await
}

/// Writes the bundled sample report into a `davilize-sample` folder in the user's
/// temp directory and returns the absolute path of its `.dvz` file.
#[tauri::command]
pub async fn create_sample_report() -> Result<String, ApiError> {
    blocking(|| {
        let folder = std::env::temp_dir().join(service::SAMPLE_FOLDER);
        let path = service::write_sample_report(&folder)?;
        Ok(path.display().to_string())
    })
    .await
}

/// The first rows of a dataset for the preview grid.
#[tauri::command]
pub async fn preview_dataset(
    state: Shared<'_>,
    dataset: String,
    limit: Option<u32>,
) -> Result<QueryTable, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::preview(
            &engine,
            &dataset,
            limit.unwrap_or(service::MAX_PREVIEW_ROWS),
        )
    })
    .await
}

/// The rows of a dataset matching a full-text search, best first.
#[tauri::command]
pub async fn search_dataset(
    state: Shared<'_>,
    dataset: String,
    query: String,
    limit: Option<u32>,
) -> Result<QueryTable, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::search(
            &engine,
            &dataset,
            &query,
            limit.unwrap_or(service::MAX_PREVIEW_ROWS),
        )
    })
    .await
}

/// The most common values of a column that contain `text`, offered for a filter.
#[tauri::command]
pub async fn column_values(
    state: Shared<'_>,
    dataset: String,
    column: String,
    text: String,
    limit: u32,
) -> Result<QueryTable, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::column_values(&engine, &dataset, &column, &text, limit)
    })
    .await
}

/// Per-column statistics (DuckDB `SUMMARIZE`) for a dataset.
#[tauri::command]
pub async fn profile_dataset(state: Shared<'_>, dataset: String) -> Result<QueryTable, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::profile(&engine, &dataset)
    })
    .await
}

/// Runs one visual as placed on a dashboard: `filters` are the dashboard's shared
/// filters, added for the visual's dataset when it has the column. Same parameter
/// rules as `render_visual`.
#[tauri::command]
pub async fn render_dashboard_visual(
    state: Shared<'_>,
    visual: Visual,
    filters: Vec<Filter>,
    parameters: Vec<Parameter>,
    values: BTreeMap<String, String>,
) -> Result<RenderedVisual, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::render_dashboard_visual(&engine, &visual, &filters, &parameters, &values)
    })
    .await
}

/// Runs one visual and returns its Vega-Lite spec (built by dv-render).
/// `parameters` are the report's declarations and `values` the user's text per name
/// (`{}` uses every default).
#[tauri::command]
pub async fn render_visual(
    state: Shared<'_>,
    visual: Visual,
    parameters: Vec<Parameter>,
    values: BTreeMap<String, String>,
) -> Result<RenderedVisual, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::render_visual(&engine, &visual, &parameters, &values)
    })
    .await
}

/// Writes every visual of `report` in `format` (html, png, pdf, xlsx, csv) into `dir`.
/// The report's own `parameters` are bound with `values`, as in a preview.
#[tauri::command]
pub async fn export_report(
    state: Shared<'_>,
    report: Report,
    format: String,
    dir: String,
    values: BTreeMap<String, String>,
) -> Result<ExportSummary, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        // `twb-live`, `pbit-live`, `pbip-live`: keep database sources connected.
        let (format, live) = match format.strip_suffix("-live") {
            Some(base) => (base, true),
            None => (format.as_str(), false),
        };
        let format = ExportFormat::parse(format)?;
        let engine = state.lock_engine()?;
        service::export_report_with(&engine, &report, format, Path::new(&dir), &values, live)
    })
    .await
}

/// Checks one calculated field of `dataset` without touching the open report.
/// `report` must hold the field as the user has it (including unsaved edits), and
/// `report_path` (the `.dvz` file, or null when unsaved) sets the base for relative
/// source paths. Returns `null` when the field is valid; otherwise an `invalid`
/// error whose message names the field.
#[tauri::command]
pub async fn validate_calculated_field(
    report: Report,
    report_path: Option<String>,
    dataset: String,
    field: String,
) -> Result<(), ApiError> {
    blocking(move || {
        let base = report_path
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        service::validate_calculated_field(&report, &base, &dataset, &field)
    })
    .await
}

/// Re-registers a dataset (with its current calculated fields) in the open engine,
/// so previews and charts see the edits before the report is saved. Returns the
/// dataset's refreshed columns.
#[tauri::command]
pub async fn register_calculated_fields(
    state: Shared<'_>,
    dataset: Dataset,
) -> Result<Vec<ColumnView>, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::register_dataset_fields(&engine, &dataset)
    })
    .await
}

/// Interrupts the query that is running, if any. Does not wait for the engine.
#[tauri::command]
pub fn cancel_query(state: Shared<'_>) -> Result<(), ApiError> {
    state.cancel()
}

/// Reads a web source and adds it, with a dataset over it, to the open report.
#[tauri::command]
pub async fn add_web_source(
    state: Shared<'_>,
    existing_names: Vec<String>,
    source: Source,
) -> Result<AddedDataset, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::add_web_source(&engine, &existing_names, source)
    })
    .await
}

/// Connects to a Postgres or MySQL/MariaDB database and lists its tables, for Add → Database.
#[tauri::command]
pub async fn connect_database(
    state: Shared<'_>,
    existing_names: Vec<String>,
    kind: DbKind,
    name: String,
) -> Result<ConnectedDatabase, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        let connected = service::connect_database(&engine, &existing_names, kind, &name)?;
        if let dv_core::SourceKind::Database { connection, .. } = &connected.source.kind {
            crate::credentials::remember_connection(connection);
        }
        Ok(connected)
    })
    .await
}

/// The saved database connections, for Add → Database to offer.
#[tauri::command]
pub async fn database_connections() -> Result<Vec<crate::credentials::SavedConnection>, ApiError> {
    blocking(|| Ok(crate::credentials::database_connections())).await
}

/// Adds a dataset over each chosen table of a database that `connect_database` connected.
#[tauri::command]
pub async fn add_database_tables(
    state: Shared<'_>,
    existing_names: Vec<String>,
    source: Source,
    tables: Vec<String>,
) -> Result<Vec<AddedDataset>, ApiError> {
    let state = state.inner().clone();
    blocking(move || {
        let engine = state.lock_engine()?;
        service::add_database_tables(&engine, &existing_names, &source, &tables)
    })
    .await
}

/// Keeps a connection's secret (a password, token, key or connection string) in the keychain.
#[tauri::command]
pub async fn save_credential(connection: String, secret: String) -> Result<(), ApiError> {
    blocking(move || crate::credentials::save_secret(&connection, &secret)).await
}

/// Forgets a connection's secret and Microsoft sign-in.
#[tauri::command]
pub async fn forget_credential(connection: String) -> Result<(), ApiError> {
    blocking(move || crate::credentials::forget(&connection)).await
}

/// Starts a Microsoft sign-in: returns the code to enter at Microsoft's sign-in page.
#[tauri::command]
pub async fn start_microsoft_sign_in(
    connection: String,
    client_id: String,
    tenant: String,
    scope: Option<String>,
) -> Result<crate::credentials::SignInCode, ApiError> {
    blocking(move || {
        crate::credentials::start_sign_in(dv_engine::web::TokenRequest {
            connection,
            client_id,
            tenant,
            scope: scope.unwrap_or_else(|| dv_core::web::GRAPH_SCOPE.to_string()),
        })
    })
    .await
}

/// Waits for the person to finish signing in.
#[tauri::command]
pub async fn finish_microsoft_sign_in(connection: String) -> Result<(), ApiError> {
    blocking(move || crate::credentials::finish_sign_in(&connection)).await
}

/// Stops waiting for a sign-in.
#[tauri::command]
pub fn cancel_microsoft_sign_in(connection: String) {
    crate::credentials::cancel_sign_in(&connection);
}
