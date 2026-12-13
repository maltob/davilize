//! Query engine for Davilize, backed by bundled DuckDB.
//!
//! Sources and datasets are registered as DuckDB views, queries return Arrow
//! `RecordBatch`es, and visual specs are compiled to SQL by [`sql::compile_visual`].

mod arrow_ipc;
mod calc;
#[cfg(test)]
mod calc_tests;
mod database;
mod error;
#[cfg(test)]
mod join_tests;
#[cfg(test)]
mod query_tests;
pub mod sql;
pub mod web;
#[cfg(test)]
mod web_tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use duckdb::Connection;
use duckdb::arrow::array::Array;
use duckdb::arrow::record_batch::RecordBatch;
use duckdb::arrow::util::display::array_value_to_string;
use duckdb::vtab::arrow::ArrowVTab;
use dv_core::{
    Dataset, DbKind, FileFormat, ParamType, ParamValues, Parameter, Report, Source, SourceKind,
    Visual,
};

pub use database::{connection_env_var, resolve_connection, set_secret_store};
pub use error::EngineError;
pub use sql::{compile_visual, compile_visual_with};

/// Column metadata as reported by DuckDB's `DESCRIBE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    /// True for columns added by a dataset's calculated fields.
    pub calculated: bool,
}

/// Output formats supported by [`Engine::export`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Csv,
    Parquet,
}

impl OutputFormat {
    pub fn extension(self) -> &'static str {
        match self {
            OutputFormat::Csv => "csv",
            OutputFormat::Parquet => "parquet",
        }
    }
}

/// An in-process DuckDB session with registered sources and datasets.
pub struct Engine {
    conn: Connection,
    /// DuckDB extensions already loaded in this session.
    extensions: RefCell<HashSet<&'static str>>,
    /// Names of database sources, which expose several tables and cannot be selected directly.
    database_sources: RefCell<HashSet<String>>,
    /// Per dataset: the lowercase names of its calculated fields.
    calculated: RefCell<HashMap<String, HashSet<String>>>,
    /// Datasets with a current full-text search index (see [`Engine::search`]).
    search_indexes: RefCell<HashSet<String>>,
}

/// Held while loading or installing a DuckDB extension; see [`load_or_install`].
pub(crate) static EXTENSION_INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Loads a DuckDB extension, installing it first if it is missing. LOAD comes first, so an
/// installed extension works offline. The whole step holds [`EXTENSION_INSTALL`]: LOAD also
/// auto-installs a missing extension, and two connections installing at once race on the same
/// file in ~/.duckdb. On Windows the file also cannot be replaced while another connection has
/// it loaded, so the losing rename fails with "Access is denied".
///
/// Every load of the SQLite extension should go through here: on Linux it needs
/// [`bind_sqlite_to_itself`] first.
pub fn load_or_install(conn: &Connection, name: &str) -> duckdb::Result<()> {
    let _one_at_a_time = EXTENSION_INSTALL.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(target_os = "linux")]
    if name == "sqlite" {
        bind_sqlite_to_itself(conn)?;
    }
    conn.execute_batch(&format!("LOAD {name}"))
        .or_else(|_| conn.execute_batch(&format!("INSTALL {name}; LOAD {name};")))
}

