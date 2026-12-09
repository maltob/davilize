//! Writes a Davilize report as a Power BI Project folder or a `.pbit` template.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

use dv_core::{
    ChartType, Dashboard, Dataset, FileFormat, FilterScope, Measure, Report, SortDirection,
    SourceKind, Stack, Visual,
};
use serde_json::{Value, json};

use super::layout::{
    PAGE_SCHEMA, PAGES_SCHEMA, REPORT_SCHEMA, VERSION_SCHEMA, legacy_layout, visual_to_pbir,
};
use super::model::{
    csv_columns, csv_query, schema_json, snapshot_query, tmdl_model, tmdl_relationships, tmdl_table,
};
use super::{
    FieldRef, FilterSpec, Model, ModelColumn, ModelRelationship, ModelTable, PageSpec, VisualSpec,
    encode_utf16le,
};
use crate::expr;
use crate::util::{dataset_chain, sanitize};
use crate::{Exported, InteropError, io_err};

const PAGE_WIDTH: f64 = 1280.0;
const PAGE_MIN_HEIGHT: f64 = 720.0;

struct Built {
    model: Model,
    queries: Vec<(String, Vec<String>)>,
    pages: Vec<PageSpec>,
    warnings: Vec<String>,
}

fn strip_verbatim(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

struct Builder<'a> {
    report: &'a Report,
    report_dir: &'a Path,
    model: Model,
    queries: Vec<(String, Vec<String>)>,
    warnings: Vec<String>,
    /// Dataset name -> table name.
    dataset_tables: HashMap<String, String>,
    /// Source name -> table name, for tables created for join targets.
    source_tables: HashMap<String, String>,
    /// Describes a dataset that cannot be flattened to a CSV file, so it can be
    /// exported as a snapshot of its rows.
    snapshot: Option<crate::DatasetColumns<'a>>,
    /// Stand-in sources of datasets kept live (see [`crate::live::plan`]).
    live: &'a crate::live::LiveTables,
}

