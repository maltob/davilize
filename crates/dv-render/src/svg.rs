//! Native SVG renderer for bar, line, scatter, table and heatmap charts.
//!
//! Every chart type has a renderer here (they return
//! [`RenderError::Unsupported`]); use the HTML report for them. The renderer
//! draws axes with "nice" linear ticks, categorical positions for non-numeric
//! x values (in first-seen order, so the query's sort order is kept), and a
//! colour legend for the colour encoding. Size maps to radius for scatter points.

use std::collections::HashMap;

use dv_core::{ChartType, Stack};

use crate::html::escape_html;
use crate::table::Cell;
use crate::{Channels, Kind, RenderError, Rendered, Table, required, world};
use serde_json::Value;

const WIDTH: f64 = 800.0;
const HEIGHT: f64 = 500.0;
const LEFT: f64 = 84.0;
const RIGHT: f64 = 180.0;
/// The left margin for bars across, which holds the category names.
const LEFT_ACROSS: f64 = 160.0;
const TOP: f64 = 56.0;
const BOTTOM: f64 = 96.0;
/// Series colours are the shared Okabe-Ito palette, so SVG, PNG and the HTML report agree.
use crate::style::PALETTE;
const MAX_LEGEND: usize = 20;

/// Renders a bar, line or scatter chart as a standalone SVG document.
pub fn render(rendered: &Rendered) -> Result<String, RenderError> {
    let (chart, kind) = match rendered.chart {
        ChartType::Bar => ("bar", ChartType::Bar),
        ChartType::Line => ("line", ChartType::Line),
        ChartType::Area => ("area", ChartType::Area),
        ChartType::Scatter => ("scatter", ChartType::Scatter),
        ChartType::Table => return render_table(rendered),
        ChartType::Heatmap => return render_heatmap(rendered),
        ChartType::Pie => return render_pie(rendered),
        ChartType::Kpi => return render_kpi(rendered),
        ChartType::Histogram => return render_histogram(rendered),
        ChartType::Combo => return render_combo(rendered),
        ChartType::Boxplot => return render_boxplot(rendered),
        ChartType::Treemap => return render_treemap(rendered),
        ChartType::Waterfall => return render_waterfall(rendered),
        ChartType::Map => return render_map(rendered),
    };
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, chart, "x", &channels.x)?;
    let y = required(&rendered.id, chart, "y", &channels.y)?;
    let table = &rendered.table;
    let xi = table.column_index(&x.name);
    let yi = table.column_index(&y.name);
    let ci = channels
        .color
        .as_ref()
        .and_then(|f| table.column_index(&f.name));
    let si = channels
        .size
        .as_ref()
        .and_then(|f| table.column_index(&f.name));

    // Collect plottable points: y must be a number; x is a number for linear
    // axes or a label for categorical ones.
    let linear_x = kind != ChartType::Bar && x.kind == crate::Kind::Quantitative;
    let mut categories: Vec<String> = Vec::new();
    let mut series: Vec<String> = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    for row in &table.rows {
        let Some(value_y) = number(get(row, yi)) else {
            continue;
        };
        let x_pos = if linear_x {
            match number(get(row, xi)) {
                Some(v) => v,
                None => continue,
            }
        } else {
            let name = label(get(row, xi));
            match categories.iter().position(|c| *c == name) {
                Some(i) => i as f64,
                None => {
                    categories.push(name);
                    (categories.len() - 1) as f64
                }
            }
        };
        let series_index = if channels.color.is_some() {
            let name = label(get(row, ci));
            Some(match series.iter().position(|s| *s == name) {
                Some(i) => i,
                None => {
                    series.push(name);
                    series.len() - 1
                }
            })
        } else {
            None
        };
        let size = number(get(row, si));
        points.push(Point {
            x: x_pos,
            y: value_y,
            series: series_index,
            size,
        });
    }

    // Vega-Lite orders a nominal colour domain alphabetically, not by first
    // appearance. Match it so a series gets the same colour in the app preview
    // and in the exported SVG/PNG/PDF.
    let mut sorted = series.clone();
    sorted.sort();
    for point in &mut points {
        if let Some(i) = point.series {
            point.series = sorted.iter().position(|s| *s == series[i]);
        }
    }
    let series = sorted;

    // Bars with a Color series are stacked unless the chart asks for them side by side;
    // 100% bars show each series as its share of the category's total.
    // Areas with a Color series stack too (as in the app), either on zero or as 100%.
    let stack = match kind {
        _ if series.is_empty() => Stack::Grouped,
        ChartType::Bar => rendered.options.stack(),
        ChartType::Area if rendered.options.stack() == Stack::Percent => Stack::Percent,
        ChartType::Area => Stack::Stacked,
        _ => Stack::Grouped,
    };
    let horizontal = kind == ChartType::Bar && rendered.options.horizontal();
    let mut bases = vec![0.0; points.len()];
    if stack != Stack::Grouped {
        // Stack per x value: a category index, or a number on a linear axis.
        let mut totals: HashMap<u64, f64> = HashMap::new();
        for p in &points {
            *totals.entry(p.x.to_bits()).or_default() += p.y;
        }
        let mut running: HashMap<u64, f64> = HashMap::new();
        for (i, p) in points.iter_mut().enumerate() {
            let key = p.x.to_bits();
            let total = totals[&key];
            if stack == Stack::Percent && total != 0.0 {
                p.y /= total;
            }
            let run = running.entry(key).or_default();
            bases[i] = *run;
            *run += p.y;
        }
    }
    let tops: Vec<f64> = points.iter().zip(&bases).map(|(p, b)| p.y + b).collect();
    let (y_lo, y_hi) = domain(
        tops.iter().copied(),
        matches!(kind, ChartType::Bar | ChartType::Area),
    );
    let (y_start, y_end, y_ticks) = nice_ticks(y_lo, y_hi, 5);
    let (x_start, x_end, x_ticks) = if linear_x {
        let (lo, hi) = domain(points.iter().map(|p| p.x), false);
        nice_ticks(lo, hi, 6)
    } else {
        (0.0, categories.len() as f64, Vec::new())
    };

    let plot = Plot {
        // Bars across put the category names on the left, so they get more room.
        left: if horizontal { LEFT_ACROSS } else { LEFT },
        right: WIDTH - RIGHT,
        top: TOP,
        bottom: HEIGHT - BOTTOM,
    };
    let y_px = |v: f64| plot.bottom - (v - y_start) / (y_end - y_start) * (plot.bottom - plot.top);
    let x_px = |v: f64| {
        if linear_x {
            plot.left + (v - x_start) / (x_end - x_start) * (plot.right - plot.left)
        } else {
            let band = (plot.right - plot.left) / categories.len().max(1) as f64;
            plot.left + (v + 0.5) * band
        }
    };
    let band = (plot.right - plot.left) / categories.len().max(1) as f64;
    // Bars across: values run left to right and categories top to bottom.
    let across_px =
        |v: f64| plot.left + (v - y_start) / (y_end - y_start) * (plot.right - plot.left);
    let across_band = (plot.bottom - plot.top) / categories.len().max(1) as f64;
    let across_center = |i: f64| plot.top + (i + 0.5) * across_band;

    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{HEIGHT}\" viewBox=\"0 0 {WIDTH} {HEIGHT}\" font-family=\"sans-serif\">\n"
    ));
    out.push_str(&format!(
        "<rect x=\"0\" y=\"0\" width=\"{WIDTH}\" height=\"{HEIGHT}\" fill=\"#ffffff\"/>\n"
    ));
    out.push_str(&format!(
        "<text x=\"{LEFT}\" y=\"32\" font-size=\"18\" font-weight=\"bold\" fill=\"#1f2933\">{}</text>\n",
        escape_html(&rendered.title)
    ));

    // Gridlines and value ticks. Shares of 100% are not in the measure's unit.
    let y_text = |tick: f64| {
        if stack == Stack::Percent {
            fmt_num(tick)
        } else {
            tick_text(table, &y.name, tick)
        }
    };
    for tick in &y_ticks {
        if horizontal {
            let px = across_px(*tick);
            out.push_str(&format!(
                "<line x1=\"{px:.2}\" y1=\"{:.2}\" x2=\"{px:.2}\" y2=\"{:.2}\" stroke=\"#e4e7eb\"/>\n",
                plot.top, plot.bottom
            ));
            out.push_str(&format!(
                "<text x=\"{px:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"middle\" fill=\"#616e7c\">{}</text>\n",
                plot.bottom + 18.0,
                y_text(*tick)
            ));
            continue;
        }
        let py = y_px(*tick);
        out.push_str(&format!(
            "<line x1=\"{:.2}\" y1=\"{py:.2}\" x2=\"{:.2}\" y2=\"{py:.2}\" stroke=\"#e4e7eb\"/>\n",
            plot.left, plot.right
        ));
        out.push_str(&format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"end\" fill=\"#616e7c\">{}</text>\n",
            plot.left - 8.0,
            py + 4.0,
            y_text(*tick)
        ));
    }

    // Data.
    let series_colour = |i: usize| PALETTE[i % PALETTE.len()];
    match kind {
        ChartType::Bar => {
            let grouped = stack == Stack::Grouped;
            let n_series = if grouped {
                series.len().max(1) as f64
            } else {
                1.0
            };
            let bar_width = band * 0.8 / n_series;
            for (p, base) in points.iter().zip(&bases) {
                if horizontal {
                    let bar_height = across_band * 0.8 / n_series;
                    let slot = if grouped {
                        p.series.unwrap_or(0) as f64
                    } else {
                        0.0
                    };
                    let top = across_center(p.x) - across_band * 0.4 + slot * bar_height;
                    let start = across_px(*base);
                    let end = across_px(p.y + base);
                    out.push_str(&format!(
                        "<rect x=\"{:.2}\" y=\"{top:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>\n",
                        start.min(end),
                        (end - start).abs(),
                        bar_height.max(1.0),
                        series_colour(p.series.unwrap_or(0))
                    ));
                    continue;
                }
                let cat_center = x_px(p.x);
                let slot = if grouped {
                    p.series.unwrap_or(0) as f64
                } else {
                    0.0
                };
                let left = cat_center - band * 0.4 + slot * bar_width;
                let baseline = y_px(*base);
                let top = y_px(p.y + base).min(baseline);
                let height = (y_px(p.y + base) - baseline).abs();
                out.push_str(&format!(
                    "<rect x=\"{left:.2}\" y=\"{top:.2}\" width=\"{:.2}\" height=\"{height:.2}\" fill=\"{}\"/>\n",
                    bar_width.max(1.0),
                    series_colour(p.series.unwrap_or(0))
                ));
            }
        }
        ChartType::Line | ChartType::Area => {
            let series_count = series.len().max(1);
            let filled = kind == ChartType::Area;
            let points_shown = kind == ChartType::Line && !rendered.options.hide_points;
            for s in 0..series_count {
                // Each point with the value it stacks on (zero when not stacked).
                let mut line: Vec<(&Point, f64)> = points
                    .iter()
                    .zip(bases.iter().copied())
                    .filter(|(p, _)| p.series.unwrap_or(0) == s)
                    .collect();
                if linear_x {
                    line.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
                }
                if line.is_empty() {
                    continue;
                }
                let coords: Vec<String> = line
                    .iter()
                    .map(|(p, base)| format!("{:.2},{:.2}", x_px(p.x), y_px(p.y + base)))
                    .collect();
                if filled {
                    // The area between the line and the series below it (or zero).
                    let floor: Vec<String> = line
                        .iter()
                        .rev()
                        .map(|(p, base)| {
                            format!("{:.2},{:.2}", x_px(p.x), y_px(base.clamp(y_start, y_end)))
                        })
                        .collect();
                    let opacity = if stack == Stack::Grouped { 0.35 } else { 0.75 };
                    out.push_str(&format!(
                        "<polygon points=\"{} {}\" fill=\"{}\" fill-opacity=\"{opacity}\"/>\n",
                        coords.join(" "),
                        floor.join(" "),
                        series_colour(s)
                    ));
                }
                out.push_str(&format!(
                    "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\"/>\n",
                    coords.join(" "),
                    series_colour(s)
                ));
                if !points_shown {
                    continue;
                }
                for (p, base) in &line {
                    out.push_str(&format!(
                        "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"3\" fill=\"{}\"/>\n",
                        x_px(p.x),
                        y_px(p.y + base),
                        series_colour(s)
                    ));
                }
            }
        }
        _ => {
            let (size_lo, size_hi) = domain(points.iter().filter_map(|p| p.size), false);
            for p in &points {
                let radius = match p.size {
                    Some(v) if size_hi > size_lo => {
                        3.0 + 11.0 * ((v - size_lo) / (size_hi - size_lo)).sqrt()
                    }
                    Some(_) => 6.0,
                    None => 4.5,
                };
                out.push_str(&format!(
                    "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{radius:.2}\" fill=\"{}\" fill-opacity=\"0.75\"/>\n",
                    x_px(p.x),
                    y_px(p.y),
                    series_colour(p.series.unwrap_or(0))
                ));
            }
        }
    }

    // Axes.
    out.push_str(&format!(
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#9aa5b1\"/>\n",
        plot.left, plot.bottom, plot.right, plot.bottom
    ));
    out.push_str(&format!(
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#9aa5b1\"/>\n",
        plot.left, plot.top, plot.left, plot.bottom
    ));
    if horizontal {
        for (i, name) in categories.iter().enumerate() {
            out.push_str(&format!(
                "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"end\" fill=\"#616e7c\">{}</text>\n",
                plot.left - 8.0,
                across_center(i as f64) + 4.0,
                escape_html(&truncate(name, fit_chars(LEFT_ACROSS - 16.0)))
            ));
        }
    } else if linear_x {
        for tick in x_ticks {
            let px = x_px(tick);
            out.push_str(&format!(
                "<text x=\"{px:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"middle\" fill=\"#616e7c\">{}</text>\n",
                plot.bottom + 18.0,
                tick_text(table, &x.name, tick)
            ));
        }
    } else {
        let rotate = categories.len() > 12;
        for (i, name) in categories.iter().enumerate() {
            let px = x_px(i as f64);
            let text = escape_html(name);
            if rotate {
                out.push_str(&format!(
                    "<text transform=\"translate({px:.2},{:.2}) rotate(-40)\" font-size=\"11\" text-anchor=\"end\" fill=\"#616e7c\">{text}</text>\n",
                    plot.bottom + 14.0
                ));
            } else {
                out.push_str(&format!(
                    "<text x=\"{px:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"middle\" fill=\"#616e7c\">{text}</text>\n",
                    plot.bottom + 18.0
                ));
            }
        }
    }
    // Axis titles: bars across have the value along the bottom and the category up the side.
    let (bottom_title, side_title) = if horizontal {
        (table.label(&y.name), table.label(&x.name))
    } else {
        (table.label(&x.name), table.label(&y.name))
    };
    out.push_str(&format!(
        "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n",
        (plot.left + plot.right) / 2.0,
        HEIGHT - 30.0,
        escape_html(bottom_title)
    ));
    let mid_y = (plot.top + plot.bottom) / 2.0;
    out.push_str(&format!(
        "<text transform=\"translate(18,{mid_y:.2}) rotate(-90)\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n",
        escape_html(side_title)
    ));

    // Legend for the colour encoding.
    if channels.color.is_some() && !series.is_empty() {
        let lx = plot.right + 20.0;
        for (i, name) in series.iter().take(MAX_LEGEND).enumerate() {
            let ly = plot.top + 4.0 + i as f64 * 20.0;
            out.push_str(&format!(
                "<rect x=\"{lx:.2}\" y=\"{ly:.2}\" width=\"12\" height=\"12\" fill=\"{}\"/>\n",
                series_colour(i)
            ));
            out.push_str(&format!(
                "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"#1f2933\">{}</text>\n",
                lx + 18.0,
                ly + 10.0,
                escape_html(name)
            ));
        }
        if series.len() > MAX_LEGEND {
            let ly = plot.top + 4.0 + MAX_LEGEND as f64 * 20.0;
            out.push_str(&format!(
                "<text x=\"{lx:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"#616e7c\">+{} more</text>\n",
                ly + 10.0,
                series.len() - MAX_LEGEND
            ));
        }
    }

    // Notes (row cap, downsampling).
    for (i, note) in rendered.notes.iter().enumerate() {
        out.push_str(&format!(
            "<text x=\"{LEFT}\" y=\"{:.2}\" font-size=\"11\" fill=\"#616e7c\">{}</text>\n",
            HEIGHT - 10.0 - i as f64 * 14.0,
            escape_html(note)
        ));
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// The SVG document's opening, white background and title.
fn open_svg(title: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{HEIGHT}\" viewBox=\"0 0 {WIDTH} {HEIGHT}\" font-family=\"sans-serif\">\n\
         <rect x=\"0\" y=\"0\" width=\"{WIDTH}\" height=\"{HEIGHT}\" fill=\"#ffffff\"/>\n\
         <text x=\"{LEFT}\" y=\"32\" font-size=\"18\" font-weight=\"bold\" fill=\"#1f2933\">{}</text>\n",
        escape_html(title)
    )
}

