//! Plain-text summaries of a chart, used as its accessible name (`aria-label`) in the
//! HTML report. The app builds the same kind of text from its spec in `chartText.ts`.
//! The caller HTML-escapes the result; this module only builds the words.

use dv_core::ChartType;

use crate::Rendered;
use crate::table::{Cell, Table};

/// Longest summary kept. Longer text is cut and ends with "...".
pub const MAX_SUMMARY_CHARS: usize = 250;

/// A one-line description of a chart: its type, what it plots, its size and its
/// highest and lowest values. For example "Bar chart: total_revenue by region. 4 bars.
/// Highest: North 735, lowest: West 120."
pub fn chart_summary(rendered: &Rendered) -> String {
    let text = match rendered.chart {
        ChartType::Bar => categorical(rendered, "Bar chart", "bar", "bars"),
        ChartType::Line => categorical(rendered, "Line chart", "point", "points"),
        ChartType::Area => categorical(rendered, "Area chart", "point", "points"),
        ChartType::Pie => categorical(rendered, "Pie chart", "slice", "slices"),
        ChartType::Histogram => histogram(rendered),
        ChartType::Kpi => kpi(rendered),
        ChartType::Scatter => scatter(rendered),
        ChartType::Heatmap => heatmap(rendered),
        ChartType::Table => table(rendered),
        ChartType::Treemap => categorical(rendered, "Treemap", "tile", "tiles"),
        ChartType::Combo => combo(rendered),
        ChartType::Waterfall => waterfall(rendered),
        ChartType::Boxplot => boxplot(rendered),
        ChartType::Map => map(rendered),
    };
    cap(&text)
}

/// How many places a map shows, and what colours them.
fn map(rendered: &Rendered) -> String {
    let enc = &rendered.encodings;
    let table = &rendered.table;
    let xi = enc.x.as_deref().and_then(|x| table.column_index(x));
    // Only what the map can place: rows naming no known country or region are left out.
    let n = if enc.y.is_some() {
        table.rows.len()
    } else {
        let places = crate::world::Places::of_column(table, xi);
        table
            .rows
            .iter()
            .filter(|row| match xi.and_then(|i| row.get(i)) {
                Some(crate::table::Cell::Text(t)) => {
                    places.shape(t, crate::world::coarse()).is_some()
                }
                _ => false,
            })
            .count()
    };
    let what = if enc.y.is_some() { "point" } else { "shape" };
    let mut out = format!("Map: {n} {what}{}.", if n == 1 { "" } else { "s" });
    if let Some(color) = &enc.color {
        out.push_str(&format!(" Coloured by {}.", table.label(color)));
    }
    out
}

/// Bars and a line: both measures by the category, with the bars' highest and lowest.
fn combo(rendered: &Rendered) -> String {
    let enc = &rendered.encodings;
    let mut out = categorical(rendered, "Combo chart", "category", "categories");
    if let Some(line) = &enc.size {
        out = out.replacen(
            " by ",
            &format!(" (bars) and {} (line) by ", rendered.table.label(line)),
            1,
        );
    }
    out
}

/// The steps of a waterfall, the biggest rise and fall, and where it ends.
fn waterfall(rendered: &Rendered) -> String {
    let enc = &rendered.encodings;
    let mut out = categorical(rendered, "Waterfall chart", "step", "steps");
    if let (Some(x), Some(y)) = (&enc.x, &enc.y) {
        let total: f64 = crate::layout::pairs(&rendered.table, x, y)
            .iter()
            .map(|p| p.1)
            .sum();
        out.push_str(&format!(" Total: {}.", shown(&rendered.table, y, total)));
    }
    out
}

