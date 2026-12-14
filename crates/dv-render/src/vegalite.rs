//! Vega-Lite specs for each chart type. Pure functions: a [`Table`] and the
//! visual's encodings in, JSON out. Data is embedded as the (already aggregated
//! or capped) rows of the table.

use dv_core::{ChartOptions, ChartType, LegendPosition, NumberFormat, Stack, Visual};
use serde_json::{Map, Value, json};

use crate::table::Cell;
use crate::{Channels, Field, Kind, RenderError, Table, numfmt, required, world};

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
        ChartType::Combo => combo(visual, table, &channels, title),
        ChartType::Boxplot => boxplot(visual, table, &channels, title),
        ChartType::Treemap => treemap(visual, table, &channels, title),
        ChartType::Waterfall => waterfall(visual, table, &channels, title),
        ChartType::Map => map(visual, table, &channels, title),
    }
    .map(|spec| with_legend(spec, &visual.options))
    .map(|spec| with_formats(spec, visual, table))
    .map(with_short_axes)
    .map(|spec| with_labels(spec, table))
    .map(|spec| with_meta(spec, visual, table))
}

/// Writes a chart's numbers as its fields' formats ask: axis and legend labels, text marks and
/// tooltips. Vega's own formats know one currency and "G" for billions, so the labels are
/// expressions instead (see [`numfmt::expr`]). The embedded rows keep the plain numbers.
fn with_formats(mut spec: Value, visual: &Visual, table: &Table) -> Value {
    struct Shown<'a> {
        field: &'a str,
        format: &'a NumberFormat,
        /// The calculated field holding the value as text.
        text: String,
    }
    let shown: Vec<Shown> = table
        .columns
        .iter()
        .enumerate()
        .filter_map(|(i, column)| {
            Some(Shown {
                field: &column.name,
                format: column.format.as_ref()?,
                text: format!("__text{i}"),
            })
        })
        .collect();
    if shown.is_empty() {
        return spec;
    }
    let is_grid = visual.chart == ChartType::Table;
    // A map's rows are in its last layer; every other chart has them at the top.
    let root = if visual.chart == ChartType::Map {
        spec["layer"].as_array_mut().and_then(|l| l.last_mut())
    } else {
        Some(&mut spec)
    };
    let Some(root) = root.and_then(Value::as_object_mut) else {
        return spec;
    };
    let transform = root.entry("transform").or_insert_with(|| json!([]));
    for s in &shown {
        let value = format!("datum[{}]", js_string(s.field));
        // A table's columns are repeated by name, so there the text takes the number's place.
        let name = if is_grid { s.field } else { &s.text };
        if let Some(list) = transform.as_array_mut() {
            list.push(json!({"calculate": numfmt::expr(s.format, &value, false), "as": name}));
        }
    }
    if is_grid {
        return spec;
    }

    let y = visual.encodings.y.as_deref();
    let find = |field: &str| {
        // A waterfall's bars start where the last one ended, in the measure's unit.
        let field = if field == "__start" { y? } else { field };
        shown.iter().find(|s| s.field == field)
    };
    let tooltip = |existing: Option<&Value>| -> Value {
        let listed: Vec<Value> = match existing.and_then(Value::as_array) {
            Some(list) => list.clone(),
            None => {
                let e = &visual.encodings;
                let mut names: Vec<&str> = Vec::new();
                for name in [&e.x, &e.y, &e.color, &e.size].into_iter().flatten() {
                    if !names.contains(&name.as_str()) {
                        names.push(name);
                    }
                }
                names
                    .into_iter()
                    .filter_map(|name| {
                        let column = table.columns.iter().find(|c| c.name == name)?;
                        Some(match visual.chart {
                            // A pie adds its small slices up, so its names are worked out.
                            ChartType::Pie if e.x.as_deref() == Some(name) => {
                                json!({"field": "__slice", "type": "nominal", "title": name})
                            }
                            ChartType::Pie if e.y.as_deref() != Some(name) => return None,
                            _ => json!({"field": name, "type": column.kind.vega_type()}),
                        })
                    })
                    .collect()
            }
        };
        listed
            .into_iter()
            .map(|entry| match entry["field"].as_str().and_then(find) {
                Some(s) => json!({"field": s.text, "type": "nominal", "title": s.field}),
                None => entry,
            })
            .collect()
    };
    // Box plots and histograms describe groups of rows, and a KPI's text is its own label.
    let describes_rows = !matches!(
        visual.chart,
        ChartType::Boxplot | ChartType::Histogram | ChartType::Kpi
    );

    let apply = |encoding: &mut Map<String, Value>| {
        for (channel, guide) in [
            ("x", "axis"),
            ("y", "axis"),
            ("color", "legend"),
            ("size", "legend"),
        ] {
            let Some(def) = encoding.get_mut(channel) else {
                continue;
            };
            let Some(s) = def["field"].as_str().and_then(find) else {
                continue;
            };
            // No axis to label, or one in percent of the whole.
            let labels = &def[guide];
            if (def.get(guide).is_some() && labels.is_null()) || labels.get("format").is_some() {
                continue;
            }
            def[guide]["labelExpr"] = json!(numfmt::expr(s.format, "datum.value", true));
        }
        if let Some(def) = encoding.get_mut("text")
            && let Some(s) = def["field"].as_str().and_then(find)
        {
            *def = json!({"field": s.text, "type": "nominal"});
        }
    };
    let shared = match root.get_mut("encoding").and_then(Value::as_object_mut) {
        Some(encoding) => {
            apply(encoding);
            if describes_rows {
                let list = tooltip(encoding.get("tooltip"));
                encoding.insert("tooltip".into(), list);
            }
            true
        }
        None => false,
    };
    for layer in root
        .get_mut("layer")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let described = layer["mark"].get("tooltip").is_some();
        if let Some(encoding) = layer.get_mut("encoding").and_then(Value::as_object_mut) {
            apply(encoding);
            if described && describes_rows && !shared {
                encoding.insert("tooltip".into(), tooltip(None));
            }
        }
    }
    spec
}