/// A pie or donut: the largest [`crate::vegalite::PIE_SLICES`] categories, the rest added up
/// as "Other", with a legend.
fn render_pie(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, "pie", "x", &channels.x)?;
    let y = required(&rendered.id, "pie", "y", &channels.y)?;
    let table = &rendered.table;
    let (xi, yi) = (table.column_index(&x.name), table.column_index(&y.name));
    let mut values: Vec<(String, f64)> = table
        .rows
        .iter()
        .filter_map(|row| {
            number(get(row, yi))
                .filter(|v| *v > 0.0)
                .map(|v| (label(get(row, xi)), v))
        })
        .collect();
    values.sort_by(|a, b| b.1.total_cmp(&a.1));
    let keep = crate::vegalite::PIE_SLICES;
    if values.len() > keep {
        let other: f64 = values[keep..].iter().map(|v| v.1).sum();
        values.truncate(keep);
        values.push(("Other".into(), other));
    }
    let total: f64 = values.iter().map(|v| v.1).sum();

    let mut out = open_svg(&rendered.title);
    let (cx, cy, r) = (LEFT + 170.0, TOP + 190.0, 170.0);
    let inner = if rendered.options.donut { r / 2.0 } else { 0.0 };
    let mut angle = -std::f64::consts::FRAC_PI_2;
    for (i, (_, v)) in values.iter().enumerate() {
        let sweep = if total > 0.0 {
            v / total * std::f64::consts::TAU
        } else {
            0.0
        };
        let colour = PALETTE[i % PALETTE.len()];
        if sweep >= std::f64::consts::TAU - 1e-9 {
            out.push_str(&format!(
                "<circle cx=\"{cx:.2}\" cy=\"{cy:.2}\" r=\"{r:.2}\" fill=\"{colour}\"/>\n"
            ));
        } else {
            let end = angle + sweep;
            let large = if sweep > std::f64::consts::PI { 1 } else { 0 };
            let (x1, y1) = (cx + r * angle.cos(), cy + r * angle.sin());
            let (x2, y2) = (cx + r * end.cos(), cy + r * end.sin());
            out.push_str(&format!(
                "<path d=\"M{cx:.2},{cy:.2} L{x1:.2},{y1:.2} A{r:.2},{r:.2} 0 {large} 1 {x2:.2},{y2:.2} Z\" fill=\"{colour}\" stroke=\"#ffffff\"/>\n"
            ));
        }
        angle += sweep;
    }
    if inner > 0.0 {
        out.push_str(&format!(
            "<circle cx=\"{cx:.2}\" cy=\"{cy:.2}\" r=\"{inner:.2}\" fill=\"#ffffff\"/>\n"
        ));
    }
    let lx = cx + r + 60.0;
    for (i, (name, v)) in values.iter().enumerate() {
        let ly = TOP + 20.0 + i as f64 * 22.0;
        let share = if total > 0.0 { v / total * 100.0 } else { 0.0 };
        out.push_str(&format!(
            "<rect x=\"{lx:.2}\" y=\"{ly:.2}\" width=\"12\" height=\"12\" fill=\"{}\"/>\n\
             <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"#1f2933\">{} ({}, {:.0}%)</text>\n",
            PALETTE[i % PALETTE.len()],
            lx + 18.0,
            ly + 10.0,
            escape_html(name),
            value_text(table, &y.name, *v),
            share
        ));
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// A KPI card: the first row's value of the measure on y, large, with its name under it.
fn render_kpi(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let y = required(&rendered.id, "KPI", "y", &channels.y)?;
    if rendered.options.gauge {
        return Ok(render_gauge(rendered, &y.name));
    }
    let table = &rendered.table;
    let yi = table.column_index(&y.name);
    let value = table
        .rows
        .first()
        .map(|row| match number(get(row, yi)) {
            Some(v) => value_text(table, &y.name, v),
            None => label(get(row, yi)),
        })
        .unwrap_or_default();
    let mut out = open_svg(&rendered.title);
    out.push_str(&format!(
        "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"72\" font-weight=\"bold\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n\
         <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"16\" text-anchor=\"middle\" fill=\"#616e7c\">{}</text>\n</svg>\n",
        WIDTH / 2.0,
        HEIGHT / 2.0 + 10.0,
        escape_html(&value),
        WIDTH / 2.0,
        HEIGHT / 2.0 + 50.0,
        escape_html(table.label(&y.name))
    ));
    Ok(out)
}

/// A histogram: the values on x (each with its row count on y) put into about
/// `options.bins` equal-width bins.
fn render_histogram(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, "histogram", "x", &channels.x)?;
    let y = required(&rendered.id, "histogram", "y", &channels.y)?;
    let table = &rendered.table;
    let (xi, yi) = (table.column_index(&x.name), table.column_index(&y.name));
    let values: Vec<(f64, f64)> = table
        .rows
        .iter()
        .filter_map(|row| Some((number(get(row, xi))?, number(get(row, yi)).unwrap_or(1.0))))
        .collect();
    let (lo, hi) = domain(values.iter().map(|v| v.0), false);
    let (x_start, x_end, x_ticks) = nice_ticks(lo, hi, rendered.options.bins() as usize);
    let bins = x_ticks.len().saturating_sub(1).max(1);
    let width = (x_end - x_start) / bins as f64;
    let mut counts = vec![0.0; bins];
    for (v, n) in &values {
        let i = (((v - x_start) / width).floor() as usize).min(bins - 1);
        counts[i] += n;
    }
    let (y_start, y_end, y_ticks) = nice_ticks(0.0, counts.iter().copied().fold(1.0, f64::max), 5);
    let plot = Plot {
        left: LEFT,
        right: WIDTH - 40.0,
        top: TOP,
        bottom: HEIGHT - BOTTOM,
    };
    let x_px = |v: f64| plot.left + (v - x_start) / (x_end - x_start) * (plot.right - plot.left);
    let y_px = |v: f64| plot.bottom - (v - y_start) / (y_end - y_start) * (plot.bottom - plot.top);
    let mut out = open_svg(&rendered.title);
    for tick in &y_ticks {
        let py = y_px(*tick);
        out.push_str(&format!(
            "<line x1=\"{:.2}\" y1=\"{py:.2}\" x2=\"{:.2}\" y2=\"{py:.2}\" stroke=\"#e4e7eb\"/>\n\
             <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"end\" fill=\"#616e7c\">{}</text>\n",
            plot.left,
            plot.right,
            plot.left - 8.0,
            py + 4.0,
            fmt_num(*tick)
        ));
    }
    for (i, count) in counts.iter().enumerate() {
        let left = x_px(x_start + i as f64 * width);
        let right = x_px(x_start + (i + 1) as f64 * width);
        out.push_str(&format!(
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>\n",
            left + 0.5,
            y_px(*count),
            (right - left - 1.0).max(0.5),
            plot.bottom - y_px(*count),
            PALETTE[0]
        ));
    }
    for tick in &x_ticks {
        out.push_str(&format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"middle\" fill=\"#616e7c\">{}</text>\n",
            x_px(*tick),
            plot.bottom + 18.0,
            tick_text(table, &x.name, *tick)
        ));
    }
    out.push_str(&format!(
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#9aa5b1\"/>\n\
         <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n\
         <text transform=\"translate(18,{:.2}) rotate(-90)\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">Number of rows</text>\n</svg>\n",
        plot.left,
        plot.bottom,
        plot.right,
        plot.bottom,
        (plot.left + plot.right) / 2.0,
        HEIGHT - 30.0,
        escape_html(table.label(&x.name)),
        (plot.top + plot.bottom) / 2.0
    ));
    Ok(out)
}

