//! Vega-Lite specs for each chart type. Pure functions: a [`Table`] and the
//! visual's encodings in, JSON out. Data is embedded as the (already aggregated
//! or capped) rows of the table.

use dv_core::{ChartOptions, ChartType, LegendPosition, Stack, Visual};
use serde_json::{Map, Value, json};

use crate::table::Cell;
use crate::{Channels, Field, Kind, RenderError, Table, required};

pub const SCHEMA: &str = "https://vega.github.io/schema/vega-lite/v6.json";
const WIDTH: u32 = 640;
const HEIGHT: u32 = 400;
/// Name of the row-index field added to table specs so rows keep their order.
const ROW_FIELD: &str = "__row";

/// Builds the Vega-Lite spec for a visual. `notes` go in the chart subtitle.
pub fn build_spec(visual: &Visual, table: &Table, notes: &[String]) -> Result<Value, RenderError> {
    let channels = Channels::resolve(&visual.id, &visual.encodings, table)?;
    let title = title_value(&visual.title, notes);
    match visual.chart {
        ChartType::Bar => bar(visual, table, &channels, title),
        ChartType::Line => line(visual, table, &channels, title, false),
        ChartType::Area => line(visual, table, &channels, title, true),
        ChartType::Scatter => scatter(visual, table, &channels, title),
        ChartType::Heatmap => heatmap(visual, table, &channels, title),
        ChartType::Pie => pie(visual, table, &channels, title),
        ChartType::Kpi => kpi(visual, table, &channels, title),
        ChartType::Histogram => histogram(visual, table, &channels, title),
        ChartType::Table => Ok(grid(table, title)),
    }
    .map(|spec| with_legend(spec, &visual.options))
    .map(|spec| with_meta(spec, visual))
}

/// Records the chart type and its fields in `usermeta`, which Vega-Lite ignores. The app reads
/// it to describe the chart and to show it as a table, whatever marks and layers drew it.
fn with_meta(mut spec: Value, visual: &Visual) -> Value {
    if let Some(map) = spec.as_object_mut() {
        let chart = serde_json::to_value(visual.chart).unwrap_or(Value::Null);
        let e = &visual.encodings;
        map.insert(
            "usermeta".into(),
            json!({"chart": chart, "x": e.x, "y": e.y, "color": e.color, "size": e.size}),
        );
    }
    spec
}

/// Moves or hides the legend, as the chart's options ask.
fn with_legend(mut spec: Value, options: &ChartOptions) -> Value {
    let hide = match options.legend {
        Some(LegendPosition::Bottom) => false,
        Some(LegendPosition::None) => true,
        _ => return spec,
    };
    if let Some(config) = spec.get_mut("config").and_then(Value::as_object_mut) {
        let entry = config.entry("legend").or_insert_with(|| json!({}));
        if let Some(map) = entry.as_object_mut() {
            if hide {
                map.insert("disable".into(), json!(true));
            } else {
                map.insert("orient".into(), json!("bottom"));
            }
        }
    }
    spec
}

/// The value encoding's `stack` for a chart with a Color series.
fn stack_value(options: &ChartOptions) -> Value {
    match options.stack() {
        Stack::Stacked => json!("zero"),
        Stack::Grouped => Value::Null,
        Stack::Percent => json!("normalize"),
    }
}

fn title_value(title: &str, notes: &[String]) -> Value {
    if notes.is_empty() {
        json!(title)
    } else {
        json!({"text": title, "subtitle": notes.join(" | ")})
    }
}

/// Top-level spec skeleton with the embedded data.
fn base(title: Value, data: Value) -> Map<String, Value> {
    let mut spec = Map::new();
    spec.insert("$schema".into(), json!(SCHEMA));
    // Vega-Lite turns `description` into the chart's accessible name (aria-label).
    let description = title
        .get("text")
        .unwrap_or(&title)
        .as_str()
        .map(str::to_owned);
    if let Some(description) = description {
        spec.insert("description".into(), json!(description));
    }
    spec.insert("title".into(), title);
    spec.insert("data".into(), json!({ "values": data }));
    spec.insert("width".into(), json!(WIDTH));
    spec.insert("height".into(), json!(HEIGHT));
    spec.insert("config".into(), crate::style::chart_config());
    spec
}