/// How many groups a box plot has and the range of the medians.
fn boxplot(rendered: &Rendered) -> String {
    let enc = &rendered.encodings;
    let y_name = name_or(&rendered.table, &enc.y, "value");
    let Some(y) = &enc.y else {
        return format!("Box plot of {y_name}.");
    };
    let values = match &enc.x {
        Some(x) => crate::layout::pairs(&rendered.table, x, y),
        None => crate::layout::pairs(&rendered.table, y, y)
            .into_iter()
            .map(|(_, v)| (String::new(), v))
            .collect(),
    };
    let stats = crate::layout::box_stats(&values);
    let mut out = match &enc.x {
        Some(x) => format!(
            "Box plot: {y_name} by {}. {}.",
            rendered.table.label(x),
            count(stats.len(), "group", "groups")
        ),
        None => format!("Box plot of {y_name}."),
    };
    if let (Some(lo), Some(hi)) = (
        stats.iter().min_by(|a, b| a.median.total_cmp(&b.median)),
        stats.iter().max_by(|a, b| a.median.total_cmp(&b.median)),
    ) {
        if enc.x.is_some() && stats.len() > 1 {
            out.push_str(&format!(
                " Highest median: {} {}, lowest: {} {}.",
                hi.label,
                shown(&rendered.table, y, hi.median),
                lo.label,
                shown(&rendered.table, y, lo.median)
            ));
        } else {
            out.push_str(&format!(
                " Median {}.",
                shown(&rendered.table, y, hi.median)
            ));
        }
    }
    out
}

/// Bar and line charts: the y measure by the x category, with the highest and lowest values.
fn categorical(rendered: &Rendered, kind: &str, one: &str, many: &str) -> String {
    let table = &rendered.table;
    let enc = &rendered.encodings;
    let x = column(table, enc.x.as_deref());
    let colour = column(table, enc.color.as_deref());
    let y = column(table, enc.y.as_deref());
    let mut out = format!(
        "{kind}: {} by {}. {}.",
        name_or(&rendered.table, &enc.y, "value"),
        name_or(&rendered.table, &enc.x, "category"),
        count(table.rows.len(), one, many)
    );
    let found = extremes(table, y, |row| {
        let label = cell_text(row.get(x.unwrap_or(usize::MAX)));
        match colour {
            Some(c) => format!("{label} ({})", cell_text(row.get(c))),
            None => label,
        }
    });
    push_extremes(&mut out, table, enc.y.as_deref(), found);
    out
}

fn scatter(rendered: &Rendered) -> String {
    let table = &rendered.table;
    let enc = &rendered.encodings;
    let x_name = name_or(&rendered.table, &enc.x, "x");
    let y_name = name_or(&rendered.table, &enc.y, "y");
    let (x_field, y_field) = (
        enc.x.as_deref().unwrap_or_default(),
        enc.y.as_deref().unwrap_or_default(),
    );
    let mut out = format!(
        "Scatter plot: {y_name} against {x_name}. {}.",
        count(table.rows.len(), "point", "points")
    );
    if let (Some((x_lo, x_hi)), Some((y_lo, y_hi))) = (
        range(table, column(table, enc.x.as_deref())),
        range(table, column(table, enc.y.as_deref())),
    ) {
        out.push_str(&format!(
            " {x_name} from {} to {}, {y_name} from {} to {}.",
            shown(table, x_field, x_lo),
            shown(table, x_field, x_hi),
            shown(table, y_field, y_lo),
            shown(table, y_field, y_hi)
        ));
    }
    out
}

fn heatmap(rendered: &Rendered) -> String {
    let table = &rendered.table;
    let enc = &rendered.encodings;
    let x = column(table, enc.x.as_deref());
    let y = column(table, enc.y.as_deref());
    let colour = column(table, enc.color.as_deref());
    let mut out = format!(
        "Heatmap: {} by {} and {}. {}.",
        name_or(&rendered.table, &enc.color, "value"),
        name_or(&rendered.table, &enc.x, "x"),
        name_or(&rendered.table, &enc.y, "y"),
        count(table.rows.len(), "cell", "cells")
    );
    let found = extremes(table, colour, |row| {
        format!(
            "{}, {}",
            cell_text(row.get(x.unwrap_or(usize::MAX))),
            cell_text(row.get(y.unwrap_or(usize::MAX)))
        )
    });
    push_extremes(&mut out, table, enc.color.as_deref(), found);
    out
}

fn histogram(rendered: &Rendered) -> String {
    let table = &rendered.table;
    let enc = &rendered.encodings;
    let x_name = name_or(&rendered.table, &enc.x, "value");
    let x_field = enc.x.as_deref().unwrap_or_default();
    let mut out = format!("Histogram of {x_name}.");
    if let Some((lo, hi)) = range(table, column(table, enc.x.as_deref())) {
        out.push_str(&format!(
            " Values from {} to {}.",
            shown(table, x_field, lo),
            shown(table, x_field, hi)
        ));
    }
    out
}