/// The plot area of a chart with categories along the bottom and values up the side.
fn category_plot(right_axis: bool) -> Plot {
    Plot {
        left: LEFT,
        right: WIDTH - if right_axis { 100.0 } else { 40.0 },
        top: TOP,
        bottom: HEIGHT - BOTTOM,
    }
}

/// The centre of category `i` of `n` along the bottom of `plot`, and the width of its band.
fn category_band(plot: &Plot, n: usize, i: usize) -> (f64, f64) {
    let band = (plot.right - plot.left) / n.max(1) as f64;
    (plot.left + (i as f64 + 0.5) * band, band)
}

/// Gridlines and value labels on the left, the category names along the bottom, both axis
/// lines and both axis titles.
fn category_frame(
    out: &mut String,
    table: &Table,
    plot: &Plot,
    categories: &[String],
    ticks: &[f64],
    y_px: &dyn Fn(f64) -> f64,
    (x_name, y_name): (&str, &str),
) {
    for tick in ticks {
        let py = y_px(*tick);
        out.push_str(&format!(
            "<line x1=\"{:.2}\" y1=\"{py:.2}\" x2=\"{:.2}\" y2=\"{py:.2}\" stroke=\"#e4e7eb\"/>\n\
             <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"end\" fill=\"#616e7c\">{}</text>\n",
            plot.left,
            plot.right,
            plot.left - 8.0,
            py + 4.0,
            tick_text(table, y_name, *tick)
        ));
    }
    let rotate = categories.len() > 12;
    for (i, name) in categories.iter().enumerate() {
        let (px, _) = category_band(plot, categories.len(), i);
        let text = escape_html(name);
        if rotate {
            out.push_str(&format!(
                "<text transform=\"translate({px:.2},{:.2}) rotate(-40)\" font-size=\"11\" text-anchor=\"end\" fill=\"#616e7c\">{text}</text>\n",
                plot.bottom + 14.0
            ));
        } else {
            out.push_str(&format!(
                "<text x=\"{px:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"middle\" fill=\"#616e7c\">{text}</text>\n",
                plot.bottom + 18.0
            ));
        }
    }
    out.push_str(&format!(
        "<line x1=\"{l:.2}\" y1=\"{b:.2}\" x2=\"{r:.2}\" y2=\"{b:.2}\" stroke=\"#9aa5b1\"/>\n\
         <line x1=\"{l:.2}\" y1=\"{t:.2}\" x2=\"{l:.2}\" y2=\"{b:.2}\" stroke=\"#9aa5b1\"/>\n\
         <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n\
         <text transform=\"translate(18,{:.2}) rotate(-90)\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n",
        (plot.left + plot.right) / 2.0,
        HEIGHT - 30.0,
        escape_html(table.label(x_name)),
        (plot.top + plot.bottom) / 2.0,
        escape_html(table.label(y_name)),
        l = plot.left,
        r = plot.right,
        t = plot.top,
        b = plot.bottom,
    ));
}