/// Marker shape per series, so line and scatter series differ by shape as well as
/// colour. Only category colours get shapes; a numeric colour scale keeps circles.
/// The shape range is keyed to series position, so series past the palette keep a
/// distinct shape (see `style::series_shape`).
fn shape_encoding(color: &Field) -> Option<Value> {
    if !matches!(color.kind, Kind::Nominal) {
        return None;
    }
    Some(json!({
        "field": color.name,
        "type": "nominal",
        "scale": {"range": crate::style::shape_range()}
    }))
}

/// Encoding for a field, typed by its column kind.
fn encode(field: &Field) -> Value {
    json!({"field": field.name, "type": field.kind.vega_type()})
}

/// Encoding for a categorical axis: keeps the query's order instead of sorting.
fn encode_axis(field: &Field) -> Value {
    match field.kind {
        Kind::Nominal => json!({"field": field.name, "type": "nominal", "sort": null}),
        _ => encode(field),
    }
}

fn bar(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "bar", "x", &channels.x)?;
    let y = required(&visual.id, "bar", "y", &channels.y)?;
    let options = &visual.options;
    // Horizontal bars swap the channels: categories down the side, values across.
    let (category_channel, value_channel, offset_channel) = if options.horizontal() {
        ("y", "x", "yOffset")
    } else {
        ("x", "y", "xOffset")
    };
    let mut value = encode(&y);
    let mut encoding = Map::new();
    encoding.insert(category_channel.into(), encode_axis(&x));
    if let Some(color) = &channels.color {
        encoding.insert("color".into(), encode(color));
        value["stack"] = stack_value(options);
        if options.stack() == Stack::Grouped {
            encoding.insert(offset_channel.into(), json!({"field": color.name}));
        }
        if options.stack() == Stack::Percent {
            value["axis"] = json!({"format": ".0%"});
        }
    }
    encoding.insert(value_channel.into(), value);
    let mut spec = base(title, rows_json(table, false));
    spec.insert("encoding".into(), Value::Object(encoding));
    if options.labels && !(channels.color.is_some() && options.stack() != Stack::Grouped) {
        // A text layer with each bar's value at its end (not on stacked bars, where they would overlap).
        let (align, baseline, dx, dy) = if options.horizontal() {
            ("left", "middle", 3, 0)
        } else {
            ("center", "bottom", 0, -3)
        };
        spec.insert(
            "layer".into(),
            json!([
                {"mark": {"type": "bar", "tooltip": true}},
                {"mark": {"type": "text", "align": align, "baseline": baseline, "dx": dx, "dy": dy},
                 "encoding": {"text": {"field": y.name, "type": "quantitative", "format": ",.4~g"}}}
            ]),
        );
    } else {
        spec.insert("mark".into(), json!({"type": "bar", "tooltip": true}));
    }
    Ok(Value::Object(spec))
}

/// A line chart, or with `area` the area under it filled (stacked when there is a Color series).
fn line(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
    area: bool,
) -> Result<Value, RenderError> {
    let kind = if area { "area" } else { "line" };
    let x = required(&visual.id, kind, "x", &channels.x)?;
    let y = required(&visual.id, kind, "y", &channels.y)?;
    let options = &visual.options;
    let mut encoding = Map::new();
    encoding.insert("x".into(), encode_axis(&x));
    let mut value = encode(&y);
    if area && channels.color.is_some() {
        if options.stack() == Stack::Percent {
            value["stack"] = json!("normalize");
            value["axis"] = json!({"format": ".0%"});
        } else {
            value["stack"] = json!("zero");
        }
    }
    encoding.insert("y".into(), value);
    if let Some(color) = &channels.color {
        encoding.insert("color".into(), encode(color));
    }
    if !area {
        if let Some(shape) = channels.color.as_ref().and_then(shape_encoding) {
            encoding.insert("shape".into(), shape);
        }
    }
    let mut mark = json!({"type": kind, "tooltip": true});
    if area {
        mark["line"] = json!(true);
        mark["opacity"] = json!(0.75);
    } else {
        mark["point"] = json!(!options.hide_points);
    }
    if options.smooth {
        mark["interpolate"] = json!("monotone");
    }
    let mut spec = base(title, rows_json(table, false));
    spec.insert("mark".into(), mark);
    spec.insert("encoding".into(), Value::Object(encoding));
    Ok(Value::Object(spec))
}