impl Builder<'_> {
    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    /// Loads a CSV source as table columns and a query.
    fn csv_source(
        &mut self,
        source: &str,
    ) -> Option<(Vec<ModelColumn>, Vec<String>, Option<String>)> {
        if let Some(table) = self.live.get(source) {
            if table.columns.is_empty() {
                self.warn(format!(
                    "the columns of '{source}' are not known; refresh the table in Power BI Desktop to load them"
                ));
            }
            let columns = table
                .columns
                .iter()
                .map(|(name, data_type)| ModelColumn {
                    name: name.clone(),
                    data_type: data_type.clone(),
                    expression: None,
                })
                .collect();
            return Some((columns, live_query(table), None));
        }
        let src = self.report.sources.iter().find(|s| s.name == source)?;
        let SourceKind::File { path, format } = &src.kind else {
            self.warn(format!(
                "source '{source}' is a database; reports hold no connection details, so it was not exported"
            ));
            return None;
        };
        if *format != FileFormat::Csv {
            self.warn(format!(
                "source '{source}' is {format:?}; only CSV files are exported to Power BI"
            ));
            return None;
        }
        let absolute = if path.is_absolute() {
            path.clone()
        } else {
            self.report_dir.join(path)
        };
        let absolute = crate::fsx::canonicalize(&absolute).unwrap_or(absolute);
        let Some(columns) = csv_columns(&absolute) else {
            self.warn(format!(
                "the data file of source '{source}' ({}) could not be read for its columns",
                absolute.display()
            ));
            return None;
        };
        let shown = strip_verbatim(&absolute);
        let query = csv_query(&shown, &columns);
        Some((columns, query, Some(shown)))
    }

    fn add_dataset(&mut self, dataset: &Dataset) {
        let (chain, base) = match dataset_chain(self.report, dataset) {
            Ok(v) => v,
            Err(reason) => {
                if let Some(describe) = self.snapshot {
                    match describe(&dataset.name) {
                        Ok(columns) if !columns.is_empty() => {
                            self.model.tables.push(ModelTable {
                                name: dataset.name.clone(),
                                columns: columns
                                    .into_iter()
                                    .map(|(name, data_type)| ModelColumn {
                                        name,
                                        data_type,
                                        expression: None,
                                    })
                                    .collect(),
                                snapshot: true,
                                ..ModelTable::default()
                            });
                            self.dataset_tables
                                .insert(dataset.name.clone(), dataset.name.clone());
                            self.warn(format!(
                                "{reason}: its rows are stored as a snapshot, which Power BI cannot refresh"
                            ));
                            return;
                        }
                        Ok(_) => self.warn(format!("{reason}: it has no columns")),
                        Err(e) => {
                            self.warn(format!("{reason}, and its columns could not be read: {e}"))
                        }
                    }
                    return;
                }
                self.warn(format!("{reason}, which cannot be exported to Power BI"));
                return;
            }
        };
        let Some((mut columns, query, csv)) = self.csv_source(base) else {
            return;
        };
        let mut joins = Vec::new();
        for d in &chain {
            for field in &d.calculated_fields {
                match expr::duckdb_to_dax(&field.expression) {
                    Ok(dax) => columns.push(ModelColumn {
                        name: field.name.clone(),
                        data_type: "double".into(),
                        expression: Some(dax),
                    }),
                    Err(reason) => self.warn(format!(
                        "calculated field '{}' in '{}' was not exported: {reason}",
                        field.name, dataset.name
                    )),
                }
            }
            joins.extend(d.joins.iter());
        }
        let table_name = dataset.name.clone();
        self.model.tables.push(ModelTable {
            name: table_name.clone(),
            columns,
            csv_path: csv,
            ..ModelTable::default()
        });
        self.queries.push((table_name.clone(), query));
        self.dataset_tables
            .insert(dataset.name.clone(), table_name.clone());

        for join in joins {
            let with = match self.report.datasets.iter().find(|d| d.name == join.with) {
                Some(other) if other.sql.is_none() && other.joins.is_empty() => {
                    other.source.clone()
                }
                Some(_) => {
                    self.warn(format!(
                        "dataset '{}' joins the derived dataset '{}', which was not exported",
                        dataset.name, join.with
                    ));
                    continue;
                }
                None => join.with.clone(),
            };
            // A live query already exported as the joined dataset's own table is reused.
            let reused = self
                .live
                .contains_key(&with)
                .then(|| self.dataset_tables.get(&join.with).cloned())
                .flatten();
            let target = match reused.as_ref().or_else(|| self.source_tables.get(&with)) {
                Some(t) => t.clone(),
                None => {
                    let Some((cols, query, csv)) = self.csv_source(&with) else {
                        continue;
                    };
                    let name = with.clone();
                    self.model.tables.push(ModelTable {
                        name: name.clone(),
                        columns: cols,
                        csv_path: csv,
                        ..ModelTable::default()
                    });
                    self.queries.push((name.clone(), query));
                    self.source_tables.insert(with.clone(), name.clone());
                    name
                }
            };
            // Power BI relationships have one column per side: a join on several
            // keys relates a calculated column that joins them instead.
            let (from_column, to_column) = if join.on.len() > 1 {
                let lefts: Vec<String> = join.on.iter().map(|k| k.left.clone()).collect();
                let rights: Vec<String> = join.on.iter().map(|k| k.right.clone()).collect();
                (
                    self.add_key_column(&table_name, &lefts),
                    self.add_key_column(&target, &rights),
                )
            } else {
                (join.on[0].left.clone(), join.on[0].right.clone())
            };
            self.model.relationships.push(ModelRelationship {
                from_table: table_name.clone(),
                from_column,
                to_table: target,
                to_column,
            });
            if !matches!(
                join.kind,
                dv_core::JoinKind::Left | dv_core::JoinKind::Inner
            ) {
                self.warn(format!(
                    "the {:?} join of '{}' became an ordinary many-to-one relationship",
                    join.kind, dataset.name
                ));
            }
        }
    }

    /// Adds (once) a text column to `table` that joins the values of `sources` with a
    /// bar, and returns its name.
    fn add_key_column(&mut self, table: &str, sources: &[String]) -> String {
        let name = format!("key {}", sources.join(" "));
        if let Some(t) = self.model.tables.iter_mut().find(|t| t.name == table)
            && !t.columns.iter().any(|c| c.name == name)
        {
            let dax = sources
                .iter()
                .map(|c| format!("[{c}]"))
                .collect::<Vec<_>>()
                .join(" & \"|\" & ");
            t.columns.push(ModelColumn {
                name: name.clone(),
                data_type: "string".into(),
                expression: Some(dax),
            });
            t.key_columns.push((name.clone(), sources.to_vec()));
        }
        name
    }

    /// The table that holds a field: the dataset's table, else one of its join targets.
    fn field_table(&self, dataset: &str, field: &str) -> String {
        let root = self
            .dataset_tables
            .get(dataset)
            .cloned()
            .unwrap_or_else(|| dataset.to_string());
        let has = |table: &str| {
            self.model
                .tables
                .iter()
                .find(|t| t.name == table)
                .is_some_and(|t| t.columns.iter().any(|c| c.name == field))
        };
        if has(&root) {
            return root;
        }
        self.model
            .relationships
            .iter()
            .filter(|r| r.from_table == root)
            .map(|r| r.to_table.clone())
            .find(|t| has(t))
            .unwrap_or(root)
    }
}