/// A linear scale from `[start, end]` onto the plot's height.
fn value_scale(plot: &Plot, start: f64, end: f64) -> impl Fn(f64) -> f64 {
    let (top, bottom) = (plot.top, plot.bottom);
    move |v: f64| bottom - (v - start) / (end - start) * (bottom - top)
}

/// Bars for the measure on y and a line (on its own axis, at the right) for the measure on size.
fn render_combo(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, "combo", "x", &channels.x)?;
    let y = required(&rendered.id, "combo", "y", &channels.y)?;
    let line = required(&rendered.id, "combo", "size", &channels.size)?;
    let table = &rendered.table;
    let (xi, yi, li) = (
        table.column_index(&x.name),
        table.column_index(&y.name),
        table.column_index(&line.name),
    );
    let rows: Vec<(String, Option<f64>, Option<f64>)> = table
        .rows
        .iter()
        .map(|row| {
            (
                label(get(row, xi)),
                number(get(row, yi)),
                number(get(row, li)),
            )
        })
        .collect();
    let categories: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let plot = category_plot(true);
    let (lo, hi) = domain(rows.iter().filter_map(|r| r.1), true);
    let (bar_start, bar_end, bar_ticks) = nice_ticks(lo, hi, 5);
    let (lo, hi) = domain(rows.iter().filter_map(|r| r.2), true);
    let (line_start, line_end, line_ticks) = nice_ticks(lo, hi, 5);
    let bar_px = value_scale(&plot, bar_start, bar_end);
    let line_px = value_scale(&plot, line_start, line_end);
    let mut out = open_svg(&rendered.title);
    category_frame(
        &mut out,
        table,
        &plot,
        &categories,
        &bar_ticks,
        &bar_px,
        (&x.name, &y.name),
    );
    let n = rows.len();
    for (i, (_, bar, _)) in rows.iter().enumerate() {
        let Some(v) = bar else { continue };
        let (cx, band) = category_band(&plot, n, i);
        let (a, b) = (bar_px(0.0f64.clamp(bar_start, bar_end)), bar_px(*v));
        out.push_str(&format!(
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>\n",
            cx - band * 0.4,
            a.min(b),
            (band * 0.8).max(1.0),
            (a - b).abs(),
            crate::vegalite::COMBO_BARS
        ));
    }
    let points: Vec<(f64, f64)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| Some((category_band(&plot, n, i).0, line_px(r.2?))))
        .collect();
    let colour = crate::vegalite::COMBO_LINE;
    let coords: Vec<String> = points
        .iter()
        .map(|(px, py)| format!("{px:.2},{py:.2}"))
        .collect();
    out.push_str(&format!(
        "<polyline points=\"{}\" fill=\"none\" stroke=\"{colour}\" stroke-width=\"2\"/>\n",
        coords.join(" ")
    ));
    for (px, py) in &points {
        out.push_str(&format!(
            "<circle cx=\"{px:.2}\" cy=\"{py:.2}\" r=\"3\" fill=\"{colour}\"/>\n"
        ));
    }
    // The line's own axis, on the right.
    out.push_str(&format!(
        "<line x1=\"{r:.2}\" y1=\"{:.2}\" x2=\"{r:.2}\" y2=\"{:.2}\" stroke=\"#9aa5b1\"/>\n",
        plot.top,
        plot.bottom,
        r = plot.right
    ));
    for tick in &line_ticks {
        out.push_str(&format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"{colour}\">{}</text>\n",
            plot.right + 8.0,
            line_px(*tick) + 4.0,
            tick_text(table, &line.name, *tick)
        ));
    }
    out.push_str(&format!(
        "<text transform=\"translate({:.2},{:.2}) rotate(90)\" font-size=\"13\" text-anchor=\"middle\" fill=\"{colour}\">{}</text>\n</svg>\n",
        WIDTH - 22.0,
        (plot.top + plot.bottom) / 2.0,
        escape_html(table.label(&line.name))
    ));
    Ok(out)
}