fn scatter(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "scatter", "x", &channels.x)?;
    let y = required(&visual.id, "scatter", "y", &channels.y)?;
    let mut encoding = Map::new();
    encoding.insert("x".into(), encode(&x));
    encoding.insert("y".into(), encode(&y));
    if let Some(color) = &channels.color {
        encoding.insert("color".into(), encode(color));
    }
    if let Some(size) = &channels.size {
        encoding.insert("size".into(), encode(size));
    }
    if let Some(shape) = channels.color.as_ref().and_then(shape_encoding) {
        encoding.insert("shape".into(), shape);
    }
    let mut spec = base(title, rows_json(table, false));
    spec.insert(
        "mark".into(),
        json!({"type": "point", "filled": true, "tooltip": true}),
    );
    spec.insert("encoding".into(), Value::Object(encoding));
    Ok(Value::Object(spec))
}

fn heatmap(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "heatmap", "x", &channels.x)?;
    let y = required(&visual.id, "heatmap", "y", &channels.y)?;
    let color = required(&visual.id, "heatmap", "color", &channels.color)?;
    let mut encoding = Map::new();
    encoding.insert("x".into(), encode_axis(&x));
    encoding.insert("y".into(), encode_axis(&y));
    encoding.insert(
        "color".into(),
        json!({
            "field": color.name,
            "type": "quantitative",
            "scale": {"scheme": "viridis"}
        }),
    );
    let mut spec = base(title, rows_json(table, false));
    spec.insert("mark".into(), json!({"type": "rect", "tooltip": true}));
    spec.insert("encoding".into(), Value::Object(encoding));
    Ok(Value::Object(spec))
}

/// Most slices a pie shows; the smallest of the rest are added up as "Other".
pub const PIE_SLICES: usize = 6;

/// A pie (or donut): one slice per category on x, sized by the measure on y. Categories past
/// [`PIE_SLICES`] are summed into one "Other" slice, as thin slices cannot be read.
fn pie(visual: &Visual, table: &Table, channels: &Channels, title: Value) -> Result<Value, RenderError> {
    let x = required(&visual.id, "pie", "x", &channels.x)?;
    let y = required(&visual.id, "pie", "y", &channels.y)?;
    let mut spec = base(title, rows_json(table, false));
    spec.insert("width".into(), json!(HEIGHT));
    let slice = format!(
        "datum.__rank <= {PIE_SLICES} ? datum[{}] : \"Other\"",
        js_string(&x.name)
    );
    spec.insert(
        "transform".into(),
        json!([
            {"window": [{"op": "row_number", "as": "__rank"}], "sort": [{"field": y.name, "order": "descending"}]},
            {"calculate": slice, "as": "__slice"},
            {"aggregate": [{"op": "sum", "field": y.name, "as": y.name}], "groupby": ["__slice"]}
        ]),
    );
    let mut mark = json!({"type": "arc", "tooltip": true, "stroke": "#ffffff", "strokeWidth": 1});
    if visual.options.donut {
        mark["innerRadius"] = json!(HEIGHT / 4);
    }
    spec.insert("mark".into(), mark);
    spec.insert(
        "encoding".into(),
        json!({
            "theta": {"field": y.name, "type": "quantitative", "stack": true},
            "color": {"field": "__slice", "type": "nominal", "title": x.name, "sort": {"field": y.name, "order": "descending"}},
            "order": {"field": y.name, "type": "quantitative", "sort": "descending"}
        }),
    );
    Ok(Value::Object(spec))
}