fn param_default(report: &Report, value: &Value) -> Option<Option<Value>> {
    let name = dv_core::param_ref(value).ok().flatten()?;
    Some(
        report
            .parameters
            .iter()
            .find(|p| p.name == name)
            .and_then(|p| p.default.clone()),
    )
}

fn visual_spec(b: &mut Builder<'_>, visual: &Visual) -> Option<VisualSpec> {
    let dataset = visual.dataset.as_str();
    let measure_by_out: HashMap<String, &Measure> = visual
        .measures
        .iter()
        .map(|m| (m.output_name(), m))
        .collect();
    let field = |b: &Builder<'_>, name: &str| -> FieldRef {
        match measure_by_out.get(name) {
            Some(m) => FieldRef::Agg {
                table: b.field_table(dataset, &m.field),
                column: m.field.clone(),
                agg: m.agg,
            },
            None => FieldRef::Column {
                table: b.field_table(dataset, name),
                column: name.to_string(),
            },
        }
    };
    let is_measure =
        |n: &Option<String>| n.as_ref().is_some_and(|n| measure_by_out.contains_key(n));

    let enc = &visual.encodings;
    let mut roles: Vec<(String, FieldRef)> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let mut objects: Option<serde_json::Value> = None;
    let put = |b: &Builder<'_>,
               role: &str,
               name: &Option<String>,
               roles: &mut Vec<(String, FieldRef)>,
               used: &mut HashSet<String>| {
        if let Some(n) = name
            && used.insert(n.clone())
        {
            roles.push((role.to_string(), field(b, n)));
        }
    };

    let visual_type = match visual.chart {
        ChartType::Bar | ChartType::Line | ChartType::Area | ChartType::Histogram => {
            // Bars measured along x (a measure on Columns) are drawn across, as are bars the
            // chart's options turn sideways.
            let measure_across = visual.chart == ChartType::Bar
                && is_measure(&enc.x)
                && enc.y.is_some()
                && !is_measure(&enc.y);
            let horizontal =
                measure_across || (visual.chart == ChartType::Bar && visual.options.horizontal());
            if visual.chart == ChartType::Histogram {
                b.warn(format!(
                    "histogram '{}' became a column chart of counts per value; Power BI bins a field with New group",
                    visual.id
                ));
            }
            let (category, value) = if measure_across {
                (enc.y.clone(), enc.x.clone())
            } else {
                (
                    enc.x
                        .clone()
                        .filter(|x| !measure_by_out.contains_key(x))
                        .or_else(|| visual.dimensions.first().cloned()),
                    enc.y
                        .clone()
                        .or_else(|| visual.measures.first().map(Measure::output_name)),
                )
            };
            put(b, "Category", &category, &mut roles, &mut used);
            if is_measure(&enc.color) {
                b.warn(format!(
                    "visual '{}': a measure on color has no Power BI equivalent and was added as a value",
                    visual.id
                ));
            } else {
                put(b, "Series", &enc.color, &mut roles, &mut used);
            }
            put(b, "Y", &value, &mut roles, &mut used);
            for d in &visual.dimensions {
                put(b, "Category", &Some(d.clone()), &mut roles, &mut used);
            }
            // With a legend, Power BI allows a single value on the chart.
            let legend = roles.iter().any(|(r, _)| r == "Series");
            for m in &visual.measures {
                if legend && roles.iter().any(|(r, _)| r == "Y") {
                    if !used.contains(&m.output_name()) {
                        b.warn(format!(
                            "visual '{}': measure '{}' was left out because Power BI allows one value on a chart with a legend",
                            visual.id,
                            m.output_name()
                        ));
                    }
                    continue;
                }
                put(b, "Y", &Some(m.output_name()), &mut roles, &mut used);
            }
            let series = roles.iter().any(|(r, _)| r == "Series");
            let stack = if series {
                visual.options.stack()
            } else {
                Stack::Grouped
            };
            match (visual.chart, horizontal, stack) {
                (ChartType::Line, _, _) => "lineChart",
                (ChartType::Area, _, Stack::Percent) => "hundredPercentStackedAreaChart",
                (ChartType::Area, _, _) => "stackedAreaChart",
                (_, true, Stack::Stacked) => "stackedBarChart",
                (_, true, Stack::Percent) => "hundredPercentStackedBarChart",
                (_, true, Stack::Grouped) => "clusteredBarChart",
                (_, false, Stack::Stacked) => "stackedColumnChart",
                (_, false, Stack::Percent) => "hundredPercentStackedColumnChart",
                (_, false, Stack::Grouped) => "clusteredColumnChart",
            }
        }
        ChartType::Pie => {
            put(b, "Category", &enc.x, &mut roles, &mut used);
            put(b, "Y", &enc.y, &mut roles, &mut used);
            if visual.options.donut {
                "donutChart"
            } else {
                "pieChart"
            }
        }
        ChartType::Kpi if visual.options.gauge => {
            put(b, "Y", &enc.y, &mut roles, &mut used);
            if visual.options.gauge_max.is_some() {
                b.warn(format!(
                    "gauge '{}': set its maximum in Power BI's Gauge axis format options",
                    visual.id
                ));
            }
            "gauge"
        }
        ChartType::Kpi => {
            put(b, "Values", &enc.y, &mut roles, &mut used);
            "card"
        }
        ChartType::Combo => {
            put(b, "Category", &enc.x, &mut roles, &mut used);
            put(b, "Y", &enc.y, &mut roles, &mut used);
            put(b, "Y2", &enc.size, &mut roles, &mut used);
            "lineClusteredColumnComboChart"
        }
        ChartType::Treemap => {
            put(b, "Group", &enc.x, &mut roles, &mut used);
            put(b, "Values", &enc.y, &mut roles, &mut used);
            "treemap"
        }
        ChartType::Waterfall => {
            put(b, "Category", &enc.x, &mut roles, &mut used);
            put(b, "Y", &enc.y, &mut roles, &mut used);
            "waterfallChart"
        }
        ChartType::Boxplot => {
            b.warn(format!(
                "box plot '{}' became a column chart of totals; Power BI has no built-in box plot (add one from AppSource)",
                visual.id
            ));
            put(b, "Category", &enc.x, &mut roles, &mut used);
            put(b, "Y", &enc.y, &mut roles, &mut used);
            "clusteredColumnChart"
        }
        ChartType::Scatter => {
            put(b, "X", &enc.x, &mut roles, &mut used);
            put(b, "Y", &enc.y, &mut roles, &mut used);
            put(b, "Size", &enc.size, &mut roles, &mut used);
            put(b, "Series", &enc.color, &mut roles, &mut used);
            for d in &visual.dimensions {
                put(b, "Category", &Some(d.clone()), &mut roles, &mut used);
            }
            for m in &visual.measures {
                put(b, "Y", &Some(m.output_name()), &mut roles, &mut used);
            }
            "scatterChart"
        }
        ChartType::Table => {
            for d in &visual.dimensions {
                put(b, "Values", &Some(d.clone()), &mut roles, &mut used);
            }
            for m in &visual.measures {
                put(b, "Values", &Some(m.output_name()), &mut roles, &mut used);
            }
            "tableEx"
        }
        ChartType::Map if enc.y.is_some() && !is_measure(&enc.y) => {
            put(b, "Longitude", &enc.x, &mut roles, &mut used);
            put(b, "Latitude", &enc.y, &mut roles, &mut used);
            put(b, "Size", &enc.size, &mut roles, &mut used);
            if !is_measure(&enc.color) {
                put(b, "Category", &enc.color, &mut roles, &mut used);
            }
            "map"
        }
        ChartType::Map if enc.x.as_deref() != Some("geom") => {
            // Countries by name or code: Power BI's filled map geocodes them.
            put(b, "Category", &enc.x, &mut roles, &mut used);
            if let Some(colour) = enc.color.as_deref().filter(|_| is_measure(&enc.color)) {
                // A filled map has no colour well: the measure is a tooltip, and the colour
                // scale is a gradient fill rule on it, as Power BI saves conditional formatting.
                put(b, "Tooltips", &enc.color, &mut roles, &mut used);
                objects = Some(gradient_fill(&field(b, colour)));
            } else {
                put(b, "Series", &enc.color, &mut roles, &mut used);
            }
            "filledMap"
        }
        ChartType::Map => {
            b.warn(format!(
                "map '{}' draws shapes from a geo file, which Power BI cannot read from a field; it became a table",
                visual.id
            ));
            put(b, "Values", &enc.color, &mut roles, &mut used);
            for d in &visual.dimensions {
                if Some(d) != enc.x.as_ref() {
                    put(b, "Values", &Some(d.clone()), &mut roles, &mut used);
                }
            }
            for m in &visual.measures {
                put(b, "Values", &Some(m.output_name()), &mut roles, &mut used);
            }
            "tableEx"
        }
        ChartType::Heatmap => {
            b.warn(format!(
                "heatmap '{}' became a matrix; add conditional formatting in Power BI for the colors",
                visual.id
            ));
            put(b, "Rows", &enc.y, &mut roles, &mut used);
            put(b, "Columns", &enc.x, &mut roles, &mut used);
            put(b, "Values", &enc.color, &mut roles, &mut used);
            for d in &visual.dimensions {
                put(b, "Rows", &Some(d.clone()), &mut roles, &mut used);
            }
            for m in &visual.measures {
                put(b, "Values", &Some(m.output_name()), &mut roles, &mut used);
            }
            "pivotTable"
        }
    };
    if roles.is_empty() {
        b.warn(format!(
            "visual '{}' has no fields and was skipped",
            visual.id
        ));
        return None;
    }

    let mut filters = Vec::new();
    for f in &visual.filters {
        let mut values = Vec::new();
        let mut skip = false;
        for v in &f.values {
            match param_default(b.report, v) {
                Some(Some(default)) => values.push(default),
                Some(None) => skip = true,
                None => values.push(v.clone()),
            }
        }
        if skip {
            b.warn(format!(
                "the filter on '{}' in '{}' uses a parameter without a default and was skipped",
                f.field, visual.id
            ));
            continue;
        }
        if f.values
            .iter()
            .any(|v| dv_core::param_ref(v).ok().flatten().is_some())
        {
            b.warn(format!(
                "the parameter in the filter on '{}' in '{}' was replaced by its default value",
                f.field, visual.id
            ));
        }
        let field_ref = match f.scope {
            FilterScope::Row => FieldRef::Column {
                table: b.field_table(dataset, &f.field),
                column: f.field.clone(),
            },
            FilterScope::Aggregate => field(b, &f.field),
        };
        filters.push(FilterSpec {
            field: field_ref,
            op: f.op,
            values,
        });
    }
    if visual.limit.is_some() {
        b.warn(format!("the row limit of '{}' was not exported", visual.id));
    }
    let sort = visual
        .sort
        .as_ref()
        .map(|s| (field(b, &s.by), s.direction == SortDirection::Desc));

    Some(VisualSpec {
        name: sanitize(&visual.id),
        visual_type: visual_type.to_string(),
        title: Some(visual.title.clone()),
        roles,
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 300.0,
        filters,
        sort,
        objects,
    })
}