/// Makes the SQLite extension call its own copy of SQLite, by opening it with `RTLD_DEEPBIND`
/// before DuckDB opens it. DuckDB's own open then reuses the library that is already there.
///
/// The extension exports its SQLite functions, so by default Linux resolves them to the first
/// copy in the process. The desktop app has others (WebKit loads the system's, and the Power BI
/// reader links one). A database opened by one version and closed by another crashes.
#[cfg(target_os = "linux")]
fn bind_sqlite_to_itself(conn: &Connection) -> duckdb::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    static BOUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if BOUND.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    let path = match installed_extension(conn, "sqlite")? {
        Some(path) => path,
        None => {
            conn.execute_batch("INSTALL sqlite")?;
            match installed_extension(conn, "sqlite")? {
                Some(path) => path,
                // DuckDB's LOAD reports what is wrong.
                None => return Ok(()),
            }
        }
    };
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return Ok(());
    };
    // SAFETY: `path` is a valid C string naming the library DuckDB is about to open itself. The
    // handle is never closed, so the library stays loaded. On failure LOAD reports the error.
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_DEEPBIND) };
    BOUND.store(!handle.is_null(), std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// The file of an installed extension, by its name or an alias such as `sqlite`.
#[cfg(any(target_os = "linux", test))]
fn installed_extension(
    conn: &Connection,
    name: &str,
) -> duckdb::Result<Option<std::path::PathBuf>> {
    let mut stmt = conn.prepare(
        "SELECT install_path FROM duckdb_extensions() \
         WHERE installed AND (extension_name = ? OR list_contains(aliases, ?))",
    )?;
    let mut rows = stmt.query([name, name])?;
    let path: Option<String> = match rows.next()? {
        Some(row) => row.get(0)?,
        None => None,
    };
    Ok(path
        .map(Into::into)
        .filter(|p: &std::path::PathBuf| p.is_file()))
}

impl Engine {
    /// Opens a new in-memory engine.
    pub fn new() -> Result<Self, EngineError> {
        let conn = Connection::open_in_memory()?;
        // Makes `arrow(?)` available for querying in-memory Arrow batches.
        conn.register_table_function::<ArrowVTab>("arrow")?;
        let engine = Self {
            conn,
            extensions: RefCell::new(HashSet::new()),
            database_sources: RefCell::new(HashSet::new()),
            calculated: RefCell::new(HashMap::new()),
            search_indexes: RefCell::new(HashSet::new()),
        };
        engine.load_time_zones();
        Ok(engine)
    }

    /// Registers every source and dataset of `report`. Relative file paths
    /// are resolved against `base_dir` (normally the report's directory).
    pub fn register_report(&self, report: &Report, base_dir: &Path) -> Result<(), EngineError> {
        for source in &report.sources {
            self.register_source(source, base_dir)?;
        }
        for dataset in &report.datasets {
            self.register_dataset(dataset)?;
        }
        Ok(())
    }

    /// Registers a source. A file source becomes a view named after the source.
    /// A database source resolves its connection reference from the environment
    /// (see [`resolve_connection`]) and exposes its tables as views in a schema
    /// named after the source, e.g. `"warehouse"."orders"`.
    pub fn register_source(&self, source: &Source, base_dir: &Path) -> Result<(), EngineError> {
        match &source.kind {
            SourceKind::File { path, format } if dv_core::remote_url(path).is_some() => {
                let url = dv_core::remote_url(path).unwrap_or_default();
                if !dv_core::REMOTE_FORMATS.contains(format) {
                    return Err(EngineError::Unsupported(format!(
                        "source '{}': only Parquet, CSV and JSON files can be read from a URL",
                        source.name
                    )));
                }
                // httpfs reads Parquet in byte ranges, so a query downloads only what it needs.
                self.load_extension("httpfs")?;
                let reader = reader_function(*format)?;
                self.conn.execute_batch(&format!(
                    "CREATE OR REPLACE VIEW {} AS SELECT * FROM {reader}({})",
                    sql::quote_ident(&source.name),
                    sql::quote_literal(url),
                ))?;
                if *format == FileFormat::Csv {
                    self.refine_csv_types(&source.name, reader, Path::new(url))?;
                }
                Ok(())
            }
            SourceKind::File { path, format } => {
                let full = if path.is_absolute() {
                    path.clone()
                } else {
                    base_dir.join(path)
                };
                if !full.exists() {
                    return Err(EngineError::Io {
                        path: full.clone(),
                        source: std::io::Error::new(std::io::ErrorKind::NotFound, "file not found"),
                    });
                }
                if *format == FileFormat::Arrow {
                    return self.register_arrow_file(&source.name, &full);
                }
                let reader = reader_function(*format)?;
                if let Some(extension) = reader_extension(*format) {
                    self.load_extension(extension)?;
                }
                let sql = format!(
                    "CREATE OR REPLACE VIEW {} AS SELECT {} FROM {reader}({})",
                    sql::quote_ident(&source.name),
                    dv_sql::geo::select_list(*format),
                    sql::quote_literal(&full.to_string_lossy()),
                );
                self.conn.execute_batch(&sql)?;
                if *format == FileFormat::Csv {
                    self.refine_csv_types(&source.name, reader, &full)?;
                }
                Ok(())
            }
            SourceKind::Database { kind, connection } => {
                let target = resolve_connection(connection)?;
                self.register_database(&source.name, *kind, &target)
            }
            SourceKind::Web {
                url,
                format,
                rows,
                auth,
                connection,
                paging,
                max_pages,
            } => {
                let fetched = web::fetch(&web::WebSource {
                    name: &source.name,
                    url,
                    format: *format,
                    rows: rows.as_deref(),
                    auth,
                    connection: connection.as_deref().unwrap_or(&source.name),
                    paging: paging.as_ref(),
                    max_pages: max_pages.unwrap_or(dv_core::web::DEFAULT_MAX_PAGES),
                })?;
                self.register_fetched(&source.name, fetched)
            }
        }
    }

    /// Loads a web source's rows into a table and exposes it as the view `name`. The rows go
    /// through a temporary file, removed straight after, so DuckDB infers their types as it
    /// does for files.
    pub fn register_fetched(&self, name: &str, fetched: web::Fetched) -> Result<(), EngineError> {
        let (text, reader) = match fetched {
            web::Fetched::Json(rows) => {
                if rows.is_empty() {
                    return Err(EngineError::Web {
                        source_name: name.to_string(),
                        reason: "the response has no rows".into(),
                    });
                }
                let mut text = String::new();
                for row in &rows {
                    let row = if row.is_object() {
                        row.clone()
                    } else {
                        serde_json::json!({ "value": row })
                    };
                    text.push_str(&row.to_string());
                    text.push('\n');
                }
                (text, "read_json_auto({}, format = 'newline_delimited')")
            }
            web::Fetched::Csv(text) => (text, "read_csv_auto({}, header = true)"),
        };
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("davilize-web-{}-{n}.tmp", std::process::id()));
        std::fs::write(&path, text).map_err(|e| EngineError::Io {
            path: path.clone(),
            source: e,
        })?;
        let table = sql::quote_ident(&format!("dv_web_{name}"));
        let read = reader.replace("{}", &sql::quote_literal(&path.to_string_lossy()));
        let result = self.conn.execute_batch(&format!(
            "CREATE OR REPLACE TABLE {table} AS SELECT * FROM {read}; \
             CREATE OR REPLACE VIEW {} AS SELECT * FROM {table}",
            sql::quote_ident(name)
        ));
        let _ = std::fs::remove_file(&path);
        result?;
        Ok(())
    }

    /// Reads text columns of a CSV source as numbers or dates when their first rows say so
    /// (see [`dv_sql::infer`]): "$1,234.50", "12%", "n/a" among numbers, "Jan 5, 2025".
    /// DuckDB's own detection has already typed everything else.
    fn refine_csv_types(&self, view: &str, reader: &str, path: &Path) -> Result<(), EngineError> {
        let text: Vec<String> = self
            .schema(view)?
            .into_iter()
            .filter(|c| c.data_type == "VARCHAR")
            .map(|c| c.name)
            .collect();
        if text.is_empty() {
            return Ok(());
        }
        let select = text
            .iter()
            .map(|c| sql::quote_ident(c))
            .collect::<Vec<_>>()
            .join(", ");
        let batches = self.query(&format!(
            "SELECT {select} FROM {} LIMIT {}",
            sql::quote_ident(view),
            dv_sql::infer::SAMPLE_ROWS
        ))?;
        let mut samples: Vec<(String, Vec<Option<String>>)> =
            text.iter().map(|c| (c.clone(), Vec::new())).collect();
        for batch in &batches {
            for (index, (_, values)) in samples.iter_mut().enumerate() {
                let array = batch.column(index);
                for row in 0..batch.num_rows() {
                    values.push(if array.is_null(row) {
                        None
                    } else {
                        Some(
                            array_value_to_string(array, row)
                                .map_err(|e| EngineError::Unsupported(e.to_string()))?,
                        )
                    });
                }
            }
        }
        let proposed = dv_sql::infer::refine_columns(&samples);
        // The sample only proposes; a column is converted only if all of it reads.
        let conversions = match dv_sql::infer::verification_sql(&sql::quote_ident(view), &proposed)
        {
            None => proposed,
            Some(check) => {
                let mut failures = Vec::new();
                for batch in self.query(&check)? {
                    for index in 0..batch.num_columns() {
                        let text = array_value_to_string(batch.column(index), 0)
                            .map_err(|e| EngineError::Unsupported(e.to_string()))?;
                        failures.push(text.parse::<i64>().unwrap_or(1));
                    }
                }
                dv_sql::infer::keep_readable(proposed, &failures)
            }
        };
        let Some(replace) = dv_sql::infer::replace_clause(&conversions) else {
            return Ok(());
        };
        self.conn.execute_batch(&format!(
            "CREATE OR REPLACE VIEW {} AS SELECT {replace} FROM {reader}({})",
            sql::quote_ident(view),
            sql::quote_literal(&path.to_string_lossy()),
        ))?;
        Ok(())
    }

    /// Attaches a database read-only and exposes its tables as views in a schema
    /// named `source`. `target` is the SQLite file path or the Postgres connection
    /// string. [`Engine::register_source`] takes it from the environment; callers
    /// that already hold the target can call this directly.
    pub fn register_database(
        &self,
        source: &str,
        kind: DbKind,
        target: &str,
    ) -> Result<(), EngineError> {
        let (extension, attach_type) = match kind {
            DbKind::Sqlite => ("sqlite", "sqlite"),
            DbKind::Postgres => ("postgres", "postgres"),
            DbKind::Mysql => ("mysql", "mysql"),
        };
        self.load_extension(extension)?;

        let catalog = format!("dv_db_{source}");
        let alias = sql::quote_ident(&catalog);
        let schema = sql::quote_ident(source);
        self.conn
            .execute_batch(&format!("DETACH DATABASE IF EXISTS {alias}"))?;
        let attach = format!(
            "ATTACH {} AS {alias} (TYPE {attach_type}, READ_ONLY)",
            sql::quote_literal(target)
        );
        self.conn
            .execute_batch(&attach)
            .map_err(|e| EngineError::Attach {
                source_name: source.to_string(),
                reason: database::redact(&e.to_string(), target),
            })?;

        // SQLite opens its file lazily, so a missing file can fail here rather than in ATTACH.
        let tables = database::list_tables(&self.conn, &catalog).map_err(|e| match e {
            EngineError::Duckdb(err) => EngineError::Attach {
                source_name: source.to_string(),
                reason: database::redact(&err.to_string(), target),
            },
            other => other,
        })?;
        self.conn
            .execute_batch(&format!("CREATE SCHEMA IF NOT EXISTS {schema}"))?;
        let mut views = HashSet::new();
        for (table_schema, table) in &tables {
            // The bare table name is used unless another schema has a table of the same name.
            let clashes = tables.iter().filter(|(_, t)| t == table).count() > 1;
            let view = if clashes {
                format!("{table_schema}_{table}")
            } else {
                table.clone()
            };
            if !views.insert(view.clone()) {
                return Err(EngineError::InvalidSpec(format!(
                    "database source '{source}' has tables that map to the same view name '{view}'"
                )));
            }
            self.conn.execute_batch(&format!(
                "CREATE OR REPLACE VIEW {schema}.{} AS SELECT * FROM {alias}.{}.{}",
                sql::quote_ident(&view),
                sql::quote_ident(table_schema),
                sql::quote_ident(table)
            ))?;
        }
        self.database_sources
            .borrow_mut()
            .insert(source.to_string());
        Ok(())
    }

    /// The tables a registered database source exposes, as the view names in its schema
    /// (`"source"."table"`), sorted.
    pub fn database_tables(&self, source: &str) -> Result<Vec<String>, EngineError> {
        let mut stmt = self.conn.prepare(
            "SELECT table_name FROM information_schema.tables \
             WHERE table_catalog = current_database() AND table_schema = ? \
             ORDER BY table_name",
        )?;
        let rows = stmt.query_map([source], |row| row.get::<_, String>(0))?;
        let mut tables = Vec::new();
        for row in rows {
            tables.push(row?);
        }
        Ok(tables)
    }

    /// Checks a dataset's own SQL before it runs: one SELECT over the report's relations
    /// and allowed functions only (see [`dv_sql::query`]). A shared report must not be
    /// able to write or read files, attach databases or change settings.
    fn check_dataset_sql(&self, dataset: &str, sql: &str) -> Result<(), EngineError> {
        dv_sql::query::precheck(dataset, sql)?;
        let text: String = self
            .conn
            .query_row(&dv_sql::query::parse_query(sql), [], |row| row.get(0))?;
        let mut known = dv_sql::query::Known {
            schemas: self
                .database_sources
                .borrow()
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            ..Default::default()
        };
        let mut stmt = self.conn.prepare(
            "SELECT table_name FROM information_schema.tables              WHERE table_catalog = current_database() AND table_schema = 'main'",
        )?;
        let names = stmt.query_map([], |row| row.get::<_, String>(0))?;
        for name in names {
            known.relations.insert(name?.to_ascii_lowercase());
        }
        Ok(dv_sql::query::verify(dataset, &text, &known)?)
    }

    /// Loads ICU, for time zones (`timezone()`, `TIMESTAMPTZ`), and fixes the session time
    /// zone to UTC so a report gives the same result on every computer and in the browser.
    /// Best effort: without ICU (offline before its first install), everything else works and
    /// `TIMESTAMPTZ` values are shown in UTC anyway.
    fn load_time_zones(&self) {
        if self.load_extension("icu").is_ok() {
            let _ = self.conn.execute_batch("SET TimeZone = 'UTC'");
        }
    }

    /// Loads one of the fixed DuckDB extensions, installing it on first use.
    /// Loads and installs are serialised across the process; see [`load_or_install`].
    fn load_extension(&self, name: &'static str) -> Result<(), EngineError> {
        if self.extensions.borrow().contains(name) {
            return Ok(());
        }
        load_or_install(&self.conn, name).map_err(|e| EngineError::Extension {
            name: name.to_string(),
            reason: e.to_string(),
        })?;
        self.extensions.borrow_mut().insert(name);
        Ok(())
    }

    /// Creates a view named after `dataset`: its SQL, or `SELECT *` from its source,
    /// or its source joined to other relations (see [`Engine::join_base`]), plus its
    /// calculated fields.
    ///
    /// Calculated fields are layered in declaration order: field N is computed over
    /// the base relation and fields 1 to N-1, so a field may use earlier ones but not
    /// later ones. Each expression is checked against the allowlist in [`calc`]; a
    /// field may not reuse the name of a column.
    pub fn register_dataset(&self, dataset: &Dataset) -> Result<(), EngineError> {
        // Any dataset may read this one: indexes built before are stale.
        self.search_indexes.borrow_mut().clear();
        dataset
            .validate_calculated_fields()
            .map_err(|e| EngineError::InvalidSpec(e.to_string()))?;
        dataset
            .validate_joins()
            .map_err(|e| EngineError::InvalidSpec(e.to_string()))?;
        if dataset.needs_inet() {
            self.load_extension("inet")?;
        }
        let base = if !dataset.joins.is_empty() {
            self.join_base(dataset)?
        } else {
            match &dataset.sql {
                Some(sql) => {
                    self.check_dataset_sql(&dataset.name, sql)?;
                    sql.clone()
                }
                None if self.database_sources.borrow().contains(&dataset.source) => {
                    return Err(EngineError::InvalidSpec(format!(
                        "dataset '{}' needs an sql query: database source '{}' exposes several tables",
                        dataset.name, dataset.source
                    )));
                }
                None => format!("SELECT * FROM {}", sql::quote_ident(&dataset.source)),
            }
        };
        let body = if dataset.calculated_fields.is_empty() {
            base
        } else {
            self.with_calculated_fields(dataset, &base)?
        };
        let sql = format!(
            "CREATE OR REPLACE VIEW {} AS {body}",
            sql::quote_ident(&dataset.name)
        );
        self.conn.execute_batch(&sql)?;

        let names = dataset
            .calculated_fields
            .iter()
            .map(|f| f.name.to_ascii_lowercase())
            .collect();
        self.calculated
            .borrow_mut()
            .insert(dataset.name.clone(), names);
        Ok(())
    }

    /// Builds the SELECT for a dataset with joins. The source is the left side; each
    /// join in order combines the result so far (`"l"`) with its `with` relation (`"r"`).
    ///
    /// Left columns keep their names. A right column whose name (case-insensitive)
    /// collides with an existing output column is renamed `<with>_<column>`, then
    /// `<with>_<column>_2`, `_3`, and so on. Join keys are matched to real columns
    /// case-insensitively before any SQL is built.
    fn join_base(&self, dataset: &Dataset) -> Result<String, EngineError> {
        let columns_of = |relation: &str| {
            self.reject_database_relation(dataset, relation)
                .map_err(|e| match e {
                    EngineError::InvalidSpec(message) => dv_sql::SqlError::InvalidSpec(message),
                    other => dv_sql::SqlError::InvalidSpec(other.to_string()),
                })?;
            Ok(self
                .column_names(&format!("SELECT * FROM {}", sql::quote_ident(relation)))
                .ok())
        };
        Ok(dv_sql::join_select(dataset, &columns_of)?)
    }

    /// Database sources expose several tables under a schema, so they are not one
    /// relation that a join can read.
    fn reject_database_relation(
        &self,
        dataset: &Dataset,
        relation: &str,
    ) -> Result<(), EngineError> {
        if self.database_sources.borrow().contains(relation) {
            return Err(EngineError::InvalidSpec(format!(
                "dataset '{}' cannot use database source '{relation}' in a join: it exposes several tables; join a dataset with an sql query instead",
                dataset.name
            )));
        }
        Ok(())
    }

    /// Checks an expression against the calculated-field allowlist without needing
    /// any data: used to vet formulas translated from other tools.
    pub fn check_calculated_expression(
        &self,
        field: &str,
        expression: &str,
    ) -> Result<(), EngineError> {
        calc::check(&self.conn, field, expression)
    }

    /// Wraps `base` in one `SELECT *, (expr) AS "name"` layer per calculated field.
    /// Each layer is described by DuckDB, which reports bad references per field.
    fn with_calculated_fields(&self, dataset: &Dataset, base: &str) -> Result<String, EngineError> {
        let mut taken: HashSet<String> = self
            .column_names(base)?
            .into_iter()
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let mut body = base.to_string();
        for field in &dataset.calculated_fields {
            let key = field.name.to_ascii_lowercase();
            if taken.contains(&key) {
                return Err(EngineError::InvalidSpec(format!(
                    "calculated field '{}' has the same name as a column of dataset '{}'",
                    field.name, dataset.name
                )));
            }
            calc::check(&self.conn, &field.name, &field.expression)?;
            let layer = format!(
                "SELECT *, ({}) AS {} FROM ({body})",
                field.expression,
                sql::quote_ident(&field.name)
            );
            self.column_names(&layer).map_err(|e| {
                EngineError::InvalidSpec(format!(
                    "calculated field '{}' cannot be evaluated on dataset '{}': {}",
                    field.name,
                    dataset.name,
                    dv_sql::calc::friendly_reason(&e.to_string())
                ))
            })?;
            taken.insert(key);
            body = layer;
        }
        Ok(body)
    }

    /// The column names of a query, as DuckDB describes it (no rows are read).
    fn column_names(&self, select: &str) -> Result<Vec<String>, EngineError> {
        let batches = self.query(&format!("DESCRIBE {select}"))?;
        let mut names = Vec::new();
        for batch in &batches {
            for row in 0..batch.num_rows() {
                names.push(cell(batch, "column_name", row)?);
            }
        }
        Ok(names)
    }

    /// Defines a zero-argument macro `"param_<name>"()` for each parameter that has a
    /// value in `values`, so SQL run against a report can use the bound value. The
    /// value is rendered by the same typed-literal path as filter values.
    pub fn define_parameter_macros(
        &self,
        parameters: &[Parameter],
        values: &ParamValues,
    ) -> Result<(), EngineError> {
        for parameter in parameters {
            let Some(value) = values.get(&parameter.name) else {
                continue;
            };
            let literal = sql::literal(value)?;
            let body = if parameter.param_type() == ParamType::Date {
                format!("CAST({literal} AS DATE)")
            } else {
                literal
            };
            self.conn.execute_batch(&format!(
                "CREATE OR REPLACE MACRO {}() AS {body}",
                sql::quote_ident(&format!("param_{}", parameter.name))
            ))?;
        }
        Ok(())
    }

    /// Registers a bare file as a view named `name`, inferring the format from its extension.
    pub fn register_file(&self, name: &str, path: &Path) -> Result<FileFormat, EngineError> {
        let format = infer_format(path)?;
        let source = Source {
            name: name.to_string(),
            kind: SourceKind::File {
                path: PathBuf::from(path),
                format,
            },
        };
        self.register_source(&source, Path::new(""))?;
        Ok(format)
    }

    /// Returns the columns of a registered relation.
    pub fn schema(&self, relation: &str) -> Result<Vec<ColumnInfo>, EngineError> {
        let batches = self.query(&format!("DESCRIBE {}", sql::quote_ident(relation)))?;
        let calculated = self
            .calculated
            .borrow()
            .get(relation)
            .cloned()
            .unwrap_or_default();
        let mut columns = Vec::new();
        for batch in &batches {
            for row in 0..batch.num_rows() {
                let name = cell(batch, "column_name", row)?;
                columns.push(ColumnInfo {
                    calculated: calculated.contains(&name.to_ascii_lowercase()),
                    name,
                    data_type: cell(batch, "column_type", row)?,
                    nullable: cell(batch, "null", row)? == "YES",
                });
            }
        }
        Ok(columns)
    }

    /// The rows of `dataset` whose text columns match `query`, best first (BM25, English
    /// stemming), at most `limit`, with a `score` column. The index is built on first use
    /// and rebuilt after the dataset is registered again.
    pub fn search(
        &self,
        dataset: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<RecordBatch>, EngineError> {
        self.load_extension("fts")?;
        if !self.search_indexes.borrow().contains(dataset) {
            let text: Vec<String> = self
                .schema(dataset)?
                .into_iter()
                .filter(|c| dv_sql::search::is_text_type(&c.data_type))
                .map(|c| c.name)
                .collect();
            if text.is_empty() {
                return Err(EngineError::InvalidSpec(format!(
                    "dataset '{dataset}' has no text columns to search"
                )));
            }
            for statement in dv_sql::search::index_sql(dataset, &text) {
                self.conn.execute_batch(&statement)?;
            }
            self.search_indexes.borrow_mut().insert(dataset.to_string());
        }
        self.query(&dv_sql::search::query_sql(dataset, query, limit))
    }

    /// The most common values of a column that contain `text`, with their number of rows.
    pub fn column_values(
        &self,
        dataset: &str,
        column: &str,
        text: &str,
        limit: u32,
    ) -> Result<Vec<RecordBatch>, EngineError> {
        self.query(&dv_sql::search::values_sql(dataset, column, text, limit))
    }

    /// Runs DuckDB's `SUMMARIZE` over a relation (per-column statistics).
    pub fn profile(&self, relation: &str) -> Result<Vec<RecordBatch>, EngineError> {
        self.query(&format!("SUMMARIZE {}", sql::quote_ident(relation)))
    }

    /// Writes the rows of `relation` to a CSV file at `path`, with a header row, leaving out
    /// the columns in `exclude`.
    pub fn write_csv(
        &self,
        relation: &str,
        exclude: &[String],
        path: &Path,
    ) -> Result<(), EngineError> {
        let select = if exclude.is_empty() {
            "*".to_string()
        } else {
            let names: Vec<String> = exclude.iter().map(|c| sql::quote_ident(c)).collect();
            format!("* EXCLUDE ({})", names.join(", "))
        };
        self.conn.execute_batch(&format!(
            "COPY (SELECT {select} FROM {}) TO {} (HEADER, DELIMITER ',')",
            sql::quote_ident(relation),
            sql::quote_literal(&path.to_string_lossy())
        ))?;
        Ok(())
    }

    /// Every value of `column` in `relation` as text, in row order; NULL is empty.
    pub fn column_text(&self, relation: &str, column: &str) -> Result<Vec<String>, EngineError> {
        let sql = format!(
            "SELECT CAST({} AS VARCHAR) FROM {}",
            sql::quote_ident(column),
            sql::quote_ident(relation)
        );
        let mut out = Vec::new();
        for batch in self.query(&sql)? {
            let values = batch.column(0);
            for row in 0..batch.num_rows() {
                out.push(if values.is_null(row) {
                    String::new()
                } else {
                    array_value_to_string(values, row).map_err(|e| {
                        EngineError::Unsupported(format!("cannot read {relation}.{column}: {e}"))
                    })?
                });
            }
        }
        Ok(out)
    }

    /// Runs a SQL query and collects the results as Arrow record batches.
    pub fn query(&self, sql: &str) -> Result<Vec<RecordBatch>, EngineError> {
        let mut stmt = self.conn.prepare(sql)?;
        let batches: Vec<RecordBatch> = stmt.query_arrow([])?.collect();
        Ok(batches)
    }

    /// Compiles a visual against its dataset's columns. The visual must already have
    /// its parameters bound (see `dv_core::bind_visual`).
    pub fn compile(&self, visual: &Visual) -> Result<String, EngineError> {
        if visual.needs_text_search() {
            self.load_extension("fts")?;
        }
        let columns: Vec<String> = self
            .schema(&visual.dataset)?
            .into_iter()
            .map(|c| c.name)
            .collect();
        compile_visual_with(visual, Some(&columns))
    }

    /// Compiles and runs a visual's query.
    pub fn run_visual(&self, visual: &Visual) -> Result<Vec<RecordBatch>, EngineError> {
        self.query(&self.compile(visual)?)
    }

    /// Handle that interrupts the query currently running on this engine. It can be
    /// used from other threads while [`Engine::query`] holds the engine.
    pub fn interrupt_handle(&self) -> std::sync::Arc<duckdb::InterruptHandle> {
        self.conn.interrupt_handle()
    }

    /// Executes a statement that returns no rows (DDL, COPY, ...). Returns the affected-row count.
    pub fn execute(&self, sql: &str) -> Result<usize, EngineError> {
        Ok(self.conn.execute(sql, [])?)
    }

    /// Writes the result of `sql` to `path`, streaming inside DuckDB. Returns the row count.
    pub fn export(
        &self,
        sql: &str,
        path: &Path,
        format: OutputFormat,
    ) -> Result<usize, EngineError> {
        let options = match format {
            OutputFormat::Csv => "FORMAT CSV, HEADER",
            OutputFormat::Parquet => "FORMAT PARQUET",
        };
        let copy = format!(
            "COPY ({sql}) TO {} ({options})",
            sql::quote_literal(&path.to_string_lossy())
        );
        self.execute(&copy)
    }
}

/// The DuckDB extension a file format's reader comes from, when it is not built in.
fn reader_extension(format: FileFormat) -> Option<&'static str> {
    match format {
        FileFormat::Xlsx => Some("excel"),
        FileFormat::Geo => Some("spatial"),
        FileFormat::Csv | FileFormat::Parquet | FileFormat::Json | FileFormat::Arrow => None,
    }
}