/// A KPI card: the measure on y as one large number, with its name under it. With several
/// rows (a field was left on Columns), the first row is shown.
fn kpi(visual: &Visual, table: &Table, channels: &Channels, title: Value) -> Result<Value, RenderError> {
    let y = required(&visual.id, "KPI", "y", &channels.y)?;
    let mut spec = base(title, rows_json(table, false));
    spec.insert("height".into(), json!(160));
    spec.insert(
        "transform".into(),
        json!([{"window": [{"op": "row_number", "as": "__n"}]}, {"filter": "datum.__n == 1"}]),
    );
    spec.insert(
        "layer".into(),
        json!([
            {"mark": {"type": "text", "fontSize": 56, "fontWeight": "bold", "baseline": "middle", "tooltip": true},
             "encoding": {"text": {"field": y.name, "type": "quantitative", "format": ",.4~f"}}},
            {"mark": {"type": "text", "fontSize": 14, "dy": 48, "opacity": 0.7},
             "encoding": {"text": {"value": y.name}}}
        ]),
    );
    Ok(Value::Object(spec))
}

/// A histogram: the numeric field on x binned, and the row counts on y added up per bin.
/// The query groups by the exact value, so one row per distinct value is shipped, not every row.
fn histogram(visual: &Visual, table: &Table, channels: &Channels, title: Value) -> Result<Value, RenderError> {
    let x = required(&visual.id, "histogram", "x", &channels.x)?;
    let y = required(&visual.id, "histogram", "y", &channels.y)?;
    let mut spec = base(title, rows_json(table, false));
    spec.insert("mark".into(), json!({"type": "bar", "tooltip": true, "binSpacing": 1}));
    spec.insert(
        "encoding".into(),
        json!({
            "x": {"field": x.name, "type": "quantitative", "bin": {"maxbins": visual.options.bins()}},
            "y": {"field": y.name, "type": "quantitative", "aggregate": "sum", "title": "Number of rows"}
        }),
    );
    Ok(Value::Object(spec))
}

/// A string literal for a Vega expression (JSON string syntax is valid there).
fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

/// Table as a grid: one Vega-Lite column facet per result column, each listing
/// its values top to bottom with `text` marks. Vega-Lite has no native table.
fn grid(table: &Table, title: Value) -> Value {
    let names: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
    let mut spec = Map::new();
    spec.insert("$schema".into(), json!(SCHEMA));
    spec.insert("title".into(), title);
    spec.insert("data".into(), json!({ "values": rows_json(table, true) }));
    spec.insert("repeat".into(), json!({ "column": names }));
    spec.insert(
        "spec".into(),
        json!({
            "width": 160,
            "height": {"step": 18},
            "mark": {"type": "text", "align": "left", "baseline": "middle"},
            "encoding": {
                "y": {"field": ROW_FIELD, "type": "ordinal", "axis": null, "sort": "ascending"},
                "x": {"value": 0},
                "text": {"field": {"repeat": "column"}, "type": "nominal"}
            }
        }),
    );
    Value::Object(spec)
}

/// Rows as JSON objects keyed by column name. With `row_index`, adds `__row`.
fn rows_json(table: &Table, row_index: bool) -> Value {
    let rows = table
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let mut object = Map::new();
            if row_index {
                object.insert(ROW_FIELD.into(), json!(index));
            }
            for (column, cell) in table.columns.iter().zip(row) {
                object.insert(column.name.clone(), cell_json(cell));
            }
            Value::Object(object)
        })
        .collect();
    Value::Array(rows)
}

/// JSON for one cell. Non-finite numbers were already turned into `Null`.
pub(crate) fn cell_json(cell: &Cell) -> Value {
    match cell {
        Cell::Null => Value::Null,
        Cell::Number(n) => json!(n),
        Cell::Bool(b) => json!(b),
        Cell::Text(s) => json!(s),
        Cell::Time { text, .. } => json!(text),
    }
}