/// Viridis' ends and middle, as Davilize colours a map by a measure. The middle keeps Power
/// BI's fade from going through brown between purple and yellow.
const GRADIENT_MIN: &str = "#440154";
const GRADIENT_MID: &str = "#21918c";
const GRADIENT_MAX: &str = "#fde725";

/// Fill colours by a measure on a three-colour scale, for every data point: the `dataPoint`
/// object Power BI writes for Fill colors > fx > Gradient with a middle colour.
fn gradient_fill(measure: &FieldRef) -> serde_json::Value {
    let literal = |text: &str| serde_json::json!({ "Literal": { "Value": format!("'{text}'") } });
    serde_json::json!({
        "dataPoint": [{
            "properties": {
                "fill": { "solid": { "color": { "expr": { "FillRule": {
                    "Input": crate::powerbi::layout::field_json(measure),
                    "FillRule": { "linearGradient3": {
                        "min": { "color": literal(GRADIENT_MIN) },
                        "mid": { "color": literal(GRADIENT_MID) },
                        "max": { "color": literal(GRADIENT_MAX) },
                        "nullColoringStrategy": { "strategy": literal("noColor") },
                    } },
                } } } } },
            },
            "selector": { "data": [{ "dataViewWildcard": { "matchingOption": 1 } }] },
        }]
    })
}