/// One box per category on x (or one box): quartiles, median, whiskers and outliers.
fn render_boxplot(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let y = required(&rendered.id, "box plot", "y", &channels.y)?;
    let table = &rendered.table;
    let values: Vec<(String, f64)> = match &channels.x {
        Some(x) => crate::layout::pairs(table, &x.name, &y.name),
        None => crate::layout::pairs(table, &y.name, &y.name)
            .into_iter()
            .map(|(_, v)| (String::new(), v))
            .collect(),
    };
    let stats = crate::layout::box_stats(&values);
    let plot = category_plot(false);
    let (lo, hi) = domain(values.iter().map(|v| v.1), false);
    let (start, end, ticks) = nice_ticks(lo, hi, 5);
    let px = value_scale(&plot, start, end);
    let categories: Vec<String> = stats.iter().map(|s| s.label.clone()).collect();
    let x_name = channels.x.as_ref().map(|x| x.name.as_str()).unwrap_or("");
    let mut out = open_svg(&rendered.title);
    category_frame(
        &mut out,
        table,
        &plot,
        &categories,
        &ticks,
        &px,
        (x_name, &y.name),
    );
    let colour = PALETTE[0];
    for (i, s) in stats.iter().enumerate() {
        let (cx, band) = category_band(&plot, stats.len(), i);
        let half = (band * 0.3).min(40.0);
        out.push_str(&format!(
            "<line x1=\"{cx:.2}\" y1=\"{:.2}\" x2=\"{cx:.2}\" y2=\"{:.2}\" stroke=\"#1f2933\"/>\n\
             <line x1=\"{:.2}\" y1=\"{lo:.2}\" x2=\"{:.2}\" y2=\"{lo:.2}\" stroke=\"#1f2933\"/>\n\
             <line x1=\"{:.2}\" y1=\"{hi:.2}\" x2=\"{:.2}\" y2=\"{hi:.2}\" stroke=\"#1f2933\"/>\n\
             <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{colour}\"/>\n\
             <line x1=\"{:.2}\" y1=\"{m:.2}\" x2=\"{:.2}\" y2=\"{m:.2}\" stroke=\"#ffffff\" stroke-width=\"2\"/>\n",
            px(s.high),
            px(s.low),
            cx - half / 2.0,
            cx + half / 2.0,
            cx - half / 2.0,
            cx + half / 2.0,
            cx - half,
            px(s.q3),
            half * 2.0,
            (px(s.q1) - px(s.q3)).max(1.0),
            cx - half,
            cx + half,
            lo = px(s.low),
            hi = px(s.high),
            m = px(s.median),
        ));
        for v in &s.outliers {
            out.push_str(&format!(
                "<circle cx=\"{cx:.2}\" cy=\"{:.2}\" r=\"3\" fill=\"none\" stroke=\"{colour}\"/>\n",
                px(*v)
            ));
        }
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// One rectangle per category, its area sized by the measure, named when there is room.
fn render_treemap(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, "treemap", "x", &channels.x)?;
    let y = required(&rendered.id, "treemap", "y", &channels.y)?;
    let table = &rendered.table;
    let (xi, yi) = (table.column_index(&x.name), table.column_index(&y.name));
    let names: Vec<String> = table.rows.iter().map(|row| label(get(row, xi))).collect();
    let values: Vec<f64> = table
        .rows
        .iter()
        .map(|row| number(get(row, yi)).unwrap_or(0.0))
        .collect();
    let (left, top, width, height) = (LEFT / 2.0, TOP, WIDTH - LEFT, HEIGHT - TOP - 24.0);
    let tiles = crate::layout::treemap(&values, width / height);
    let mut out = open_svg(&rendered.title);
    for (n, tile) in tiles.iter().enumerate() {
        let (x0, y0) = (left + tile.x0 * width, top + tile.y0 * height);
        let (w, h) = ((tile.x1 - tile.x0) * width, (tile.y1 - tile.y0) * height);
        out.push_str(&format!(
            "<rect x=\"{x0:.2}\" y=\"{y0:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" fill=\"{}\" stroke=\"#ffffff\" stroke-width=\"2\"/>\n",
            PALETTE[n % PALETTE.len()]
        ));
        if w > 48.0 && h > 34.0 {
            let room = fit_chars(w - 12.0);
            out.push_str(&format!(
                "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" font-weight=\"bold\" fill=\"#ffffff\">{}</text>\n\
                 <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"11\" fill=\"#ffffff\">{}</text>\n",
                x0 + 6.0,
                y0 + 17.0,
                escape_html(&truncate(&names[tile.index], room)),
                x0 + 6.0,
                y0 + 31.0,
                value_text(table, &y.name, values[tile.index])
            ));
        }
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// One row of a map: its outline (rings, lines or points, as longitude and latitude) and
/// its colour.
struct MapItem {
    parts: Vec<Vec<(f64, f64)>>,
    /// Polygon rings are filled; lines are stroked; single points are circles.
    kind: MapKind,
    fill: String,
    radius: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum MapKind {
    Area,
    Line,
    Point,
}

/// Collects the parts of a GeoJSON geometry.
fn geojson_parts(geometry: &Value, out: &mut Vec<(MapKind, Vec<(f64, f64)>)>) {
    let pair =
        |v: &Value| -> Option<(f64, f64)> { Some((v.get(0)?.as_f64()?, v.get(1)?.as_f64()?)) };
    let line = |v: &Value| -> Vec<(f64, f64)> {
        v.as_array()
            .map(|a| a.iter().filter_map(pair).collect())
            .unwrap_or_default()
    };
    let coords = geometry.get("coordinates");
    match geometry.get("type").and_then(Value::as_str) {
        Some("Point") => {
            if let Some(p) = coords.and_then(pair) {
                out.push((MapKind::Point, vec![p]));
            }
        }
        Some("MultiPoint") => {
            for p in line(coords.unwrap_or(&Value::Null)) {
                out.push((MapKind::Point, vec![p]));
            }
        }
        Some("LineString") => out.push((MapKind::Line, line(coords.unwrap_or(&Value::Null)))),
        Some("MultiLineString") | Some("Polygon") => {
            let kind = if geometry["type"] == "Polygon" {
                MapKind::Area
            } else {
                MapKind::Line
            };
            for ring in coords.and_then(Value::as_array).into_iter().flatten() {
                out.push((kind, line(ring)));
            }
        }
        Some("MultiPolygon") => {
            for polygon in coords.and_then(Value::as_array).into_iter().flatten() {
                for ring in polygon.as_array().into_iter().flatten() {
                    out.push((MapKind::Area, line(ring)));
                }
            }
        }
        Some("GeometryCollection") => {
            for g in geometry
                .get("geometries")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                geojson_parts(g, out);
            }
        }
        _ => {}
    }
}

/// The Equal Earth projection (Šavrič, Patterson and Jenny, 2018), in radians-sized units, as
/// d3-geo's geoEqualEarth draws it before scaling.
fn equal_earth_xy(lon: f64, lat: f64) -> (f64, f64) {
    const A1: f64 = 1.340264;
    const A2: f64 = -0.081106;
    const A3: f64 = 0.000893;
    const A4: f64 = 0.003796;
    let m = 3f64.sqrt() / 2.0;
    let (lambda, phi) = (lon.to_radians(), lat.to_radians());
    let theta = (m * phi.sin()).asin();
    let (t2, t6) = (theta * theta, theta.powi(6));
    let x = lambda * theta.cos() / (m * (A1 + 3.0 * A2 * t2 + t6 * (7.0 * A3 + 9.0 * A4 * t2)));
    let y = theta * (A1 + A2 * t2 + t6 * (A3 + A4 * t2));
    (x, y)
}

/// Web Mercator's vertical coordinate for a latitude (clamped short of the poles).
fn mercator_y(lat: f64) -> f64 {
    let lat = lat.clamp(-85.0, 85.0).to_radians();
    (std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln()
}

/// A map: shapes from GeoJSON text on x, or points at longitude x and latitude y, in a
/// Mercator projection fitted to the data, as the interactive chart draws it.
fn render_map(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, "map", "x", &channels.x)?;
    let table = &rendered.table;
    let xi = table.column_index(&x.name);
    let ci = channels
        .color
        .as_ref()
        .and_then(|f| table.column_index(&f.name));
    let si = channels
        .size
        .as_ref()
        .and_then(|f| table.column_index(&f.name));
    let numeric_colour = channels
        .color
        .as_ref()
        .is_some_and(|c| c.kind == Kind::Quantitative);
    // Rows a map can place: a shape or a known country, or a longitude and latitude. Others
    // are left out of the colour scale too, as the interactive chart leaves them out.
    let places = world::Places::of_column(table, xi);
    let placeable = |r: &&Vec<Cell>| {
        if x.kind == Kind::Nominal {
            places.shape(&label(get(r, xi)), world::coarse()).is_some()
        } else {
            true
        }
    };
    let (cmin, cmax) = domain(
        table
            .rows
            .iter()
            .filter(placeable)
            .filter_map(|r| number(get(r, ci))),
        false,
    );
    let (smin, smax) = domain(table.rows.iter().filter_map(|r| number(get(r, si))), false);
    let mut categories: Vec<String> = Vec::new();
    let colour_of = |row: &[Cell], categories: &mut Vec<String>| -> String {
        match ci {
            None => PALETTE[0].to_string(),
            Some(_) if numeric_colour => match number(get(row, ci)) {
                Some(v) if cmax > cmin => viridis((v - cmin) / (cmax - cmin)),
                Some(_) => viridis(0.5),
                None => "#d0d5db".to_string(),
            },
            Some(_) => {
                let name = label(get(row, ci));
                let n = match categories.iter().position(|c| *c == name) {
                    Some(n) => n,
                    None => {
                        categories.push(name);
                        categories.len() - 1
                    }
                };
                PALETTE[n % PALETTE.len()].to_string()
            }
        }
    };
    // The view: fitted to the data, as the interactive chart is (countries by their
    // mainland), and the outlines that suit its size.
    let yi = channels
        .y
        .as_ref()
        .and_then(|y| table.column_index(&y.name));
    let mut bounds = world::Bounds::empty();
    for row in &table.rows {
        if x.kind == Kind::Nominal {
            let text = label(get(row, xi));
            if let Some(shape) = places.shape(&text, world::fine()) {
                if places.named() {
                    bounds.add_main_part(&shape);
                } else {
                    bounds.add_geojson(&shape);
                }
            }
        } else if let (Some(lon), Some(lat)) = (number(get(row, xi)), number(get(row, yi))) {
            bounds.add(lon, lat);
        }
    }
    let atlas = bounds.atlas();
    let mut items = Vec::new();
    for row in &table.rows {
        let fill = colour_of(row, &mut categories);
        if x.kind == Kind::Nominal {
            let Some(geometry) = places.shape(&label(get(row, xi)), atlas) else {
                continue;
            };
            let mut parts = Vec::new();
            geojson_parts(&geometry, &mut parts);
            for kind in [MapKind::Area, MapKind::Line, MapKind::Point] {
                let of_kind: Vec<Vec<(f64, f64)>> = parts
                    .iter()
                    .filter(|(k, _)| *k == kind)
                    .map(|(_, p)| p.clone())
                    .collect();
                if !of_kind.is_empty() {
                    items.push(MapItem {
                        parts: of_kind,
                        kind,
                        fill: fill.clone(),
                        radius: 4.0,
                    });
                }
            }
        } else {
            let y = required(&rendered.id, "map", "y", &channels.y)?;
            let yi = table.column_index(&y.name);
            let (Some(lon), Some(lat)) = (number(get(row, xi)), number(get(row, yi))) else {
                continue;
            };
            let radius = match number(get(row, si)) {
                Some(v) if smax > smin => 3.0 + 11.0 * ((v - smin) / (smax - smin)).sqrt(),
                _ => 5.0,
            };
            items.push(MapItem {
                parts: vec![vec![(lon, lat)]],
                kind: MapKind::Point,
                fill,
                radius,
            });
        }
    }

    // Fit the padded bounds into the plot, keeping the map's proportions: the bounds' edges,
    // projected, give the extent (Equal Earth bends lines of longitude).
    let equal_earth = rendered.options.projection == Some(dv_core::Projection::EqualEarth);
    let projected = move |(lon, lat): (f64, f64)| {
        if equal_earth {
            equal_earth_xy(lon, lat)
        } else {
            (lon.to_radians(), mercator_y(lat))
        }
    };
    let view = bounds.padded();
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for point in view.feature()["geometry"]["coordinates"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let (px, py) = projected((
            point[0].as_f64().unwrap_or(0.0),
            point[1].as_f64().unwrap_or(0.0),
        ));
        x0 = x0.min(px);
        x1 = x1.max(px);
        y0 = y0.min(py);
        y1 = y1.max(py);
    }
    let legend = ci.is_some();
    let (left, top) = (24.0, TOP);
    let (width, height) = (
        WIDTH - left - if legend { RIGHT } else { 24.0 },
        HEIGHT - TOP - 24.0,
    );
    let mut out = open_svg(&rendered.title);
    if !bounds.is_empty() {
        let span_x = (x1 - x0).max(1e-9);
        let span_y = (y1 - y0).max(1e-9);
        let scale = (width / span_x).min(height / span_y);
        let (ox, oy) = (
            left + (width - span_x * scale) / 2.0,
            top + (height - span_y * scale) / 2.0,
        );
        let at = |p: (f64, f64)| {
            let (px, py) = projected(p);
            (ox + (px - x0) * scale, oy + (y1 - py) * scale)
        };
        let path_of = |parts: &[Vec<(f64, f64)>], close: bool| {
            let mut d = String::new();
            for part in parts {
                for (n, &p) in part.iter().enumerate() {
                    let (px, py) = at(p);
                    d.push_str(&format!(
                        "{}{px:.2},{py:.2} ",
                        if n == 0 { "M" } else { "L" }
                    ));
                }
                if close {
                    d.push_str("Z ");
                }
            }
            d.trim_end().to_string()
        };
        out.push_str(&format!(
            "<clipPath id=\"map-clip\"><rect x=\"{left}\" y=\"{top}\" width=\"{width}\" height=\"{height}\"/></clipPath>\n<g clip-path=\"url(#map-clip)\">\n"
        ));
        if !rendered.options.hide_basemap {
            for country in &atlas.countries {
                // Only the countries in view.
                let mut extent = world::Bounds::empty();
                extent.add_geojson(&country.geometry);
                if extent.east < view.west
                    || extent.west > view.east
                    || extent.north < view.south
                    || extent.south > view.north
                {
                    continue;
                }
                let mut parts = Vec::new();
                geojson_parts(&country.geometry, &mut parts);
                let rings: Vec<Vec<(f64, f64)>> = parts.into_iter().map(|(_, p)| p).collect();
                out.push_str(&format!(
                    "<path d=\"{}\" fill=\"{}\" fill-rule=\"evenodd\" stroke=\"{}\" stroke-width=\"0.5\"/>\n",
                    path_of(&rings, true),
                    crate::vegalite::BASEMAP_FILL,
                    crate::vegalite::BASEMAP_STROKE
                ));
            }
        }
        for item in &items {
            match item.kind {
                MapKind::Point => {
                    for &p in item.parts.iter().flatten() {
                        let (cx, cy) = at(p);
                        out.push_str(&format!(
                            "<circle cx=\"{cx:.2}\" cy=\"{cy:.2}\" r=\"{:.2}\" fill=\"{}\" fill-opacity=\"0.8\" stroke=\"#ffffff\" stroke-width=\"0.5\"/>\n",
                            item.radius, item.fill
                        ));
                    }
                }
                MapKind::Area | MapKind::Line => {
                    let d = path_of(&item.parts, item.kind == MapKind::Area);
                    let (fill, stroke) = if item.kind == MapKind::Area {
                        (item.fill.as_str(), "#ffffff")
                    } else {
                        ("none", item.fill.as_str())
                    };
                    out.push_str(&format!(
                        "<path d=\"{}\" fill=\"{fill}\" fill-rule=\"evenodd\" stroke=\"{stroke}\" stroke-width=\"0.75\"/>\n",
                        d
                    ));
                }
            }
        }
        out.push_str("</g>\n");
    }
    if let Some(color) = &channels.color {
        let lx = WIDTH - RIGHT + 16.0;
        out.push_str(&format!(
            "<text x=\"{lx}\" y=\"{}\" font-size=\"12\" font-weight=\"bold\" fill=\"#1f2933\">{}</text>\n",
            TOP + 4.0,
            escape_html(table.label(&color.name))
        ));
        if numeric_colour {
            for (n, (t, text)) in [
                (1.0, tick_text(table, &color.name, rounded(cmax))),
                (0.0, tick_text(table, &color.name, rounded(cmin))),
            ]
            .into_iter()
            .enumerate()
            {
                let y = TOP + 22.0 + n as f64 * 22.0;
                out.push_str(&format!(
                    "<rect x=\"{lx}\" y=\"{y}\" width=\"14\" height=\"14\" fill=\"{}\"/>\n<text x=\"{}\" y=\"{}\" font-size=\"12\" fill=\"#52606d\">{}</text>\n",
                    viridis(t), lx + 20.0, y + 11.0, text
                ));
            }
        } else {
            for (n, name) in categories.iter().take(MAX_LEGEND).enumerate() {
                let y = TOP + 22.0 + n as f64 * 20.0;
                out.push_str(&format!(
                    "<rect x=\"{lx}\" y=\"{y}\" width=\"14\" height=\"14\" fill=\"{}\"/>\n<text x=\"{}\" y=\"{}\" font-size=\"12\" fill=\"#52606d\">{}</text>\n",
                    PALETTE[n % PALETTE.len()], lx + 20.0, y + 11.0, escape_html(&truncate(name, 20))
                ));
            }
        }
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// Bars that float from where the running total was to where it is now, then the total.
fn render_waterfall(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, "waterfall", "x", &channels.x)?;
    let y = required(&rendered.id, "waterfall", "y", &channels.y)?;
    let steps = crate::layout::waterfall(&crate::layout::pairs(&rendered.table, &x.name, &y.name));
    let plot = category_plot(false);
    let (lo, hi) = domain(steps.iter().flat_map(|s| [s.start, s.end]), true);
    let (start, end, ticks) = nice_ticks(lo, hi, 5);
    let px = value_scale(&plot, start, end);
    let categories: Vec<String> = steps.iter().map(|s| s.label.clone()).collect();
    let mut out = open_svg(&rendered.title);
    category_frame(
        &mut out,
        &rendered.table,
        &plot,
        &categories,
        &ticks,
        &px,
        (&x.name, &y.name),
    );
    for (i, s) in steps.iter().enumerate() {
        let (cx, band) = category_band(&plot, steps.len(), i);
        let colour = crate::vegalite::WATERFALL_COLOURS[s.kind as usize];
        let (a, b) = (px(s.start), px(s.end));
        out.push_str(&format!(
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{colour}\"/>\n",
            cx - band * 0.4,
            a.min(b),
            (band * 0.8).max(1.0),
            (a - b).abs().max(1.0)
        ));
        // A thin line carries the running total over to the next bar.
        if i + 1 < steps.len() && steps[i + 1].kind != crate::layout::StepKind::Total {
            out.push_str(&format!(
                "<line x1=\"{:.2}\" y1=\"{b:.2}\" x2=\"{:.2}\" y2=\"{b:.2}\" stroke=\"#9aa5b1\" stroke-dasharray=\"3 2\"/>\n",
                cx + band * 0.4,
                cx + band * 0.6
            ));
        }
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// A KPI as a half-circle dial from zero to the end of its scale, filled up to the value.
fn render_gauge(rendered: &Rendered, y: &str) -> String {
    let (value, end) = crate::vegalite::gauge_values(&rendered.options, &rendered.table, y);
    let share = value.map(|v| (v / end).clamp(0.0, 1.0)).unwrap_or(0.0);
    let (cx, cy, r) = (WIDTH / 2.0, HEIGHT / 2.0 + 60.0, 170.0);
    let inner = r * 0.7;
    let point = |radius: f64, t: f64| {
        let angle = std::f64::consts::PI * (1.0 - t);
        (cx + radius * angle.cos(), cy - radius * angle.sin())
    };
    let band = |from: f64, to: f64, colour: &str| {
        let (ax, ay) = point(r, from);
        let (bx, by) = point(r, to);
        let (cx2, cy2) = point(inner, to);
        let (dx, dy) = point(inner, from);
        format!(
            "<path d=\"M{ax:.2},{ay:.2} A{r:.2},{r:.2} 0 0 1 {bx:.2},{by:.2} L{cx2:.2},{cy2:.2} A{inner:.2},{inner:.2} 0 0 0 {dx:.2},{dy:.2} Z\" fill=\"{colour}\"/>\n"
        )
    };
    let mut out = open_svg(&rendered.title);
    out.push_str(&band(0.0, 1.0, "#e4e7eb"));
    if share > 0.0 {
        out.push_str(&band(0.0, share, PALETTE[0]));
    }
    out.push_str(&format!(
        "<text x=\"{cx:.2}\" y=\"{:.2}\" font-size=\"48\" font-weight=\"bold\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n\
         <text x=\"{cx:.2}\" y=\"{:.2}\" font-size=\"15\" text-anchor=\"middle\" fill=\"#616e7c\">{}</text>\n\
         <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"middle\" fill=\"#616e7c\">0</text>\n\
         <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"middle\" fill=\"#616e7c\">{}</text>\n</svg>\n",
        cy - 8.0,
        value.map(|v| value_text(&rendered.table, y, v)).unwrap_or_default(),
        cy + 24.0,
        escape_html(y),
        cx - (r + inner) / 2.0,
        cy + 18.0,
        cx + (r + inner) / 2.0,
        cy + 18.0,
        tick_text(&rendered.table, y, end)
    ));
    out
}

/// Viridis colour stops, matching the `viridis` scheme the Vega-Lite heatmap uses.
const VIRIDIS: [(u8, u8, u8); 9] = [
    (0x44, 0x01, 0x54),
    (0x47, 0x2d, 0x7b),
    (0x3b, 0x52, 0x8b),
    (0x2c, 0x72, 0x8e),
    (0x21, 0x91, 0x8c),
    (0x28, 0xae, 0x80),
    (0x5e, 0xc9, 0x62),
    (0xad, 0xdc, 0x30),
    (0xfd, 0xe7, 0x25),
];
const HEAT_MAX_AXIS: usize = 50;

/// Colour for `t` in `[0, 1]`, linearly interpolated between viridis stops.
fn viridis(t: f64) -> String {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scaled = t * (VIRIDIS.len() - 1) as f64;
    let i = (scaled.floor() as usize).min(VIRIDIS.len() - 2);
    let f = scaled - i as f64;
    let (a, b) = (VIRIDIS[i], VIRIDIS[i + 1]);
    let mix = |p: u8, q: u8| (p as f64 + (q as f64 - p as f64) * f).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        mix(a.0, b.0),
        mix(a.1, b.1),
        mix(a.2, b.2)
    )
}

/// Index of `name` in `list`, appending it while there is room. `None` when the
/// axis is full and the value is new.
fn axis_index(list: &mut Vec<String>, name: String) -> Option<usize> {
    match list.iter().position(|s| *s == name) {
        Some(i) => Some(i),
        None if list.len() < HEAT_MAX_AXIS => {
            list.push(name);
            Some(list.len() - 1)
        }
        None => None,
    }
}

/// Renders a heatmap: one rect per (x, y) pair coloured on a viridis scale, with a
/// gradient legend. Axis values keep first-seen order, so the query's sort order is
/// kept; each axis shows at most [`HEAT_MAX_AXIS`] values.
fn render_heatmap(rendered: &Rendered) -> Result<String, RenderError> {
    let channels = Channels::resolve(&rendered.id, &rendered.encodings, &rendered.table)?;
    let x = required(&rendered.id, "heatmap", "x", &channels.x)?;
    let y = required(&rendered.id, "heatmap", "y", &channels.y)?;
    let color = required(&rendered.id, "heatmap", "color", &channels.color)?;
    let table = &rendered.table;
    let (xi, yi, ci) = (
        table.column_index(&x.name),
        table.column_index(&y.name),
        table.column_index(&color.name),
    );

    let mut xs: Vec<String> = Vec::new();
    let mut ys: Vec<String> = Vec::new();
    let mut cells: Vec<(usize, usize, f64)> = Vec::new();
    let mut hidden = false;
    for row in &table.rows {
        let Some(value) = number(get(row, ci)) else {
            continue;
        };
        let cx = axis_index(&mut xs, label(get(row, xi)));
        let cy = axis_index(&mut ys, label(get(row, yi)));
        match (cx, cy) {
            (Some(cx), Some(cy)) => cells.push((cx, cy, value)),
            _ => hidden = true,
        }
    }

    let (lo, hi) = domain(cells.iter().map(|c| c.2), false);
    let span = if (hi - lo).abs() < 1e-12 {
        1.0
    } else {
        hi - lo
    };

    let plot = Plot {
        left: LEFT + 20.0,
        right: WIDTH - RIGHT + 40.0,
        top: TOP,
        bottom: HEIGHT - BOTTOM,
    };
    let cw = (plot.right - plot.left) / xs.len().max(1) as f64;
    let ch = (plot.bottom - plot.top) / ys.len().max(1) as f64;

    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{HEIGHT}\" viewBox=\"0 0 {WIDTH} {HEIGHT}\" font-family=\"Helvetica, Arial, sans-serif\">\n"
    ));
    out.push_str(&format!(
        "<rect x=\"0\" y=\"0\" width=\"{WIDTH}\" height=\"{HEIGHT}\" fill=\"#ffffff\"/>\n"
    ));
    out.push_str(&format!(
        "<text x=\"{LEFT}\" y=\"32\" font-size=\"18\" font-weight=\"bold\" fill=\"#1f2933\">{}</text>\n",
        escape_html(&rendered.title)
    ));
    for (cx, cy, value) in &cells {
        out.push_str(&format!(
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>\n",
            plot.left + *cx as f64 * cw,
            plot.top + *cy as f64 * ch,
            cw,
            ch,
            viridis((value - lo) / span)
        ));
    }
    // Axis labels: thin the x labels when they would overlap.
    let x_step = ((xs.len() as f64 * 56.0) / (plot.right - plot.left))
        .ceil()
        .max(1.0) as usize;
    for (i, name) in xs.iter().enumerate().step_by(x_step) {
        out.push_str(&format!(
            "<text transform=\"translate({:.2},{:.2}) rotate(-40)\" font-size=\"11\" text-anchor=\"end\" fill=\"#616e7c\">{}</text>\n",
            plot.left + (i as f64 + 0.5) * cw,
            plot.bottom + 14.0,
            escape_html(&truncate(name, 14))
        ));
    }
    let y_step = ((ys.len() as f64 * 16.0) / (plot.bottom - plot.top))
        .ceil()
        .max(1.0) as usize;
    for (i, name) in ys.iter().enumerate().step_by(y_step) {
        out.push_str(&format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"end\" fill=\"#616e7c\">{}</text>\n",
            plot.left - 8.0,
            plot.top + (i as f64 + 0.5) * ch + 4.0,
            escape_html(&truncate(name, 14))
        ));
    }
    out.push_str(&format!(
        "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n",
        (plot.left + plot.right) / 2.0,
        HEIGHT - 28.0,
        escape_html(table.label(&x.name))
    ));
    out.push_str(&format!(
        "<text transform=\"translate(18,{:.2}) rotate(-90)\" font-size=\"13\" text-anchor=\"middle\" fill=\"#1f2933\">{}</text>\n",
        (plot.top + plot.bottom) / 2.0,
        escape_html(table.label(&y.name))
    ));

    // Gradient legend with min/max labels.
    let lx = plot.right + 24.0;
    let (ly0, ly1) = (plot.top, plot.top + 160.0);
    out.push_str("<defs><linearGradient id=\"heat\" x1=\"0\" y1=\"1\" x2=\"0\" y2=\"0\">\n");
    for k in 0..=8 {
        let t = k as f64 / 8.0;
        out.push_str(&format!(
            "<stop offset=\"{:.3}\" stop-color=\"{}\"/>\n",
            t,
            viridis(t)
        ));
    }
    out.push_str("</linearGradient></defs>\n");
    out.push_str(&format!(
        "<rect x=\"{lx:.2}\" y=\"{ly0:.2}\" width=\"14\" height=\"{:.2}\" fill=\"url(#heat)\"/>\n",
        ly1 - ly0
    ));
    out.push_str(&format!(
        "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"#1f2933\">{}</text>\n",
        lx + 20.0,
        ly0 + 10.0,
        escape_html(&tick_text(table, &color.name, rounded(hi)))
    ));
    out.push_str(&format!(
        "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"#1f2933\">{}</text>\n",
        lx + 20.0,
        ly1,
        escape_html(&tick_text(table, &color.name, rounded(lo)))
    ));
    out.push_str(&format!(
        "<text x=\"{lx:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"#1f2933\">{}</text>\n",
        ly0 - 8.0,
        escape_html(&truncate(table.label(&color.name), 18))
    ));

    let mut notes = rendered.notes.clone();
    if hidden {
        notes.push(format!("Showing at most {HEAT_MAX_AXIS} values per axis."));
    }
    for (i, note) in notes.iter().enumerate() {
        out.push_str(&format!(
            "<text x=\"{LEFT}\" y=\"{:.2}\" font-size=\"11\" fill=\"#616e7c\">{}</text>\n",
            HEIGHT - 10.0 - i as f64 * 14.0,
            escape_html(note)
        ));
    }
    out.push_str("</svg>\n");
    Ok(out)
}

const TABLE_MAX_ROWS: usize = 40;
const TABLE_ROW_H: f64 = 24.0;
const TABLE_PAD: f64 = 10.0;
const TABLE_CHAR_W: f64 = 7.2;
const TABLE_MIN_COL: f64 = 72.0;
const TABLE_MAX_COL: f64 = 280.0;

/// How many characters fit in a column of `width` (tolerant of float rounding).
fn fit_chars(width: f64) -> usize {
    (((width - 2.0 * TABLE_PAD) / TABLE_CHAR_W) + 1e-6)
        .floor()
        .max(1.0) as usize
}

/// Shortens `text` to `max` characters, ending in an ellipsis when cut.
fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
        cut.push('\u{2026}');
        cut
    }
}

