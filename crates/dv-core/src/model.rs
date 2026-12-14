use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::schedule::{Schedule, check_schedules};

/// Current `.dvz` schema version. Files with any other version are rejected.
pub const REPORT_VERSION: u32 = 1;

/// A `.dvz` report file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub datasets: Vec<Dataset>,
    #[serde(default)]
    pub visuals: Vec<Visual>,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    /// Dashboards lay visuals out on a grid. When present, the HTML page shows
    /// these instead of every visual. Omitted from the JSON when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dashboards: Vec<Dashboard>,
    /// Scheduled refreshes and publishes, run by `davilize schedule`. Omitted from the
    /// JSON when empty. See docs/reports.md ("Schedules").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schedules: Vec<Schedule>,
}

impl Report {
    /// Creates an empty report with the current schema version.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            version: REPORT_VERSION,
            name: name.into(),
            sources: Vec::new(),
            datasets: Vec::new(),
            visuals: Vec::new(),
            parameters: Vec::new(),
            dashboards: Vec::new(),
            schedules: Vec::new(),
        }
    }

    /// Parses and validates a report from JSON text.
    pub fn from_json(text: &str) -> Result<Self, CoreError> {
        let report: Report = serde_json::from_str(text)?;
        report.validate()?;
        Ok(report)
    }

    /// Serializes the report as pretty-printed JSON with a trailing newline.
    pub fn to_json(&self) -> Result<String, CoreError> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }

    /// Loads and validates a report from a `.dvz` file.
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        let text = std::fs::read_to_string(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json(&text)
    }

    /// Validates and writes the report to `path`.
    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        self.validate()?;
        let text = self.to_json()?;
        std::fs::write(path, text).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Checks version, name uniqueness and cross-references between sections.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.version != REPORT_VERSION {
            return Err(CoreError::UnsupportedVersion {
                found: self.version,
                supported: REPORT_VERSION,
            });
        }

        // Sources and datasets are both registered as relations, so they share a namespace.
        let mut relation_names = HashSet::new();
        for source in &self.sources {
            check_name("source", &source.name)?;
            if let SourceKind::Web {
                url,
                format,
                paging,
                connection,
                ..
            } = &source.kind
            {
                crate::web::check_source(&source.name, url, *format, paging.as_ref())
                    .map_err(invalid)?;
                if let Some(c) = connection {
                    check_name("connection", c)?;
                }
            }
            if !relation_names.insert(source.name.as_str()) {
                return Err(invalid(format!("duplicate name '{}'", source.name)));
            }
        }
        for (index, dataset) in self.datasets.iter().enumerate() {
            check_name("dataset", &dataset.name)?;
            if !relation_names.insert(dataset.name.as_str()) {
                return Err(invalid(format!(
                    "dataset '{}' clashes with another source or dataset",
                    dataset.name
                )));
            }
            let earlier = &self.datasets[..index];
            self.check_relation_reference(earlier, &dataset.name, &dataset.source, false)?;
            dataset.validate_joins()?;
            for join in &dataset.joins {
                self.check_relation_reference(earlier, &dataset.name, &join.with, true)?;
            }
        }

        let dataset_names: HashSet<&str> = self.datasets.iter().map(|d| d.name.as_str()).collect();
        let mut visual_ids = HashSet::new();
        for visual in &self.visuals {
            check_name("visual id", &visual.id)?;
            if !visual_ids.insert(visual.id.as_str()) {
                return Err(invalid(format!("duplicate visual id '{}'", visual.id)));
            }
            if !dataset_names.contains(visual.dataset.as_str()) {
                return Err(invalid(format!(
                    "visual '{}' references unknown dataset '{}'",
                    visual.id, visual.dataset
                )));
            }
            for (field, format) in &visual.options.formats {
                format.validate().map_err(|reason| {
                    invalid(format!(
                        "visual '{}', format of '{field}': {reason}",
                        visual.id
                    ))
                })?;
            }
        }

        let mut parameter_names = HashSet::new();
        for parameter in &self.parameters {
            check_name("parameter", &parameter.name)?;
            if !parameter_names.insert(parameter.name.as_str()) {
                return Err(invalid(format!("duplicate parameter '{}'", parameter.name)));
            }
            crate::params::validate_parameter(parameter).map_err(invalid)?;
        }

        for dataset in &self.datasets {
            dataset.validate_calculated_fields()?;
        }

        // Every {"param": ...} reference must name a declared parameter.
        for visual in &self.visuals {
            for filter in &visual.filters {
                for value in &filter.values {
                    if let Some(name) = crate::params::param_ref(value)? {
                        check_declared(&parameter_names, name)?;
                    }
                }
            }
            if let Some(Limit::Param(reference)) = &visual.limit {
                check_declared(&parameter_names, &reference.param)?;
            }
        }

        check_dashboards(&self.dashboards, &visual_ids, &parameter_names)?;
        check_schedules(&self.schedules, &self.parameters)?;
        Ok(())
    }
}

impl Report {
    /// Checks that `reference` (a dataset's `source`, or a join's `with`) names a source
    /// or a dataset defined earlier in the report. `earlier` holds the datasets before `owner`.
    fn check_relation_reference(
        &self,
        earlier: &[Dataset],
        owner: &str,
        reference: &str,
        in_join: bool,
    ) -> Result<(), CoreError> {
        if self.sources.iter().any(|s| s.name == reference)
            || earlier.iter().any(|d| d.name == reference)
        {
            return Ok(());
        }
        let context = if in_join { " in a join" } else { "" };
        if reference == owner {
            return Err(invalid(format!(
                "dataset '{owner}' references itself{context}"
            )));
        }
        if self.datasets.iter().any(|d| d.name == reference) {
            return Err(invalid(format!(
                "dataset '{owner}' references dataset '{reference}'{context}, which is defined later; a dataset may only use sources or earlier datasets"
            )));
        }
        Err(invalid(format!(
            "dataset '{owner}' references unknown source '{reference}'{context}"
        )))
    }
}