fn kpi(rendered: &Rendered) -> String {
    let table = &rendered.table;
    let enc = &rendered.encodings;
    let cell =
        column(table, enc.y.as_deref()).and_then(|i| table.rows.first().and_then(|row| row.get(i)));
    let name = enc.y.as_deref().unwrap_or_default();
    let value = match cell {
        Some(Cell::Number(n)) => shown(table, name, *n),
        other => cell_text(other),
    };
    let mut out = format!("{}: {value}.", name_or(&rendered.table, &enc.y, "Value"));
    if rendered.options.gauge
        && let Some(Cell::Number(n)) = cell
    {
        out.push_str(&format!(
            " Gauge to {}.",
            shown(table, name, rendered.options.gauge_end(*n))
        ));
    }
    out
}

fn table(rendered: &Rendered) -> String {
    let table = &rendered.table;
    let names: Vec<&str> = table.columns.iter().map(|c| c.label.as_str()).collect();
    let mut out = format!("Table: {}.", count(table.rows.len(), "row", "rows"));
    if !names.is_empty() {
        out.push_str(&format!(" Columns: {}.", names.join(", ")));
    }
    out
}

/// Text of one cell as shown in the data table and in summaries.
pub(crate) fn cell_text(cell: Option<&Cell>) -> String {
    match cell {
        None | Some(Cell::Null) => String::new(),
        Some(Cell::Number(n)) => fmt_number(*n),
        Some(Cell::Bool(b)) => b.to_string(),
        Some(Cell::Text(s)) => s.clone(),
        Some(Cell::Time { text, .. }) => text.clone(),
    }
}

/// A value of the column `name`, in its format.
pub(crate) fn shown(table: &Table, name: &str, value: f64) -> String {
    match table.format_of(name) {
        Some(format) => crate::numfmt::text(format, value),
        None => fmt_number(value),
    }
}

/// Formats a number with at most two decimals, dropping trailing zeros.
pub(crate) fn fmt_number(v: f64) -> String {
    if !v.is_finite() {
        return "n/a".to_string();
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let text = format!("{v:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn column(table: &Table, name: Option<&str>) -> Option<usize> {
    name.and_then(|n| table.column_index(n))
}

fn name_or(table: &Table, name: &Option<String>, fallback: &str) -> String {
    match name {
        Some(name) => table.label(name).to_string(),
        None => fallback.to_string(),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The highest and lowest finite values of `value`, each with its label.
type Extremes = ((String, f64), (String, f64));

fn extremes(
    table: &Table,
    value: Option<usize>,
    label: impl Fn(&[Cell]) -> String,
) -> Option<Extremes> {
    let index = value?;
    let mut high: Option<(String, f64)> = None;
    let mut low: Option<(String, f64)> = None;
    for row in &table.rows {
        let Some(Cell::Number(v)) = row.get(index) else {
            continue;
        };
        if !v.is_finite() {
            continue;
        }
        let text = label(row.as_slice());
        if high.as_ref().is_none_or(|(_, h)| v > h) {
            high = Some((text.clone(), *v));
        }
        if low.as_ref().is_none_or(|(_, l)| v < l) {
            low = Some((text, *v));
        }
    }
    Some((high?, low?))
}

fn push_extremes(out: &mut String, table: &Table, field: Option<&str>, found: Option<Extremes>) {
    let field = field.unwrap_or_default();
    if let Some(((high_label, high), (low_label, low))) = found {
        out.push_str(&format!(
            " Highest: {high_label} {}, lowest: {low_label} {}.",
            shown(table, field, high),
            shown(table, field, low)
        ));
    }
}

/// Smallest and largest finite value in a column, if there is one.
fn range(table: &Table, index: Option<usize>) -> Option<(f64, f64)> {
    let index = index?;
    let mut values = table.rows.iter().filter_map(|row| match row.get(index) {
        Some(Cell::Number(v)) if v.is_finite() => Some(*v),
        _ => None,
    });
    let first = values.next()?;
    Some(values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
}

/// Cuts text to [`MAX_SUMMARY_CHARS`] characters, ending with "..." when cut.
fn cap(text: &str) -> String {
    if text.chars().count() <= MAX_SUMMARY_CHARS {
        return text.to_string();
    }
    let kept: String = text.chars().take(MAX_SUMMARY_CHARS - 3).collect();
    format!("{}...", kept.trim_end())
}