/// Runs `edit` on the spec's encodings: its own and each layer's.
fn each_encoding(spec: &mut Value, edit: &mut impl FnMut(&mut Map<String, Value>)) {
    if let Some(encoding) = spec.get_mut("encoding").and_then(Value::as_object_mut) {
        edit(encoding);
    }
    for layer in spec
        .get_mut("layer")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        each_encoding(layer, edit);
    }
}

/// Shortens large numbers on axes and legends ("2B") whose field has no format of its own.
/// Smaller ones keep the labels Vega gives them.
fn with_short_axes(mut spec: Value) -> Value {
    let short = numfmt::expr(&NumberFormat::default(), "datum.value", true);
    let label = format!(
        "abs(datum.value) >= {} ? ({short}) : datum.label",
        numfmt::AXIS_SHORT_FROM
    );
    each_encoding(&mut spec, &mut |encoding| {
        for (channel, guide) in [
            ("x", "axis"),
            ("y", "axis"),
            ("color", "legend"),
            ("size", "legend"),
        ] {
            let Some(def) = encoding.get_mut(channel) else {
                continue;
            };
            let hidden = def.get(guide).is_some_and(Value::is_null);
            let written = def
                .get(guide)
                .is_some_and(|g| g.get("format").is_some() || g.get("labelExpr").is_some());
            if def["type"] == "quantitative" && !hidden && !written {
                def[guide]["labelExpr"] = json!(label);
            }
        }
    });
    spec
}