/// The M query of a live table: the dataset's SQL run on the server.
fn live_query(table: &crate::live::LiveTable) -> Vec<String> {
    let m = |s: &str| {
        s.replace('"', "\"\"")
            .replace('\r', "")
            .replace('\n', "#(lf)")
    };
    let target = &table.target;
    let database = match target.kind {
        dv_core::DbKind::Mysql => format!(
            "MySQL.Database(\"{}\", \"{}\", [ReturnSingleDatabase=true])",
            m(&target.address()),
            m(&target.database)
        ),
        _ => format!(
            "PostgreSQL.Database(\"{}\", \"{}\")",
            m(&target.address()),
            m(&target.database)
        ),
    };
    vec![
        "let".to_string(),
        format!("    Database = {database},"),
        // Only the Postgres connector takes options here; MySQL refuses any.
        match target.kind {
            dv_core::DbKind::Postgres => format!(
                "    Source = Value.NativeQuery(Database, \"{}\", null, [EnableFolding=true])",
                m(&table.sql)
            ),
            _ => format!(
                "    Source = Value.NativeQuery(Database, \"{}\")",
                m(&table.sql)
            ),
        },
        "in".to_string(),
        "    Source".to_string(),
    ]
}

fn build<'a>(
    report: &'a Report,
    report_dir: &'a Path,
    snapshot: Option<crate::DatasetColumns<'a>>,
    live: &'a crate::live::LiveTables,
) -> Built {
    let mut b = Builder {
        report,
        report_dir,
        model: Model::default(),
        queries: Vec::new(),
        warnings: Vec::new(),
        dataset_tables: HashMap::new(),
        source_tables: HashMap::new(),
        snapshot,
        live,
    };
    for dataset in &report.datasets {
        b.add_dataset(dataset);
    }
    if !report.parameters.is_empty() {
        b.warn("parameters are not exported as Power BI parameters; their defaults were substituted into filters");
    }

    let mut specs: HashMap<String, VisualSpec> = HashMap::new();
    for visual in &report.visuals {
        if !b.dataset_tables.contains_key(&visual.dataset) {
            b.warn(format!(
                "visual '{}' was skipped because its dataset could not be exported",
                visual.id
            ));
            continue;
        }
        if let Some(spec) = visual_spec(&mut b, visual) {
            specs.insert(visual.id.clone(), spec);
        }
    }

    let mut pages: Vec<PageSpec> = Vec::new();
    let mut placed: HashSet<String> = HashSet::new();
    for dashboard in &report.dashboards {
        pages.push(dashboard_page(&mut b, dashboard, &specs, &mut placed));
    }
    let leftover: Vec<&Visual> = report
        .visuals
        .iter()
        .filter(|v| specs.contains_key(&v.id) && !placed.contains(&v.id))
        .collect();
    if !leftover.is_empty() {
        let name = if pages.is_empty() {
            "Report"
        } else {
            "Other visuals"
        };
        let mut page = PageSpec {
            name: sanitize(name),
            display_name: name.to_string(),
            width: PAGE_WIDTH,
            height: PAGE_MIN_HEIGHT,
            visuals: Vec::new(),
        };
        for (i, v) in leftover.iter().enumerate() {
            let mut spec = specs[&v.id].clone();
            spec.x = 20.0 + (i % 2) as f64 * 620.0;
            spec.y = 20.0 + (i / 2) as f64 * 340.0;
            spec.width = 600.0;
            spec.height = 320.0;
            page.height = page.height.max(spec.y + spec.height + 20.0);
            page.visuals.push(spec);
        }
        pages.push(page);
    }

    Built {
        model: b.model,
        queries: b.queries,
        pages,
        warnings: b.warnings,
    }
}