/// Renders a table visual as a grid: header row, zebra rows, numbers right-aligned.
/// At most [`TABLE_MAX_ROWS`] rows are drawn; the rest are summarised in a note.
fn render_table(rendered: &Rendered) -> Result<String, RenderError> {
    let table = &rendered.table;
    if table.columns.is_empty() {
        return Err(RenderError::Unsupported {
            visual: rendered.id.clone(),
            reason: "table has no columns to draw".to_string(),
        });
    }
    let shown = table.rows.len().min(TABLE_MAX_ROWS);
    let cell_text = |row: &[Cell], i: usize| match row.get(i) {
        Some(Cell::Number(n)) => value_text(table, &table.columns[i].name, *n),
        other => label(other),
    };

    // Column widths from the longest header/value among the drawn rows.
    let widths: Vec<f64> = table
        .columns
        .iter()
        .enumerate()
        .map(|(i, column)| {
            let longest = table.rows[..shown]
                .iter()
                .map(|row| cell_text(row, i).chars().count())
                .chain(std::iter::once(column.label.chars().count()))
                .max()
                .unwrap_or(0);
            (longest as f64 * TABLE_CHAR_W + 2.0 * TABLE_PAD).clamp(TABLE_MIN_COL, TABLE_MAX_COL)
        })
        .collect();

    let mut notes: Vec<String> = rendered.notes.clone();
    if table.rows.len() > shown {
        notes.push(format!(
            "Showing the first {shown} of {} rows.",
            table.rows.len()
        ));
    }

    let margin = 24.0;
    let title_h = 40.0;
    let grid_w: f64 = widths.iter().sum();
    let width = (grid_w + 2.0 * margin).max(320.0);
    let grid_h = TABLE_ROW_H * (shown as f64 + 1.0);
    let height = title_h + margin + grid_h + 16.0 + notes.len() as f64 * 16.0 + 8.0;

    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" viewBox=\"0 0 {width:.0} {height:.0}\" font-family=\"Helvetica, Arial, sans-serif\">\n"
    ));
    out.push_str(&format!(
        "<rect x=\"0\" y=\"0\" width=\"{width:.0}\" height=\"{height:.0}\" fill=\"#ffffff\"/>\n"
    ));
    out.push_str(&format!(
        "<text x=\"{margin}\" y=\"32\" font-size=\"18\" font-weight=\"bold\" fill=\"#1f2933\">{}</text>\n",
        escape_html(&rendered.title)
    ));

    let top = title_h + 8.0;
    // Header band.
    out.push_str(&format!(
        "<rect x=\"{margin}\" y=\"{top:.2}\" width=\"{grid_w:.2}\" height=\"{TABLE_ROW_H}\" fill=\"#e4e7eb\"/>\n"
    ));
    let mut x = margin;
    for (i, column) in table.columns.iter().enumerate() {
        let right = column.kind == crate::Kind::Quantitative;
        let (tx, anchor) = if right {
            (x + widths[i] - TABLE_PAD, "end")
        } else {
            (x + TABLE_PAD, "start")
        };
        let max_chars = fit_chars(widths[i]);
        out.push_str(&format!(
            "<text x=\"{tx:.2}\" y=\"{:.2}\" font-size=\"13\" font-weight=\"bold\" text-anchor=\"{anchor}\" fill=\"#1f2933\">{}</text>\n",
            top + 16.0,
            escape_html(&truncate(&column.label, max_chars))
        ));
        x += widths[i];
    }
    // Body rows.
    for (r, row) in table.rows[..shown].iter().enumerate() {
        let y = top + TABLE_ROW_H * (r as f64 + 1.0);
        if r % 2 == 1 {
            out.push_str(&format!(
                "<rect x=\"{margin}\" y=\"{y:.2}\" width=\"{grid_w:.2}\" height=\"{TABLE_ROW_H}\" fill=\"#f5f7fa\"/>\n"
            ));
        }
        let mut x = margin;
        for (i, column) in table.columns.iter().enumerate() {
            let right = column.kind == crate::Kind::Quantitative;
            let (tx, anchor) = if right {
                (x + widths[i] - TABLE_PAD, "end")
            } else {
                (x + TABLE_PAD, "start")
            };
            let max_chars = fit_chars(widths[i]);
            out.push_str(&format!(
                "<text x=\"{tx:.2}\" y=\"{:.2}\" font-size=\"12\" text-anchor=\"{anchor}\" fill=\"#1f2933\">{}</text>\n",
                y + 16.0,
                escape_html(&truncate(&cell_text(row, i), max_chars))
            ));
            x += widths[i];
        }
    }
    // Outline and bottom rule.
    out.push_str(&format!(
        "<rect x=\"{margin}\" y=\"{top:.2}\" width=\"{grid_w:.2}\" height=\"{grid_h:.2}\" fill=\"none\" stroke=\"#9aa5b1\"/>\n"
    ));
    for (i, note) in notes.iter().enumerate() {
        out.push_str(&format!(
            "<text x=\"{margin}\" y=\"{:.2}\" font-size=\"11\" fill=\"#616e7c\">{}</text>\n",
            top + grid_h + 18.0 + i as f64 * 16.0,
            escape_html(note)
        ));
    }
    out.push_str("</svg>\n");
    Ok(out)
}