/// Titles axes, legends and tooltips with the columns' labels. Titles set to something else
/// ("Number of rows", or none) stay.
fn with_labels(mut spec: Value, table: &Table) -> Value {
    fn label<'a>(table: &'a Table, name: &Value) -> Option<&'a str> {
        let name = name.as_str()?;
        let column = table.columns.iter().find(|c| c.name == name)?;
        Some(&column.label)
    }
    fn titled(table: &Table, def: &mut Value) {
        let Some(map) = def.as_object_mut() else {
            return;
        };
        if let Some(axis) = map.get_mut("axis").and_then(Value::as_object_mut)
            && let Some(text) = axis.get("title").and_then(|t| label(table, t))
        {
            axis.insert("title".into(), json!(text));
        }
        let source = map.get("title").or_else(|| map.get("field"));
        if let Some(text) = source.and_then(|s| label(table, s)) {
            map.insert("title".into(), json!(text));
        }
    }
    each_encoding(&mut spec, &mut |encoding| {
        for def in encoding.values_mut() {
            match def.as_array_mut() {
                Some(list) => list.iter_mut().for_each(|d| titled(table, d)),
                None => titled(table, def),
            }
        }
    });
    spec
}

/// Records the chart type and its fields in `usermeta`, which Vega-Lite ignores. The app reads
/// it to describe the chart and to show it as a table, whatever marks and layers drew it.
fn with_meta(mut spec: Value, visual: &Visual, table: &Table) -> Value {
    if let Some(map) = spec.as_object_mut() {
        let chart = serde_json::to_value(visual.chart).unwrap_or(Value::Null);
        let e = &visual.encodings;
        map.insert(
            "usermeta".into(),
            json!({"chart": chart, "x": e.x, "y": e.y, "color": e.color, "size": e.size}),
        );
        let formats: Map<String, Value> = table
            .columns
            .iter()
            .filter_map(|c| Some((c.name.clone(), json!(c.format.as_ref()?))))
            .collect();
        if !formats.is_empty() {
            map["usermeta"]["formats"] = Value::Object(formats);
        }
        map["usermeta"]["labels"] = table
            .columns
            .iter()
            .map(|c| (c.name.clone(), json!(c.label)))
            .collect::<Map<_, _>>()
            .into();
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
    if !area && let Some(shape) = channels.color.as_ref().and_then(shape_encoding) {
        encoding.insert("shape".into(), shape);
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
fn pie(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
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

/// Bars for the measure on y and a line for the measure on size, by the category on x. The
/// line gets its own axis on the right, as the two measures are often on different scales.
fn combo(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "combo", "x", &channels.x)?;
    let y = required(&visual.id, "combo", "y", &channels.y)?;
    let line = required(&visual.id, "combo", "size", &channels.size)?;
    let mut spec = base(title, rows_json(table, false));
    let line_colour = COMBO_LINE;
    spec.insert("encoding".into(), json!({"x": encode_axis(&x)}));
    spec.insert(
        "layer".into(),
        json!([
            {"mark": {"type": "bar", "tooltip": true, "color": COMBO_BARS},
             "encoding": {"y": {"field": y.name, "type": "quantitative", "axis": {"title": y.name}}}},
            {"mark": {"type": "line", "point": true, "tooltip": true, "color": line_colour, "interpolate": if visual.options.smooth { "monotone" } else { "linear" }},
             "encoding": {"y": {"field": line.name, "type": "quantitative",
                                "axis": {"title": line.name, "orient": "right", "titleColor": line_colour}}}}
        ]),
    );
    spec.insert("resolve".into(), json!({"scale": {"y": "independent"}}));
    Ok(Value::Object(spec))
}

/// A combo chart's colours: blue bars and an orange line, so the two measures stand apart.
pub(crate) const COMBO_BARS: &str = crate::style::PALETTE[1];
pub(crate) const COMBO_LINE: &str = crate::style::PALETTE[0];

/// A box plot of the raw values on y, one box per category on x (or one box without it).
fn boxplot(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let y = required(&visual.id, "box plot", "y", &channels.y)?;
    let mut encoding = Map::new();
    if let Some(x) = &channels.x {
        encoding.insert("x".into(), encode_axis(x));
    }
    encoding.insert(
        "y".into(),
        json!({"field": y.name, "type": "quantitative", "scale": {"zero": false}}),
    );
    let mut spec = base(title, rows_json(table, false));
    // Grey whiskers and outliers read on light and dark backgrounds alike.
    spec.insert(
        "mark".into(),
        json!({"type": "boxplot", "extent": 1.5, "size": 36, "tooltip": true,
               "rule": {"color": "#9aa5b1"}, "ticks": {"color": "#9aa5b1"}, "outliers": {"color": "#9aa5b1"}}),
    );
    spec.insert("encoding".into(), Value::Object(encoding));
    Ok(Value::Object(spec))
}

/// How wide a treemap is for its height, when laying out its tiles.
pub(crate) const TREEMAP_ASPECT: f64 = WIDTH as f64 / HEIGHT as f64;

/// A treemap: one rectangle per category on x, sized by the measure on y. Vega-Lite has no
/// treemap layout, so the tiles are worked out here and drawn as rectangles on a 0–1 grid.
fn treemap(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "treemap", "x", &channels.x)?;
    let y = required(&visual.id, "treemap", "y", &channels.y)?;
    let values: Vec<f64> = table
        .rows
        .iter()
        .map(|row| {
            crate::layout::number(table.column_index(&y.name).and_then(|i| row.get(i)))
                .unwrap_or(0.0)
        })
        .collect();
    let Value::Array(mut rows) = rows_json(table, false) else {
        unreachable!()
    };
    let tiles = crate::layout::treemap(&values, TREEMAP_ASPECT);
    let mut drawn = Vec::new();
    for tile in tiles {
        let mut row = rows[tile.index].take();
        if let Some(map) = row.as_object_mut() {
            map.insert("__x0".into(), json!(tile.x0));
            map.insert("__x1".into(), json!(tile.x1));
            map.insert("__y0".into(), json!(tile.y0));
            map.insert("__y1".into(), json!(tile.y1));
            map.insert("__xm".into(), json!((tile.x0 + tile.x1) / 2.0));
            map.insert("__ym".into(), json!((tile.y0 + tile.y1) / 2.0));
            map.insert(
                "__area".into(),
                json!((tile.x1 - tile.x0) * (tile.y1 - tile.y0)),
            );
        }
        drawn.push(row);
    }
    rows.clear();
    let mut spec = base(title, Value::Array(drawn));
    let unit = |field: &str, reverse: bool| json!({"field": field, "type": "quantitative", "axis": null, "scale": {"domain": [0, 1], "nice": false, "reverse": reverse}});
    spec.insert(
        "layer".into(),
        json!([
            {"mark": {"type": "rect", "tooltip": true, "stroke": "#ffffff", "strokeWidth": 2},
             "encoding": {
                "tooltip": [{"field": x.name, "type": "nominal"}, {"field": y.name, "type": "quantitative"}],
                "x": unit("__x0", false), "x2": {"field": "__x1"},
                "y": unit("__y0", true), "y2": {"field": "__y1"},
                "color": {"field": x.name, "type": "nominal", "legend": null, "sort": null}}},
            {"transform": [{"filter": "datum.__area > 0.015"}],
             "mark": {"type": "text", "color": "#ffffff", "fontWeight": "bold", "limit": 120},
             "encoding": {
                "x": unit("__xm", false), "y": unit("__ym", true),
                "text": {"field": x.name, "type": "nominal"}}}
        ]),
    );
    Ok(Value::Object(spec))
}

/// Field holding a row's parsed GeoJSON geometry in a map's embedded data.
const SHAPE_FIELD: &str = "__shape";

/// A map: points at longitude (x) and latitude (y), or shapes from GeoJSON text on x. The
/// projection fits the data, so a city's points fill the chart as a continent's would.
fn map(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "map", "x", &channels.x)?;
    let mut encoding = Map::new();
    let colour = channels.color.as_ref().map(|color| match color.kind {
        Kind::Quantitative => {
            json!({"field": color.name, "type": "quantitative", "scale": {"scheme": "viridis"}})
        }
        _ => encode(color),
    });
    let mut bounds = world::Bounds::empty();
    let (rows, mark) = if x.kind == Kind::Nominal {
        // Shapes: GeoJSON from a geo file, or the outline of the country a value names. The
        // view is fitted to the finer outlines first, which then pick the level of detail.
        let Value::Array(rows) = rows_json(table, false) else {
            unreachable!()
        };
        let text_of = |row: &Value| row.get(&x.name).and_then(Value::as_str).map(str::to_owned);
        let texts: Vec<String> = rows.iter().filter_map(text_of).collect();
        let places = world::Places::of(texts.iter().map(String::as_str));
        for text in &texts {
            if let Some(shape) = places.shape(text, world::fine()) {
                if places.named() {
                    bounds.add_main_part(&shape);
                } else {
                    bounds.add_geojson(&shape);
                }
            }
        }
        let atlas = bounds.atlas();
        let geojson_text = !places.named();
        let rows: Vec<Value> = rows
            .into_iter()
            .filter_map(|mut row| {
                let shape = places.shape(&text_of(&row)?, atlas)?;
                let map = row.as_object_mut()?;
                if geojson_text {
                    map.remove(&x.name);
                }
                // Vega fits and draws Features, wound the way d3-geo expects.
                map.insert(
                    SHAPE_FIELD.into(),
                    json!({"type": "Feature", "properties": {}, "geometry": rewind(shape)}),
                );
                Some(row)
            })
            .collect();
        let tooltip: Vec<Value> = table
            .columns
            .iter()
            .filter(|c| !(geojson_text && c.name == x.name))
            .map(|c| json!({"field": c.name, "type": c.kind.vega_type()}))
            .collect();
        encoding.insert(
            "shape".into(),
            json!({"field": SHAPE_FIELD, "type": "geojson"}),
        );
        encoding.insert("tooltip".into(), Value::Array(tooltip));
        // Clipped to the view: France's overseas parts stay off a map of Europe.
        let mut mark =
            json!({"type": "geoshape", "stroke": "#ffffff", "strokeWidth": 0.75, "clip": true});
        if colour.is_none() {
            mark["fill"] = json!(crate::style::PALETTE[0]);
        }
        (rows, mark)
    } else {
        let y = required(&visual.id, "map", "y", &channels.y)?;
        let xi = table.column_index(&x.name);
        let yi = table.column_index(&y.name);
        for row in &table.rows {
            if let (Some(lon), Some(lat)) = (cell_number(row, xi), cell_number(row, yi)) {
                bounds.add(lon, lat);
            }
        }
        encoding.insert(
            "longitude".into(),
            json!({"field": x.name, "type": "quantitative"}),
        );
        encoding.insert(
            "latitude".into(),
            json!({"field": y.name, "type": "quantitative"}),
        );
        if let Some(size) = &channels.size {
            encoding.insert("size".into(), encode(size));
        }
        let Value::Array(rows) = rows_json(table, false) else {
            unreachable!()
        };
        let mark = json!({"type": "circle", "tooltip": true, "opacity": 0.8, "size": 80, "clip": true, "stroke": "#ffffff", "strokeWidth": 0.5});
        (rows, mark)
    };
    if let Some(colour) = colour {
        encoding.insert("color".into(), colour);
    }

    let mut spec = base(title, Value::Array(Vec::new()));
    spec.remove("data");
    let mut layers = Vec::new();
    if !visual.options.hide_basemap {
        let atlas = bounds.atlas();
        let topology: Value = serde_json::from_str(world::topology(atlas)).unwrap_or(Value::Null);
        // Named so the app can paint it in its theme's colours.
        layers.push(json!({
            "name": BASEMAP_LAYER,
            "data": {"values": topology, "format": {"type": "topojson", "feature": "countries"}},
            "mark": {"type": "geoshape", "fill": BASEMAP_FILL, "stroke": BASEMAP_STROKE, "strokeWidth": 0.5, "clip": true},
        }));
    }
    let mut data_layer = Map::new();
    data_layer.insert("data".into(), json!({"values": rows}));
    data_layer.insert("mark".into(), mark);
    data_layer.insert("encoding".into(), Value::Object(encoding));
    layers.push(Value::Object(data_layer));
    let kind = match visual.options.projection {
        Some(dv_core::Projection::EqualEarth) => "equalEarth",
        _ => "mercator",
    };
    let mut projection = json!({ "type": kind });
    if !bounds.is_empty() {
        projection["fit"] = bounds.padded().feature();
    }
    spec.insert("projection".into(), projection);
    spec.insert("layer".into(), Value::Array(layers));
    Ok(Value::Object(spec))
}

/// Country outlines behind a map: a light grey that reads on light and dark themes.
pub(crate) const BASEMAP_FILL: &str = "#e4e7eb";
pub const BASEMAP_LAYER: &str = "basemap";
pub(crate) const BASEMAP_STROKE: &str = "#ffffff";

fn cell_number(row: &[Cell], index: Option<usize>) -> Option<f64> {
    match row.get(index?)? {
        Cell::Number(v) => Some(*v),
        _ => None,
    }
}

/// Turns polygon rings the way the browser's map drawing (d3-geo) expects: outer rings
/// clockwise and holes counter-clockwise. GeoJSON files usually wind them the other way,
/// which d3 reads as "the whole globe except this shape".
fn rewind(mut geometry: Value) -> Value {
    fn signed_area(ring: &[Value]) -> f64 {
        let point = |v: &Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
        ring.windows(2)
            .map(|w| {
                let ((x0, y0), (x1, y1)) = (point(&w[0]), point(&w[1]));
                x0 * y1 - x1 * y0
            })
            .sum::<f64>()
    }
    fn polygon(rings: &mut Value) {
        for (n, ring) in rings.as_array_mut().into_iter().flatten().enumerate() {
            if let Some(points) = ring.as_array_mut() {
                let counter_clockwise = signed_area(points) > 0.0;
                // Outer ring (the first) clockwise; holes counter-clockwise.
                if counter_clockwise == (n == 0) {
                    points.reverse();
                }
            }
        }
    }
    match geometry.get("type").and_then(Value::as_str) {
        Some("Polygon") => polygon(&mut geometry["coordinates"]),
        Some("MultiPolygon") => {
            for p in geometry["coordinates"].as_array_mut().into_iter().flatten() {
                polygon(p);
            }
        }
        Some("GeometryCollection") => {
            if let Some(list) = geometry.get_mut("geometries").and_then(Value::as_array_mut) {
                for g in list.iter_mut() {
                    *g = rewind(std::mem::take(g));
                }
            }
        }
        _ => {}
    }
    geometry
}

/// Waterfall bar colours: rises, falls and the closing total.
pub(crate) const WATERFALL_COLOURS: [&str; 3] = ["#2f8f5b", "#c2453d", "#6b7785"];

/// A waterfall: each category's measure moves a running total up or down, and a last bar
/// shows where it ends. The bars' ends are worked out here.
fn waterfall(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "waterfall", "x", &channels.x)?;
    let y = required(&visual.id, "waterfall", "y", &channels.y)?;
    let steps = crate::layout::waterfall(&crate::layout::pairs(table, &x.name, &y.name));
    let rows: Vec<Value> = steps
        .iter()
        .map(|s| {
            let delta = if s.kind == crate::layout::StepKind::Total {
                s.end
            } else {
                s.end - s.start
            };
            json!({
                x.name.clone(): s.label, y.name.clone(): delta,
                "__start": s.start, "__end": s.end, "__kind": s.kind.label()
            })
        })
        .collect();
    let mut spec = base(title, Value::Array(rows));
    spec.insert("mark".into(), json!({"type": "bar", "tooltip": true}));
    spec.insert(
        "encoding".into(),
        json!({
            "x": {"field": x.name, "type": "nominal", "sort": null},
            "y": {"field": "__start", "type": "quantitative", "title": y.name},
            "y2": {"field": "__end"},
            "color": {"field": "__kind", "type": "nominal", "title": null,
                      "scale": {"domain": ["Increase", "Decrease", "Total"], "range": WATERFALL_COLOURS}}
        }),
    );
    Ok(Value::Object(spec))
}