fn check_declared(declared: &HashSet<&str>, name: &str) -> Result<(), CoreError> {
    if declared.contains(name) {
        Ok(())
    } else {
        Err(invalid(format!("reference to unknown parameter '{name}'")))
    }
}

/// Checks dashboards: unique ids, grid size, items (a known visual, placed once,
/// inside the grid, not overlapping another item) and shared filters.
fn check_dashboards(
    dashboards: &[Dashboard],
    visual_ids: &HashSet<&str>,
    parameter_names: &HashSet<&str>,
) -> Result<(), CoreError> {
    let mut ids = HashSet::new();
    for dashboard in dashboards {
        check_name("dashboard id", &dashboard.id)?;
        let id = dashboard.id.as_str();
        if !ids.insert(id) {
            return Err(invalid(format!("duplicate dashboard id '{id}'")));
        }
        if !(DASHBOARD_MIN_COLUMNS..=DASHBOARD_MAX_COLUMNS).contains(&dashboard.columns) {
            return Err(invalid(format!(
                "dashboard '{id}': columns must be between {DASHBOARD_MIN_COLUMNS} and {DASHBOARD_MAX_COLUMNS}, got {}",
                dashboard.columns
            )));
        }
        if !(DASHBOARD_MIN_ROW_HEIGHT..=DASHBOARD_MAX_ROW_HEIGHT).contains(&dashboard.row_height) {
            return Err(invalid(format!(
                "dashboard '{id}': row_height must be between {DASHBOARD_MIN_ROW_HEIGHT} and {DASHBOARD_MAX_ROW_HEIGHT} px, got {}",
                dashboard.row_height
            )));
        }

        let mut placed = HashSet::new();
        for item in &dashboard.items {
            let visual = item.visual.as_str();
            if !visual_ids.contains(visual) {
                return Err(invalid(format!(
                    "dashboard '{id}' places unknown visual '{visual}'"
                )));
            }
            if !placed.insert(visual) {
                return Err(invalid(format!(
                    "dashboard '{id}' places visual '{visual}' more than once"
                )));
            }
            if item.w == 0 || item.h == 0 {
                return Err(invalid(format!(
                    "dashboard '{id}': visual '{visual}' needs a width and a height of at least 1"
                )));
            }
            let right = u64::from(item.x) + u64::from(item.w);
            if right > u64::from(dashboard.columns) {
                return Err(invalid(format!(
                    "dashboard '{id}': visual '{visual}' ends at column {right}, past the {} columns",
                    dashboard.columns
                )));
            }
        }
        for (index, a) in dashboard.items.iter().enumerate() {
            for b in &dashboard.items[index + 1..] {
                if overlaps(a, b) {
                    return Err(invalid(format!(
                        "dashboard '{id}': visuals '{}' and '{}' overlap",
                        a.visual, b.visual
                    )));
                }
            }
        }

        for filter in &dashboard.filters {
            if filter.scope == FilterScope::Aggregate {
                return Err(invalid(format!(
                    "dashboard '{id}': filter on '{}' uses scope 'aggregate'; dashboard filters apply to rows only",
                    filter.field
                )));
            }
            crate::dashboard::check_filter_shape(filter)
                .map_err(|e| invalid(format!("dashboard '{id}': {e}")))?;
            for value in &filter.values {
                if let Some(name) = crate::params::param_ref(value)? {
                    check_declared(parameter_names, name)?;
                }
            }
        }
    }
    Ok(())
}

/// True when two items share at least one grid cell.
fn overlaps(a: &DashboardItem, b: &DashboardItem) -> bool {
    let (ax, ay) = (u64::from(a.x), u64::from(a.y));
    let (bx, by) = (u64::from(b.x), u64::from(b.y));
    ax < bx + u64::from(b.w)
        && bx < ax + u64::from(a.w)
        && ay < by + u64::from(b.h)
        && by < ay + u64::from(a.h)
}

pub(crate) fn invalid(message: String) -> CoreError {
    CoreError::Invalid(message)
}

/// Names must be non-empty and made of letters, digits, `_` or `-`.
pub(crate) fn check_name(kind: &str, name: &str) -> Result<(), CoreError> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "{kind} name '{name}' must be non-empty and use only letters, digits, '_' or '-'"
        )))
    }
}