fn dashboard_page(
    b: &mut Builder<'_>,
    dashboard: &Dashboard,
    specs: &HashMap<String, VisualSpec>,
    placed: &mut HashSet<String>,
) -> PageSpec {
    let rows = dashboard.items.iter().map(|i| i.y + i.h).max().unwrap_or(1);
    let cell_w = PAGE_WIDTH / f64::from(dashboard.columns.max(1));
    let cell_h = f64::from(dashboard.row_height);
    let mut page = PageSpec {
        name: sanitize(&dashboard.id),
        display_name: dashboard.title.clone(),
        width: PAGE_WIDTH,
        height: (f64::from(rows) * cell_h).max(PAGE_MIN_HEIGHT),
        visuals: Vec::new(),
    };
    for item in &dashboard.items {
        let Some(base) = specs.get(&item.visual) else {
            continue;
        };
        placed.insert(item.visual.clone());
        let mut spec = base.clone();
        spec.x = f64::from(item.x) * cell_w;
        spec.y = f64::from(item.y) * cell_h;
        spec.width = f64::from(item.w) * cell_w;
        spec.height = f64::from(item.h) * cell_h;
        let visual = b.report.visuals.iter().find(|v| v.id == item.visual);
        for f in &dashboard.filters {
            let Some(visual) = visual else { continue };
            let table = b.field_table(&visual.dataset, &f.field);
            let known = b
                .model
                .tables
                .iter()
                .find(|t| t.name == table)
                .is_some_and(|t| t.columns.iter().any(|c| c.name == f.field));
            if !known {
                continue;
            }
            // A parameter in a dashboard filter is replaced by its default, as in a
            // visual's own filters.
            let mut values = Vec::new();
            let mut skip = false;
            for v in &f.values {
                match param_default(b.report, v) {
                    Some(Some(default)) => values.push(default),
                    Some(None) => skip = true,
                    None => values.push(v.clone()),
                }
            }
            if skip {
                b.warn(format!(
                    "the filter on '{}' in dashboard '{}' uses a parameter without a default and was skipped",
                    f.field, dashboard.id
                ));
                continue;
            }
            spec.filters.push(FilterSpec {
                field: FieldRef::Column {
                    table,
                    column: f.field.clone(),
                },
                op: f.op,
                values,
            });
        }
        page.visuals.push(spec);
    }
    page
}

// -------------------------------------------------------------- writing