struct Plot {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

struct Point {
    x: f64,
    y: f64,
    series: Option<usize>,
    size: Option<f64>,
}

fn get(row: &[Cell], index: Option<usize>) -> Option<&Cell> {
    index.and_then(|i| row.get(i))
}

fn number(cell: Option<&Cell>) -> Option<f64> {
    match cell {
        Some(Cell::Number(n)) => Some(*n),
        Some(Cell::Time { serial, .. }) => Some(*serial),
        _ => None,
    }
}

fn label(cell: Option<&Cell>) -> String {
    match cell {
        None | Some(Cell::Null) => "(null)".to_string(),
        Some(Cell::Number(n)) => fmt_num(*n),
        Some(Cell::Bool(b)) => b.to_string(),
        Some(Cell::Text(s)) => s.clone(),
        Some(Cell::Time { text, .. }) => text.clone(),
    }
}

/// Min and max of the values, widened to include zero when `include_zero`.
/// Empty input gives `(0, 1)`.
fn domain(values: impl Iterator<Item = f64>, include_zero: bool) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for v in values {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() || !hi.is_finite() {
        return (0.0, 1.0);
    }
    if include_zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    (lo, hi)
}

/// "Nice" tick positions covering `[lo, hi]` with about `target` intervals.
/// Returns the padded domain start and end and the tick values.
fn nice_ticks(lo: f64, hi: f64, target: usize) -> (f64, f64, Vec<f64>) {
    let (lo, hi) = if (hi - lo).abs() < 1e-12 {
        (lo - 1.0, hi + 1.0)
    } else {
        (lo, hi)
    };
    let raw = (hi - lo) / target.max(1) as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let factor = if normalized < 1.5 {
        1.0
    } else if normalized < 3.0 {
        2.0
    } else if normalized < 7.0 {
        5.0
    } else {
        10.0
    };
    let step = magnitude * factor;
    let start = (lo / step).floor() * step;
    let end = (hi / step).ceil() * step;
    let count = ((end - start) / step).round() as usize;
    let ticks = (0..=count).map(|i| start + i as f64 * step).collect();
    (start, end, ticks)
}

/// A value of the column `name`, in its format.
fn value_text(table: &Table, name: &str, v: f64) -> String {
    match table.format_of(name) {
        Some(format) => crate::numfmt::text(format, v),
        None => fmt_num(v),
    }
}

/// An axis or legend label for the column `name`, in its format.
fn tick_text(table: &Table, name: &str, v: f64) -> String {
    match table.format_of(name) {
        Some(format) => crate::numfmt::axis_text(format, v),
        None if v.abs() >= crate::numfmt::AXIS_SHORT_FROM => {
            crate::numfmt::axis_text(&Default::default(), v)
        }
        None => fmt_num(v),
    }
}

/// To four significant digits: an end of a colour legend is a value of the data, not a round tick.
fn rounded(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let unit = 10f64.powi(v.abs().log10().floor() as i32 - 3);
    if unit >= 1.0 {
        (v / unit).round() * unit
    } else {
        format!("{v:.*}", (-unit.log10().round()) as usize)
            .parse()
            .unwrap_or(v)
    }
}

/// Formats a number compactly: no trailing zeros, at most six decimals.
fn fmt_num(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let text = format!("{v:.6}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}