/// A KPI card: the measure on y as one large number, with its name under it. With several
/// rows (a field was left on Columns), the first row is shown. With the gauge option, the
/// number sits in a half-circle dial filled up to it.
fn kpi(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let y = required(&visual.id, "KPI", "y", &channels.y)?;
    if visual.options.gauge {
        return gauge(visual, table, &y, title);
    }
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
             "encoding": {"text": {"value": table.label(&y.name)}}}
        ]),
    );
    Ok(Value::Object(spec))
}

/// The value of a gauge, and the end of its dial.
pub(crate) fn gauge_values(
    visual_options: &ChartOptions,
    table: &Table,
    y: &str,
) -> (Option<f64>, f64) {
    let value = table
        .rows
        .first()
        .and_then(|row| crate::layout::number(table.column_index(y).and_then(|i| row.get(i))));
    (value, visual_options.gauge_end(value.unwrap_or(0.0)))
}

/// A KPI as a gauge: a half-circle dial from zero to its end, filled up to the value.
fn gauge(visual: &Visual, table: &Table, y: &Field, title: Value) -> Result<Value, RenderError> {
    let (_, end) = gauge_values(&visual.options, table, &y.name);
    let mut spec = base(title, rows_json(table, false));
    spec.insert("height".into(), json!(GAUGE_HEIGHT));
    let first =
        json!([{"window": [{"op": "row_number", "as": "__n"}]}, {"filter": "datum.__n == 1"}]);
    let value = format!("datum[{}]", js_string(&y.name));
    let half = std::f64::consts::FRAC_PI_2;
    spec.insert(
        "layer".into(),
        json!([
            {"transform": [
                {"window": [{"op": "row_number", "as": "__n"}]}, {"filter": "datum.__n == 1"},
                {"calculate": format!("clamp({value}, 0, {end})"), "as": "__filled"},
                {"calculate": format!("{end} - datum.__filled"), "as": "__rest"},
                {"fold": ["__filled", "__rest"], "as": ["__part", "__v"]}
             ],
             "mark": {"type": "arc", "innerRadius": GAUGE_RADIUS * 0.7, "outerRadius": GAUGE_RADIUS},
             "encoding": {
                "theta": {"field": "__v", "type": "quantitative", "stack": true, "scale": {"range": [-half, half]}},
                "order": {"field": "__part", "type": "nominal", "sort": "ascending"},
                "color": {"field": "__part", "type": "nominal", "legend": null,
                          "scale": {"domain": ["__filled", "__rest"], "range": [crate::style::PALETTE[0], GAUGE_TRACK]}},
                // The unfilled part is faint, so it reads on light and dark backgrounds.
                "opacity": {"condition": {"test": "datum.__part == '__rest'", "value": 0.35}, "value": 1}}},
            {"transform": first.clone(),
             "mark": {"type": "text", "fontSize": 32, "fontWeight": "bold", "baseline": "bottom", "dy": -4, "tooltip": true},
             "encoding": {"text": {"field": y.name, "type": "quantitative", "format": ",.4~f"}}},
            {"transform": first,
             "mark": {"type": "text", "fontSize": 13, "baseline": "top", "dy": 8, "opacity": 0.7},
             "encoding": {"text": {"value": format!("{} (0 to {})", table.label(&y.name), crate::summary::shown(table, &y.name, end))}}}
        ]),
    );
    Ok(Value::Object(spec))
}

/// A gauge's dial: its outer radius, height of the view (the dial's centre is the view's
/// centre, so the half circle and the text under it fit) and the colour of its unfilled part.
const GAUGE_RADIUS: f64 = 120.0;
const GAUGE_HEIGHT: u32 = 270;
pub(crate) const GAUGE_TRACK: &str = "#9aa5b1";

/// A histogram: the numeric field on x binned, and the row counts on y added up per bin.
/// The query groups by the exact value, so one row per distinct value is shipped, not every row.
fn histogram(
    visual: &Visual,
    table: &Table,
    channels: &Channels,
    title: Value,
) -> Result<Value, RenderError> {
    let x = required(&visual.id, "histogram", "x", &channels.x)?;
    let y = required(&visual.id, "histogram", "y", &channels.y)?;
    let mut spec = base(title, rows_json(table, false));
    spec.insert(
        "mark".into(),
        json!({"type": "bar", "tooltip": true, "binSpacing": 1}),
    );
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