fn write_text(path: &Path, text: &str) -> Result<(), InteropError> {
    if let Some(parent) = path.parent() {
        crate::fsx::create_dir_all(parent).map_err(io_err(parent))?;
    }
    crate::fsx::write(path, text).map_err(io_err(path))
}

fn write_json(path: &Path, value: &Value) -> Result<(), InteropError> {
    let mut text =
        serde_json::to_string_pretty(value).map_err(|e| InteropError::Format(e.to_string()))?;
    text.push('\n');
    write_text(path, &text)
}

pub(crate) fn export_pbip(
    report: &Report,
    report_dir: &Path,
    out: &Path,
    live: &crate::live::LiveTables,
) -> Result<Exported, InteropError> {
    let built = build(report, report_dir, None, live);
    let name = sanitize(&report.name);
    crate::fsx::create_dir_all(out).map_err(io_err(out))?;

    write_json(
        &out.join(format!("{name}.pbip")),
        &json!({
            "version": "1.0",
            "artifacts": [{ "report": { "path": format!("{name}.Report") } }],
            "settings": { "enableAutoRecovery": true },
        }),
    )?;

    let model_dir = out.join(format!("{name}.SemanticModel"));
    write_json(
        &model_dir.join("definition.pbism"),
        &json!({ "version": "4.0", "settings": {} }),
    )?;
    let def = model_dir.join("definition");
    write_text(
        &def.join("database.tmdl"),
        "database\n\tcompatibilityLevel: 1600\n",
    )?;
    write_text(&def.join("model.tmdl"), &tmdl_model(&built.model))?;
    if !built.model.relationships.is_empty() {
        write_text(
            &def.join("relationships.tmdl"),
            &tmdl_relationships(&built.model),
        )?;
    }
    for table in &built.model.tables {
        let query = built
            .queries
            .iter()
            .find(|(t, _)| *t == table.name)
            .map(|(_, q)| q.as_slice());
        write_text(
            &def.join("tables")
                .join(format!("{}.tmdl", sanitize(&table.name))),
            &tmdl_table(table, query),
        )?;
    }

    let report_dir_out = out.join(format!("{name}.Report"));
    write_json(
        &report_dir_out.join("definition.pbir"),
        &json!({
            "version": "4.0",
            "datasetReference": { "byPath": { "path": format!("../{name}.SemanticModel") } },
        }),
    )?;
    let rdef = report_dir_out.join("definition");
    write_json(
        &rdef.join("version.json"),
        &json!({ "$schema": VERSION_SCHEMA, "version": "2.0.0" }),
    )?;
    write_json(
        &rdef.join("report.json"),
        &json!({
            "$schema": REPORT_SCHEMA,
            "themeCollection": { "baseTheme": {
                "name": "CY24SU10",
                "reportVersionAtImport": "5.59",
                "type": "SharedResources",
            } },
            "layoutOptimization": "None",
        }),
    )?;
    write_json(
        &rdef.join("pages").join("pages.json"),
        &json!({
            "$schema": PAGES_SCHEMA,
            "pageOrder": built.pages.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            "activePageName": built.pages.first().map(|p| p.name.clone()),
        }),
    )?;
    for page in &built.pages {
        let page_dir = rdef.join("pages").join(&page.name);
        write_json(
            &page_dir.join("page.json"),
            &json!({
                "$schema": PAGE_SCHEMA,
                "name": page.name,
                "displayName": page.display_name,
                "displayOption": "FitToPage",
                "height": page.height,
                "width": page.width,
            }),
        )?;
        for (z, visual) in page.visuals.iter().enumerate() {
            write_json(
                &page_dir
                    .join("visuals")
                    .join(&visual.name)
                    .join("visual.json"),
                &visual_to_pbir(visual, z as u32),
            )?;
        }
    }
    Ok(Exported {
        files: vec![out.to_path_buf(), out.join(format!("{name}.pbip"))],
        warnings: built.warnings,
    })
}

pub(crate) fn export_pbit(
    report: &Report,
    report_dir: &Path,
    out: &Path,
    live: &crate::live::LiveTables,
) -> Result<Exported, InteropError> {
    write_archive(report, report_dir, out, None, live)
}

/// A `.pbix` whose `DataModel` holds the tables with a snapshot of their CSV data.
pub(crate) fn export_pbix(
    report: &Report,
    report_dir: &Path,
    out: &Path,
    options: &crate::ExportOptions<'_>,
) -> Result<Exported, InteropError> {
    write_archive(
        report,
        report_dir,
        out,
        Some(options),
        &crate::live::LiveTables::new(),
    )
}

#[cfg(feature = "pbix")]
fn pbix_data_model(
    model: &super::Model,
    queries: &[(String, Vec<String>)],
    name: &str,
    values: &std::collections::HashMap<(String, String), Vec<String>>,
) -> Result<Vec<u8>, InteropError> {
    super::datamodel::data_model(model, queries, name, values)
}