fn reader_function(format: FileFormat) -> Result<&'static str, EngineError> {
    match format {
        FileFormat::Csv => Ok("read_csv_auto"),
        FileFormat::Parquet => Ok("read_parquet"),
        FileFormat::Json => Ok("read_json_auto"),
        FileFormat::Xlsx => Ok("read_xlsx"),
        FileFormat::Geo => Ok("ST_Read"),
        FileFormat::Arrow => Err(EngineError::Unsupported(
            "Arrow IPC files are registered by Engine::register_arrow_file".into(),
        )),
    }
}

/// Infers a file format from its extension (case-insensitive).
pub fn infer_format(path: &Path) -> Result<FileFormat, EngineError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "csv" => Ok(FileFormat::Csv),
        "parquet" | "pq" => Ok(FileFormat::Parquet),
        "json" | "jsonl" | "ndjson" => Ok(FileFormat::Json),
        "arrow" | "feather" | "ipc" => Ok(FileFormat::Arrow),
        "xlsx" => Ok(FileFormat::Xlsx),
        "geojson" | "gpkg" | "shp" | "kml" | "fgb" => Ok(FileFormat::Geo),
        _ => Err(EngineError::Unsupported(format!(
            "cannot infer file format from '{}'",
            path.display()
        ))),
    }
}

/// Renders one cell of a batch as text, by column name.
fn cell(batch: &RecordBatch, column: &str, row: usize) -> Result<String, EngineError> {
    let array = batch
        .column_by_name(column)
        .ok_or_else(|| EngineError::Unsupported(format!("missing column '{column}'")))?;
    if array.is_null(row) {
        return Ok(String::new());
    }
    array_value_to_string(array, row).map_err(|e| EngineError::Unsupported(e.to_string()))
}

#[cfg(test)]
mod tests;