/// A named data source. Connection details never live in the report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub name: String,
    #[serde(flatten)]
    pub kind: SourceKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceKind {
    /// A file on disk. Relative paths are resolved against the report's directory.
    File { path: PathBuf, format: FileFormat },
    /// A database reached through a connection reference name (resolved outside the report).
    Database { kind: DbKind, connection: String },
    /// A URL that returns JSON or CSV, read when the report opens. Secrets come from the
    /// connection reference `connection` (the source's name when omitted).
    Web {
        url: String,
        #[serde(default, skip_serializing_if = "is_default")]
        format: crate::web::WebFormat,
        /// For JSON: the dot-separated path to the array of rows (see [`crate::web::page_rows`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<String>,
        #[serde(default, skip_serializing_if = "is_default")]
        auth: crate::web::WebAuth,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connection: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        paging: Option<crate::web::Paging>,
        /// The most pages read (default [`crate::web::DEFAULT_MAX_PAGES`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_pages: Option<u32>,
    },
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Formats a file source may read from a URL (DuckDB reads Parquet in byte ranges, so only
/// the parts a query needs are downloaded).
pub const REMOTE_FORMATS: [FileFormat; 3] =
    [FileFormat::Parquet, FileFormat::Csv, FileFormat::Json];

/// A file source's path when it is a URL (`http://`, `https://` or `s3://`) rather than a file
/// on disk.
pub fn remote_url(path: &std::path::Path) -> Option<&str> {
    let text = path.to_str()?;
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("s3://"))
        .then_some(text)
}

impl Source {
    /// The connection reference that holds a source's secret: a database's `connection`, or
    /// a signed-in web source's `connection` (its own name by default). `None` when it needs
    /// no secret.
    pub fn secret_reference(&self) -> Option<&str> {
        match &self.kind {
            SourceKind::File { .. } => None,
            SourceKind::Database { connection, .. } => Some(connection),
            SourceKind::Web {
                auth, connection, ..
            } => auth
                .needs_secret()
                .then(|| connection.as_deref().unwrap_or(&self.name)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileFormat {
    Csv,
    Parquet,
    Arrow,
    Json,
    /// An Excel workbook (`.xlsx`): the first sheet, with a header row. Read by DuckDB's
    /// `excel` extension.
    Xlsx,
    /// A geographic file (GeoJSON, GeoPackage, Shapefile, KML, FlatGeobuf), read by DuckDB's
    /// `spatial` extension. Its geometry column is named `geom`.
    Geo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DbKind {
    Sqlite,
    Postgres,
    /// MySQL or MariaDB.
    #[serde(alias = "mariadb")]
    Mysql,
}

/// A named relation. Without `sql` or `joins` it exposes the whole source; with `sql`
/// it is the result of that query over the source; with `joins` it is the source joined
/// to other relations. Calculated fields add columns computed from the relation's columns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    pub name: String,
    /// A source name, or the name of an earlier dataset.
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
    /// Joins applied in order to `source`. Cannot be combined with `sql`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joins: Vec<Join>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calculated_fields: Vec<CalculatedField>,
}

impl Dataset {
    /// Checks the names of calculated fields. Expressions are checked by the
    /// engine, which knows the dataset's columns and the allowed functions.
    pub fn validate_calculated_fields(&self) -> Result<(), CoreError> {
        let mut seen = HashSet::new();
        for field in &self.calculated_fields {
            check_name("calculated field", &field.name)?;
            if !seen.insert(field.name.to_ascii_lowercase()) {
                return Err(invalid(format!(
                    "dataset '{}' defines calculated field '{}' twice",
                    self.name, field.name
                )));
            }
            if field.expression.trim().is_empty() {
                return Err(invalid(format!(
                    "calculated field '{}' has an empty expression",
                    field.name
                )));
            }
        }
        Ok(())
    }
}

impl Dataset {
    /// Whether this dataset may use IP addresses (DuckDB's `inet` extension): an IP join, or
    /// a query or calculated field that mentions INET. A loose test, erring towards yes.
    pub fn needs_inet(&self) -> bool {
        let mentions = |text: &str| {
            let lower = text.to_ascii_lowercase();
            lower.contains("inet") || lower.contains("<<=") || lower.contains(">>=")
        };
        self.joins
            .iter()
            .flat_map(|j| &j.on)
            .any(|k| !k.matches.is_equal())
            || self.sql.as_deref().is_some_and(mentions)
            || self
                .calculated_fields
                .iter()
                .any(|f| mentions(&f.expression))
    }

    /// Checks join shape: no `sql` alongside `joins`, at least one key per join, and
    /// non-empty key columns. The engine checks that the columns exist.
    pub fn validate_joins(&self) -> Result<(), CoreError> {
        if self.joins.is_empty() {
            return Ok(());
        }
        if self.sql.is_some() {
            return Err(invalid(format!(
                "dataset '{}' sets both sql and joins; use one or the other",
                self.name
            )));
        }
        for join in &self.joins {
            if join.on.is_empty() {
                return Err(invalid(format!(
                    "dataset '{}': join with '{}' needs at least one key",
                    self.name, join.with
                )));
            }
            for key in &join.on {
                if key.left.trim().is_empty() || key.right.trim().is_empty() {
                    return Err(invalid(format!(
                        "dataset '{}': join with '{}' has a key with an empty column name",
                        self.name, join.with
                    )));
                }
                let end = key.right_end.as_deref().map(str::trim);
                match (key.matches, end) {
                    (KeyMatch::IpInRange, None | Some("")) => {
                        return Err(invalid(format!(
                            "dataset '{}': join with '{}' matches '{}' to a range and needs the column with the range's last address",
                            self.name, join.with, key.left
                        )));
                    }
                    (KeyMatch::Equal | KeyMatch::IpInNetwork, Some(_)) => {
                        return Err(invalid(format!(
                            "dataset '{}': join with '{}' sets right_end on a key that is not a range",
                            self.name, join.with
                        )));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

/// A join of a dataset's source with another relation. Joins are applied in order:
/// each one joins the result so far (the left side) with `with` (the right side).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Join {
    /// Another source or an EARLIER dataset in the report.
    pub with: String,
    /// Defaults to an inner join.
    #[serde(default)]
    pub kind: JoinKind,
    /// Equality conditions, all of which must hold. At least one is required.
    pub on: Vec<JoinKey>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinKind {
    #[default]
    Inner,
    Left,
    Right,
    Full,
}

/// One condition of a join: `left` is a column of the left side (the source and earlier
/// joins), `right` a column of `with`. By default the two are equal; IP matches look an
/// address up in a network or a range.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinKey {
    pub left: String,
    pub right: String,
    /// How `left` matches `right`. Omitted means equal.
    #[serde(rename = "match", default, skip_serializing_if = "KeyMatch::is_equal")]
    pub matches: KeyMatch,
    /// For [`KeyMatch::IpInRange`]: the column of `with` holding the last address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_end: Option<String>,
}

/// How a join key's columns match.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyMatch {
    /// `left` equals `right`.
    #[default]
    Equal,
    /// The IP address in `left` is in the network in `right`, in CIDR notation
    /// (`10.0.0.0/8`, `2001:db8::/32`). A bare address is a network of one.
    IpInNetwork,
    /// The IP address in `left` is between the addresses in `right` and `right_end`.
    IpInRange,
}

impl KeyMatch {
    pub fn is_equal(&self) -> bool {
        *self == KeyMatch::Equal
    }
}

/// A column computed from an expression over the dataset's columns, e.g.
/// `"revenue" - "cost"`. The engine restricts the expression to an allowlist
/// (see docs/reports.md).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalculatedField {
    pub name: String,
    pub expression: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A chart specification bound to one dataset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visual {
    pub id: String,
    pub title: String,
    pub dataset: String,
    pub chart: ChartType,
    #[serde(default)]
    pub encodings: Encodings,
    #[serde(default)]
    pub dimensions: Vec<String>,
    #[serde(default)]
    pub measures: Vec<Measure>,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<Sort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<Limit>,
    /// How the chart looks: bar direction and stacking, line points, legend. Left out of
    /// the file when every option is at its default.
    #[serde(default, skip_serializing_if = "ChartOptions::is_default")]
    pub options: ChartOptions,
}

/// Style choices for a chart. Each applies to some chart types and is ignored by the rest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChartOptions {
    /// Bar: bars go up from the x axis (default) or across from the y axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Orientation>,
    /// Bar and area with a Color series: stacked (default), side by side, or as shares of 100%.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<Stack>,
    /// Bar: print each bar's value on it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub labels: bool,
    /// Line: hide the dots on each point (they are shown by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_points: bool,
    /// Map: no world country outlines behind the data (they are shown by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_basemap: bool,
    /// Map: how the globe is flattened (default Mercator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
    /// Line and area: a smooth curve instead of straight segments.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub smooth: bool,
    /// Pie: a ring with a hole in the middle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub donut: bool,
    /// Histogram: about how many bins to use (default 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bins: Option<u32>,
    /// Where the legend goes (default right).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend: Option<LegendPosition>,
    /// KPI: show the number on a half-circle gauge.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gauge: bool,
    /// KPI gauge: the value at the end of the dial. Left out, a round number above the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gauge_max: Option<f64>,
    /// How numbers are written, by dataset column. A column's format applies to its values and
    /// to their sum, average, minimum and maximum, not to a count of them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub formats: BTreeMap<String, NumberFormat>,
    /// What the chart calls its fields in axis titles, legends, tooltips and table headers, by
    /// result column (a dimension, or a measure's output name). The others are called by a
    /// readable form of their name; see [`Visual::label_of`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
}

/// How a field's numbers are written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NumberFormat {
    pub style: NumberStyle,
    /// A currency's three-letter code (ISO 4217). Left out, US dollars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Digits after the point. Left out, what suits the style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Shorten large numbers: 1.2M for 1,234,567.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compact: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberStyle {
    /// Thousands separated by commas.
    #[default]
    Number,
    Currency,
    /// A share, where 0.25 is 25%.
    Percent,
    /// A number that is already a percentage, where 25 is 25%.
    PercentValue,
}

impl NumberStyle {
    /// Written with a percent sign, whichever way the number is stored.
    pub fn is_percent(self) -> bool {
        matches!(self, NumberStyle::Percent | NumberStyle::PercentValue)
    }
}

impl NumberFormat {
    /// Most digits after the point.
    pub const MAX_DECIMALS: u8 = 6;

    pub fn currency(&self) -> &str {
        self.currency.as_deref().unwrap_or("USD")
    }

    fn validate(&self) -> Result<(), String> {
        let code = self.currency();
        if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(format!(
                "currency '{code}' is not a three-letter code such as USD"
            ));
        }
        match self.decimals {
            Some(d) if d > Self::MAX_DECIMALS => {
                Err(format!("decimals can be 0 to {}", Self::MAX_DECIMALS))
            }
            _ => Ok(()),
        }
    }
}

impl ChartOptions {
    pub fn is_default(&self) -> bool {
        *self == ChartOptions::default()
    }

    pub fn horizontal(&self) -> bool {
        self.orientation == Some(Orientation::Horizontal)
    }

    pub fn stack(&self) -> Stack {
        self.stack.unwrap_or(Stack::Stacked)
    }

    pub fn bins(&self) -> u32 {
        self.bins.unwrap_or(20).clamp(2, 200)
    }

    /// The end of a gauge's dial for `value`: the chart's own maximum when it is set and
    /// positive, else a round number at or above the value (1, 2, 2.5 or 5 times a power of ten).
    pub fn gauge_end(&self, value: f64) -> f64 {
        if let Some(max) = self.gauge_max.filter(|m| m.is_finite() && *m > 0.0) {
            return max;
        }
        let v = value.abs();
        if !v.is_finite() || v == 0.0 {
            return 1.0;
        }
        let power = 10f64.powf(v.log10().floor());
        [1.0, 2.0, 2.5, 5.0, 10.0]
            .iter()
            .map(|step| step * power)
            .find(|end| *end >= v)
            .unwrap_or(10.0 * power)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stack {
    Stacked,
    Grouped,
    Percent,
}

/// A map projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    /// Keeps shapes and north up; areas grow towards the poles. Best for a country or region.
    Mercator,
    /// Keeps areas true. Best for the whole world.
    EqualEarth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegendPosition {
    Right,
    Bottom,
    None,
}

/// A row limit: a number, or `{"param": "<name>"}` bound at refresh time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Limit {
    Rows(u64),
    Param(ParamRef),
}

/// A reference to a report parameter, written as `{"param": "<name>"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamRef {
    pub param: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartType {
    Bar,
    Line,
    Scatter,
    Table,
    Heatmap,
    /// A line with the area under it filled.
    Area,
    /// One slice per category on x, sized by the measure on y.
    Pie,
    /// One measure on y, shown as a single large number.
    Kpi,
    /// A numeric field on x grouped into bins; y is the count of rows per value.
    Histogram,
    /// Bars for the measure on y and a line for the measure on size, by the category on x.
    /// The line has its own axis on the right.
    Combo,
    /// How the raw values on y are spread (median, quartiles, outliers), per category on x.
    Boxplot,
    /// One rectangle per category on x, its area sized by the measure on y.
    Treemap,
    /// How a total builds up: each category on x adds or takes away its measure on y,
    /// ending with a total bar.
    Waterfall,
    /// A map. With a number on x (longitude) and y (latitude): one point per row, coloured
    /// and sized by color and size. With GeoJSON text on x (a geo file's `geom`): one shape
    /// per row, coloured by color. Drawn on a blank background (no map tiles: nothing is
    /// fetched from other sites).
    Map,
}

/// Maps fields to visual channels. Values are field names or measure aliases.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Encodings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub field: String,
    pub agg: Aggregate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

impl Measure {
    /// The output column name: the explicit alias, or `<agg>_<field>`.
    pub fn output_name(&self) -> String {
        match &self.alias {
            Some(alias) => alias.clone(),
            None => format!("{}_{}", self.agg.as_str(), self.field),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggregate {
    Sum,
    Avg,
    Min,
    Max,
    Count,
    CountDistinct,
}

impl Aggregate {
    pub fn as_str(self) -> &'static str {
        match self {
            Aggregate::Sum => "sum",
            Aggregate::Avg => "avg",
            Aggregate::Min => "min",
            Aggregate::Max => "max",
            Aggregate::Count => "count",
            Aggregate::CountDistinct => "count_distinct",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    /// A dataset column (row scope) or a measure output name (aggregate scope).
    pub field: String,
    pub op: FilterOp,
    /// Literal values (string, number, bool or null), or `{"param": "<name>"}`
    /// references. Empty for `is_null`/`is_not_null`. `between` takes two values.
    #[serde(default)]
    pub values: Vec<serde_json::Value>,
    /// `row` (WHERE, the default) or `aggregate` (HAVING over a measure).
    #[serde(default, skip_serializing_if = "FilterScope::is_row")]
    pub scope: FilterScope,
}

/// Where a filter applies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterScope {
    /// Filters dataset rows before grouping (WHERE).
    #[default]
    Row,
    /// Filters groups after aggregation (HAVING) on a measure's output.
    Aggregate,
}

impl FilterScope {
    pub fn is_row(&self) -> bool {
        *self == FilterScope::Row
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    /// Inclusive range: exactly two values, lower then upper.
    Between,
    IsNull,
    IsNotNull,
    /// Text search: rows whose text holds every word of the one value, compared by word stem
    /// ("deliveries" matches "delivery"). Row scope only. Uses DuckDB's `fts` extension.
    Matches,
}

impl Visual {
    /// How the numbers of a result column are written: the format of the dataset column it
    /// comes from. A count has none, as it is not in the column's unit.
    pub fn format_of(&self, output: &str) -> Option<&NumberFormat> {
        match self.measures.iter().find(|m| m.output_name() == output) {
            Some(m) if matches!(m.agg, Aggregate::Count | Aggregate::CountDistinct) => None,
            Some(m) => self.options.formats.get(&m.field),
            None => self.options.formats.get(output),
        }
    }

    /// What people read for a result column: the name the chart gives it, or else a readable
    /// form of its own: "Recipient name" for `recipient_name`, "Sum of net revenue" for the
    /// sum of `net_revenue`. The app's `labelOf` (app/src/model.ts) follows the same rules.
    pub fn label_of(&self, output: &str) -> String {
        if let Some(name) = self.options.names.get(output)
            && !name.trim().is_empty()
        {
            return name.trim().to_string();
        }
        match self.measures.iter().find(|m| m.output_name() == output) {
            Some(m) if m.alias.is_none() => {
                let field = spaced(&m.field);
                match m.agg {
                    Aggregate::Sum => format!("Sum of {field}"),
                    Aggregate::Avg => format!("Average of {field}"),
                    Aggregate::Min => format!("Minimum of {field}"),
                    Aggregate::Max => format!("Maximum of {field}"),
                    Aggregate::Count => format!("Count of {field}"),
                    Aggregate::CountDistinct => format!("Distinct count of {field}"),
                }
            }
            _ => capitalised(&spaced(output)),
        }
    }

    /// Whether running this visual needs DuckDB's `fts` extension (a `matches` filter).
    pub fn needs_text_search(&self) -> bool {
        self.filters.iter().any(|f| f.op == FilterOp::Matches)
    }
}

/// A column name with spaces for its underscores.
fn spaced(name: &str) -> String {
    let words: Vec<&str> = name.split(['_', ' ']).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        name.to_string()
    } else {
        words.join(" ")
    }
}

/// With a capital first letter, unless the first word has capitals of its own ("iPhone").
fn capitalised(text: &str) -> String {
    let first = text.split(' ').next().unwrap_or_default();
    if first.chars().any(char::is_uppercase) {
        return text.to_string();
    }
    let mut chars = text.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sort {
    /// A dimension or measure output name.
    pub by: String,
    #[serde(default = "default_direction")]
    pub direction: SortDirection,
}

fn default_direction() -> SortDirection {
    SortDirection::Asc
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Asc,
    Desc,
}

/// A report parameter, bound at refresh time from `--param name=value` (or the
/// default). Values are validated against `type` and the optional constraints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    /// Used when no value is supplied. Without a default the parameter is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Declared type. When absent, the type of `default` is used (string if there is none).
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ParamType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The only values accepted, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed: Option<Vec<serde_json::Value>>,
    /// Inclusive lower bound (number, integer and date parameters only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<serde_json::Value>,
    /// Inclusive upper bound (number, integer and date parameters only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<serde_json::Value>,
}

impl Parameter {
    /// A parameter with only a name and an optional default (no declared type).
    pub fn new(name: impl Into<String>, default: Option<serde_json::Value>) -> Self {
        Self {
            name: name.into(),
            default,
            kind: None,
            description: None,
            allowed: None,
            min: None,
            max: None,
        }
    }
}

/// The types a parameter value can have. Text is parsed and validated per type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    String,
    Number,
    Integer,
    Boolean,
    /// An ISO calendar date, `YYYY-MM-DD`.
    Date,
}

/// Dashboard grid limits and defaults. A dashboard has 1 to 24 columns and rows
/// of 20 to 400 pixels; a new one has 12 columns and 80-pixel rows.
pub const DASHBOARD_MIN_COLUMNS: u32 = 1;
pub const DASHBOARD_MAX_COLUMNS: u32 = 24;
pub const DASHBOARD_DEFAULT_COLUMNS: u32 = 12;
pub const DASHBOARD_MIN_ROW_HEIGHT: u32 = 20;
pub const DASHBOARD_MAX_ROW_HEIGHT: u32 = 400;
pub const DASHBOARD_DEFAULT_ROW_HEIGHT: u32 = 80;

/// A dashboard: visuals placed on a grid, plus filters shared by its visuals.
/// See docs/reports.md ("Dashboards") for the rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dashboard {
    /// Unique among dashboards; same name rules as visual ids.
    pub id: String,
    pub title: String,
    #[serde(default = "default_dashboard_columns")]
    pub columns: u32,
    /// Height of one grid row in pixels.
    #[serde(default = "default_dashboard_row_height")]
    pub row_height: u32,
    #[serde(default)]
    pub items: Vec<DashboardItem>,
    /// Row filters applied to every visual on this dashboard whose dataset has
    /// the filtered column. Parameters are the report's (global) parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Filter>,
}

fn default_dashboard_columns() -> u32 {
    DASHBOARD_DEFAULT_COLUMNS
}

fn default_dashboard_row_height() -> u32 {
    DASHBOARD_DEFAULT_ROW_HEIGHT
}

impl Dashboard {
    /// An empty dashboard with the default grid.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            columns: DASHBOARD_DEFAULT_COLUMNS,
            row_height: DASHBOARD_DEFAULT_ROW_HEIGHT,
            items: Vec::new(),
            filters: Vec::new(),
        }
    }
}

/// A visual placed on a dashboard. `x` and `y` are 0-based grid units from the
/// top-left; `w` and `h` are the size in grid units (at least 1). Items must fit
/// inside `columns` and must not overlap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardItem {
    /// The id of a visual in the report. Each visual appears at most once per dashboard.
    pub visual: String,
    #[serde(default)]
    pub x: u32,
    #[serde(default)]
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_report() -> Report {
        Report {
            version: REPORT_VERSION,
            name: "Sales".into(),
            sources: vec![
                Source {
                    name: "sales_csv".into(),
                    kind: SourceKind::File {
                        path: PathBuf::from("sample.csv"),
                        format: FileFormat::Csv,
                    },
                },
                Source {
                    name: "warehouse".into(),
                    kind: SourceKind::Database {
                        kind: DbKind::Postgres,
                        connection: "warehouse-prod".into(),
                    },
                },
            ],
            datasets: vec![Dataset {
                name: "sales".into(),
                source: "sales_csv".into(),
                sql: Some("SELECT * FROM sales_csv WHERE units > 0".into()),
                joins: Vec::new(),
                calculated_fields: vec![CalculatedField {
                    name: "margin".into(),
                    expression: r#""revenue" - "units""#.into(),
                    description: Some("Revenue minus units".into()),
                }],
            }],
            visuals: vec![Visual {
                options: Default::default(),
                id: "revenue_by_region".into(),
                title: "Revenue by region".into(),
                dataset: "sales".into(),
                chart: ChartType::Bar,
                encodings: Encodings {
                    x: Some("region".into()),
                    y: Some("total_revenue".into()),
                    color: None,
                    size: None,
                },
                dimensions: vec!["region".into()],
                measures: vec![Measure {
                    field: "revenue".into(),
                    agg: Aggregate::Sum,
                    alias: Some("total_revenue".into()),
                }],
                filters: vec![Filter {
                    field: "region".into(),
                    op: FilterOp::In,
                    values: vec![serde_json::json!("North"), serde_json::json!("South")],
                    scope: FilterScope::Row,
                }],
                sort: Some(Sort {
                    by: "total_revenue".into(),
                    direction: SortDirection::Desc,
                }),
                limit: Some(Limit::Rows(10)),
            }],
            parameters: vec![Parameter::new("year", Some(serde_json::json!(2024)))],
            dashboards: Vec::new(),
            schedules: Vec::new(),
        }
    }

    #[test]
    fn json_round_trip_is_lossless() {
        let report = sample_report();
        let text = report.to_json().unwrap();
        let parsed = Report::from_json(&text).unwrap();
        assert_eq!(parsed, report);
        // Serializing again produces identical text (deterministic output).
        assert_eq!(parsed.to_json().unwrap(), text);
    }

    #[test]
    fn file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.dvz");
        let report = sample_report();
        report.save(&path).unwrap();
        assert_eq!(Report::load(&path).unwrap(), report);
    }

    #[test]
    fn enums_use_snake_case_on_disk() {
        let text = sample_report().to_json().unwrap();
        assert!(text.contains("\"format\": \"csv\""));
        assert!(text.contains("\"type\": \"database\""));
        assert!(text.contains("\"agg\": \"sum\""));
        assert!(text.contains("\"op\": \"in\""));
        assert!(text.contains("\"chart\": \"bar\""));
    }

    #[test]
    fn database_source_stores_no_secrets() {
        let text = sample_report().to_json().unwrap();
        assert!(text.contains("\"connection\": \"warehouse-prod\""));
        assert!(!text.contains("password"));
        assert!(!text.contains("postgres://"));
    }

    #[test]
    fn minimal_report_defaults_missing_sections() {
        let report = Report::from_json(r#"{"version": 1, "name": "empty"}"#).unwrap();
        assert!(report.sources.is_empty());
        assert!(report.visuals.is_empty());
        assert!(report.parameters.is_empty());
    }

    #[test]
    fn rejects_unknown_version() {
        let err = Report::from_json(r#"{"version": 2, "name": "x"}"#).unwrap_err();
        assert!(matches!(
            err,
            CoreError::UnsupportedVersion {
                found: 2,
                supported: 1
            }
        ));
    }

    #[test]
    fn rejects_dangling_references() {
        let mut report = sample_report();
        report.visuals[0].dataset = "missing".into();
        assert!(matches!(report.validate(), Err(CoreError::Invalid(_))));

        let mut report = sample_report();
        report.datasets[0].source = "missing".into();
        assert!(matches!(report.validate(), Err(CoreError::Invalid(_))));
    }

    #[test]
    fn rejects_bad_names_and_duplicates() {
        let mut report = sample_report();
        report.visuals[0].id = "../evil".into();
        assert!(matches!(report.validate(), Err(CoreError::Invalid(_))));

        let mut report = sample_report();
        report.datasets[0].name = "sales_csv".into();
        assert!(matches!(report.validate(), Err(CoreError::Invalid(_))));
    }

    #[test]
    fn measure_default_output_name() {
        let m = Measure {
            field: "units".into(),
            agg: Aggregate::CountDistinct,
            alias: None,
        };
        assert_eq!(m.output_name(), "count_distinct_units");
    }

    #[test]
    fn sort_direction_defaults_to_asc() {
        let sort: Sort = serde_json::from_str(r#"{"by": "region"}"#).unwrap();
        assert_eq!(sort.direction, SortDirection::Asc);
    }

    #[test]
    fn existing_example_files_serialise_to_the_same_json() {
        // The additive fields (scope, between, calculated fields, parameter types,
        // param limits) must not change how files written before them are stored.
        for name in ["sample.dvz", "sample_db.dvz", "sample_joined.dvz"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples")
                .join(name);
            let text = std::fs::read_to_string(&path).unwrap();
            let mut original: serde_json::Value = serde_json::from_str(&text).unwrap();
            let report = Report::from_json(&text).unwrap();
            let mut written = serde_json::to_value(&report).unwrap();
            // Visuals always wrote `filters` (even empty); that predates the new fields.
            for value in [&mut original, &mut written] {
                for visual in value["visuals"].as_array_mut().into_iter().flatten() {
                    if let Some(obj) = visual.as_object_mut()
                        && obj
                            .get("filters")
                            .is_some_and(|f| f.as_array().is_some_and(Vec::is_empty))
                    {
                        obj.remove("filters");
                    }
                }
            }
            assert_eq!(written, original, "{name}");
        }
    }

    #[test]
    fn new_fields_are_omitted_when_unused() {
        let report = Report::new("r");
        let text = report.to_json().unwrap();
        assert!(!text.contains("calculated_fields"));
        assert!(!text.contains("\"scope\""));
        let filter = Filter {
            field: "region".into(),
            op: FilterOp::Eq,
            values: vec![serde_json::json!("North")],
            scope: FilterScope::Row,
        };
        let text = serde_json::to_string(&filter).unwrap();
        assert_eq!(text, r#"{"field":"region","op":"eq","values":["North"]}"#);
    }

    #[test]
    fn scope_between_limit_param_and_parameter_types_round_trip() {
        let text = r#"{
            "version": 1,
            "name": "r",
            "sources": [{"name": "s", "type": "file", "path": "s.csv", "format": "csv"}],
            "datasets": [{"name": "d", "source": "s", "calculated_fields": [
                {"name": "margin", "expression": "a - b", "description": "x"}
            ]}],
            "visuals": [{
                "id": "v", "title": "t", "dataset": "d", "chart": "table",
                "dimensions": ["region"],
                "measures": [{"field": "revenue", "agg": "sum", "alias": "total"}],
                "filters": [
                    {"field": "total", "op": "between", "values": [0, {"param": "cap"}], "scope": "aggregate"},
                    {"field": "region", "op": "eq", "values": [{"param": "region"}]}
                ],
                "limit": {"param": "top"}
            }],
            "parameters": [
                {"name": "cap", "type": "number", "default": 100, "min": 0, "max": 1000},
                {"name": "region", "type": "string", "allowed": ["North", "South"]},
                {"name": "top", "type": "integer", "default": 5},
                {"name": "day", "type": "date", "description": "A day"}
            ]
        }"#;
        let report = Report::from_json(text).unwrap();
        let visual = &report.visuals[0];
        assert_eq!(visual.filters[0].scope, FilterScope::Aggregate);
        assert_eq!(visual.filters[0].op, FilterOp::Between);
        assert_eq!(visual.filters[1].scope, FilterScope::Row);
        assert_eq!(
            visual.limit,
            Some(Limit::Param(ParamRef {
                param: "top".into()
            }))
        );
        assert_eq!(report.datasets[0].calculated_fields[0].name, "margin");
        assert_eq!(report.parameters[3].kind, Some(ParamType::Date));

        let again = Report::from_json(&report.to_json().unwrap()).unwrap();
        assert_eq!(again, report);
    }

    #[test]
    fn rejects_duplicate_or_invalid_calculated_field_names() {
        let mut report = sample_report();
        let field = report.datasets[0].calculated_fields[0].clone();
        report.datasets[0].calculated_fields.push(CalculatedField {
            name: field.name.to_ascii_uppercase(),
            ..field.clone()
        });
        assert!(matches!(report.validate(), Err(CoreError::Invalid(_))));

        let mut report = sample_report();
        report.datasets[0].calculated_fields[0].name = "bad name".into();
        assert!(matches!(report.validate(), Err(CoreError::Invalid(_))));

        let mut report = sample_report();
        report.datasets[0].calculated_fields[0].expression = "   ".into();
        assert!(matches!(report.validate(), Err(CoreError::Invalid(_))));
    }

    #[test]
    fn dashboards_round_trip_and_default_their_grid() {
        let text = r#"{
            "version": 1,
            "name": "r",
            "sources": [{"name": "s", "type": "file", "path": "s.csv", "format": "csv"}],
            "datasets": [{"name": "d", "source": "s"}],
            "visuals": [{"id": "v", "title": "t", "dataset": "d", "chart": "table"}],
            "dashboards": [{
                "id": "overview", "title": "Overview",
                "items": [{"visual": "v", "w": 6, "h": 3}]
            }]
        }"#;
        let report = Report::from_json(text).unwrap();
        let dashboard = &report.dashboards[0];
        assert_eq!(dashboard.columns, 12);
        assert_eq!(dashboard.row_height, 80);
        assert_eq!(dashboard.items[0].x, 0);
        assert_eq!(dashboard.items[0].y, 0);
        assert!(dashboard.filters.is_empty());

        let again = Report::from_json(&report.to_json().unwrap()).unwrap();
        assert_eq!(again, report);
        assert_eq!(again.to_json().unwrap(), report.to_json().unwrap());
    }

    #[test]
    fn dashboards_are_omitted_when_empty_and_written_when_present() {
        assert!(!Report::new("r").to_json().unwrap().contains("dashboards"));

        let mut report = sample_report();
        report.dashboards = vec![Dashboard::new("d", "D")];
        let text = report.to_json().unwrap();
        assert!(text.contains("\"dashboards\""));
        assert!(text.contains("\"row_height\": 80"));
        assert!(text.contains("\"columns\": 12"));
        // Empty items are written, and no filters key appears without filters.
        assert!(text.contains("\"items\": []"));
        assert!(!text.contains("\"filters\": []"));
    }

    #[test]
    fn load_reports_io_error_with_path() {
        let err = Report::load(Path::new("definitely-missing-file.dvz")).unwrap_err();
        assert!(matches!(err, CoreError::Io { .. }));
    }

    fn joined_report() -> Report {
        let mut report = Report::new("r");
        for (name, path) in [("sales", "sales.csv"), ("regions", "regions.csv")] {
            report.sources.push(Source {
                name: name.into(),
                kind: SourceKind::File {
                    path: PathBuf::from(path),
                    format: FileFormat::Csv,
                },
            });
        }
        report.datasets.push(Dataset {
            name: "managed".into(),
            source: "sales".into(),
            sql: None,
            joins: vec![Join {
                with: "regions".into(),
                kind: JoinKind::Left,
                on: vec![JoinKey {
                    left: "region".into(),
                    right: "region".into(),
                    ..Default::default()
                }],
            }],
            calculated_fields: vec![],
        });
        report
    }

    fn invalid_message(report: &Report) -> String {
        match report.validate() {
            Err(CoreError::Invalid(message)) => message,
            other => panic!("expected Invalid, got {other:?}"),
        }
    }

    #[test]
    fn joins_round_trip_and_are_omitted_when_empty() {
        let report = joined_report();
        let text = report.to_json().unwrap();
        assert!(text.contains("\"joins\""));
        assert!(text.contains("\"kind\": \"left\""));
        let again = Report::from_json(&text).unwrap();
        assert_eq!(again, report);
        assert_eq!(again.to_json().unwrap(), text);
        assert!(!sample_report().to_json().unwrap().contains("joins"));
    }

    #[test]
    fn join_kind_defaults_to_inner_and_uses_snake_case() {
        let join: Join =
            serde_json::from_str(r#"{"with": "regions", "on": [{"left": "a", "right": "b"}]}"#)
                .unwrap();
        assert_eq!(join.kind, JoinKind::Inner);
        for (text, kind) in [
            ("inner", JoinKind::Inner),
            ("left", JoinKind::Left),
            ("right", JoinKind::Right),
            ("full", JoinKind::Full),
        ] {
            let parsed: JoinKind = serde_json::from_str(&format!("\"{text}\"")).unwrap();
            assert_eq!(parsed, kind);
        }
        assert!(serde_json::from_str::<JoinKind>(r#""outer""#).is_err());
    }

    #[test]
    fn join_with_unknown_source_is_rejected() {
        let mut report = joined_report();
        report.datasets[0].joins[0].with = "missing".into();
        let message = invalid_message(&report);
        assert!(message.contains("unknown source 'missing'"), "{message}");
    }

    #[test]
    fn source_and_join_must_name_a_source_or_an_earlier_dataset() {
        let mut report = joined_report();
        report.datasets[0].joins[0].with = "later".into();
        report.datasets.push(Dataset {
            name: "later".into(),
            source: "sales".into(),
            sql: None,
            joins: vec![],
            calculated_fields: vec![],
        });
        let message = invalid_message(&report);
        assert!(message.contains("defined later"), "{message}");

        let mut report = joined_report();
        report.datasets[0].source = "later".into();
        report.datasets.push(Dataset {
            name: "later".into(),
            source: "sales".into(),
            sql: None,
            joins: vec![],
            calculated_fields: vec![],
        });
        let message = invalid_message(&report);
        assert!(message.contains("defined later"), "{message}");

        // An earlier dataset is a valid source, including for a joined dataset.
        let mut report = joined_report();
        report.datasets.push(Dataset {
            name: "derived".into(),
            source: "managed".into(),
            sql: None,
            joins: vec![],
            calculated_fields: vec![],
        });
        assert!(report.validate().is_ok());
    }

    #[test]
    fn joins_cannot_be_combined_with_sql() {
        let mut report = joined_report();
        report.datasets[0].sql = Some("SELECT * FROM sales".into());
        let message = invalid_message(&report);
        assert!(message.contains("both sql and joins"), "{message}");
    }

    #[test]
    fn join_needs_keys_with_column_names() {
        let mut report = joined_report();
        report.datasets[0].joins[0].on.clear();
        let message = invalid_message(&report);
        assert!(message.contains("at least one key"), "{message}");

        let mut report = joined_report();
        report.datasets[0].joins[0].on[0].right = "  ".into();
        let message = invalid_message(&report);
        assert!(message.contains("empty column name"), "{message}");
    }
}