#[cfg(not(feature = "pbix"))]
fn pbix_data_model(
    _model: &super::Model,
    _queries: &[(String, Vec<String>)],
    _name: &str,
    _values: &std::collections::HashMap<(String, String), Vec<String>>,
) -> Result<Vec<u8>, InteropError> {
    Err(InteropError::Unsupported(
        "writing a .pbix needs the desktop app or the CLI; export a .pbit or a project folder instead"
            .into(),
    ))
}

fn write_archive(
    report: &Report,
    report_dir: &Path,
    out: &Path,
    pbix: Option<&crate::ExportOptions<'_>>,
    live: &crate::live::LiveTables,
) -> Result<Exported, InteropError> {
    let mut built = build(
        report,
        report_dir,
        pbix.and_then(|o| o.dataset_columns),
        live,
    );
    let layout = serde_json::to_string(&legacy_layout(&built.pages))
        .map_err(|e| InteropError::Format(e.to_string()))?;
    let mut parts: Vec<(&str, Vec<u8>)> = vec![("Version", encode_utf16le("1.28"))];
    if let Some(options) = pbix {
        let mut values = std::collections::HashMap::new();
        for table in &built.model.tables {
            for column in table
                .columns
                .iter()
                .filter(|c| c.expression.is_some() || table.snapshot)
                .filter(|c| !table.key_columns.iter().any(|(n, _)| *n == c.name))
            {
                let Some(compute) = options.column_values else {
                    return Err(InteropError::Format(format!(
                        "table '{}': calculated column '{}' needs an engine to compute its values, which this export was not given",
                        table.name, column.name
                    )));
                };
                let cells = compute(&table.name, &column.name).map_err(|e| {
                    InteropError::Format(format!(
                        "table '{}': calculated column '{}': {e}",
                        table.name, column.name
                    ))
                })?;
                values.insert((table.name.clone(), column.name.clone()), cells);
            }
        }
        // A snapshot table has no file to load: its query holds the rows inline.
        for table in built.model.tables.iter().filter(|t| t.snapshot) {
            let cells: Vec<&Vec<String>> = table
                .columns
                .iter()
                .filter_map(|c| values.get(&(table.name.clone(), c.name.clone())))
                .collect();
            if cells.len() == table.columns.len() {
                built
                    .queries
                    .push((table.name.clone(), snapshot_query(&table.columns, &cells)));
            }
        }
        parts.push((
            "DataModel",
            pbix_data_model(&built.model, &built.queries, &report.name, &values)?,
        ));
    } else {
        parts.push((
            "DataModelSchema",
            encode_utf16le(
                &serde_json::to_string(&schema_json(&built.model, &built.queries))
                    .map_err(|e| InteropError::Format(e.to_string()))?,
            ),
        ));
    }
    parts.push(("Report/Layout", encode_utf16le(&layout)));
    parts.push((
        "Metadata",
        encode_utf16le(
            &json!({ "Version": 5, "AutoCreatedRelationships": [], "FileDescription": report.name })
                .to_string(),
        ),
    ));
    parts.push((
        "Settings",
        encode_utf16le(
            &json!({
                "Version": 4,
                "ReportSettings": {},
                "QueriesSettings": { "TypeDetectionEnabled": true, "RelationshipImportEnabled": true, "Version": "2.126.0" },
            })
            .to_string(),
        ),
    ));
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::fsx::create_dir_all(parent).map_err(io_err(parent))?;
    }
    let file = crate::fsx::create(out).map_err(io_err(out))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let archive_err = |e: zip::result::ZipError| InteropError::Archive(e.to_string());
    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
    );
    for (name, _) in &parts {
        content_types.push_str(&format!(
            "<Override PartName=\"/{name}\" ContentType=\"\" />"
        ));
    }
    content_types.push_str("</Types>");
    zip.start_file("[Content_Types].xml", options)
        .map_err(archive_err)?;
    zip.write_all(content_types.as_bytes())
        .map_err(io_err(out))?;
    for (name, bytes) in &parts {
        let chosen = if *name == "DataModel" {
            stored
        } else {
            options
        };
        zip.start_file(*name, chosen).map_err(archive_err)?;
        zip.write_all(bytes).map_err(io_err(out))?;
    }
    zip.finish().map_err(archive_err)?;
    let mut warnings = built.warnings;
    if pbix.is_some() {
        warnings.push(
            "the .pbix holds a snapshot of the CSV data; refresh it in Power BI Desktop to pick up changes".into(),
        );
    }
    Ok(Exported {
        files: vec![out.to_path_buf()],
        warnings,
    })
}
