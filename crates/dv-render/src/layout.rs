//! Shapes worked out from a chart's rows before drawing, shared by the Vega-Lite spec and the
//! static SVG so both draw the same thing: treemap tiles, waterfall steps and box plot statistics.

use crate::table::{Cell, Table};

/// The (label, number) pairs of two columns, in row order. Rows without a number are skipped.
pub fn pairs(table: &Table, label_column: &str, value_column: &str) -> Vec<(String, f64)> {
    let li = table.column_index(label_column);
    let vi = table.column_index(value_column);
    table
        .rows
        .iter()
        .filter_map(|row| {
            let value = number(vi.and_then(|i| row.get(i)))?;
            Some((text(li.and_then(|i| row.get(i))), value))
        })
        .collect()
}

pub(crate) fn number(cell: Option<&Cell>) -> Option<f64> {
    match cell {
        Some(Cell::Number(n)) if n.is_finite() => Some(*n),
        _ => None,
    }
}

pub(crate) fn text(cell: Option<&Cell>) -> String {
    match cell {
        None | Some(Cell::Null) => "(blank)".into(),
        Some(Cell::Number(n)) => crate::summary::fmt_number(*n),
        Some(Cell::Bool(b)) => b.to_string(),
        Some(Cell::Text(s)) => s.clone(),
        Some(Cell::Time { text, .. }) => text.clone(),
    }
}

/// One treemap rectangle, in a unit square (0..1 on both axes, y down).
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub index: usize,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// Squarified treemap tiles for positive values (largest first, as close to square as the
/// `aspect` (width / height) of the drawing allows). Returns one tile per positive value,
/// with `index` pointing into `values`.
pub fn treemap(values: &[f64], aspect: f64) -> Vec<Tile> {
    let mut order: Vec<usize> = (0..values.len()).filter(|&i| values[i] > 0.0).collect();
    order.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
    let total: f64 = order.iter().map(|&i| values[i]).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    // Work in a rectangle of the drawing's shape with area 1 per unit of value, then scale back.
    let (width, height) = (aspect.max(0.01), 1.0);
    let scale = width * height / total;
    let mut tiles = Vec::new();
    let (mut x, mut y, mut w, mut h) = (0.0, 0.0, width, height);
    let mut row: Vec<usize> = Vec::new();
    let worst = |row: &[usize], side: f64| -> f64 {
        let areas: Vec<f64> = row.iter().map(|&i| values[i] * scale).collect();
        let sum: f64 = areas.iter().sum();
        let (max, min) = areas
            .iter()
            .fold((0.0f64, f64::MAX), |(a, b), v| (a.max(*v), b.min(*v)));
        let s2 = side * side;
        (s2 * max / (sum * sum)).max(sum * sum / (s2 * min))
    };
    let mut rest = order.as_slice();
    while !rest.is_empty() {
        let side = w.min(h);
        let next = rest[0];
        let mut with = row.clone();
        with.push(next);
        if row.is_empty() || worst(&with, side) <= worst(&row, side) {
            row = with;
            rest = &rest[1..];
            if !rest.is_empty() {
                continue;
            }
        }
        // Lay the row along the short side, then carry on in what is left.
        let sum: f64 = row.iter().map(|&i| values[i] * scale).sum();
        if w >= h {
            let thick = sum / h;
            let mut cy = y;
            for &i in &row {
                let len = values[i] * scale / thick;
                tiles.push(Tile {
                    index: i,
                    x0: x,
                    y0: cy,
                    x1: x + thick,
                    y1: cy + len,
                });
                cy += len;
            }
            x += thick;
            w -= thick;
        } else {
            let thick = sum / w;
            let mut cx = x;
            for &i in &row {
                let len = values[i] * scale / thick;
                tiles.push(Tile {
                    index: i,
                    x0: cx,
                    y0: y,
                    x1: cx + len,
                    y1: y + thick,
                });
                cx += len;
            }
            y += thick;
            h -= thick;
        }
        row.clear();
    }
    for tile in &mut tiles {
        tile.x0 /= width;
        tile.x1 /= width;
    }
    tiles
}

/// What a waterfall bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Increase,
    Decrease,
    Total,
}

impl StepKind {
    pub fn label(self) -> &'static str {
        match self {
            StepKind::Increase => "Increase",
            StepKind::Decrease => "Decrease",
            StepKind::Total => "Total",
        }
    }
}

/// One waterfall bar: from `start` to `end` on the value axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub label: String,
    pub start: f64,
    pub end: f64,
    pub kind: StepKind,
}

/// The name of the closing bar of a waterfall.
pub const WATERFALL_TOTAL: &str = "Total";

/// Waterfall bars: each value moves the running total up or down from where the last one
/// ended, and a last bar shows the total from zero.
pub fn waterfall(values: &[(String, f64)]) -> Vec<Step> {
    let mut running = 0.0;
    let mut steps: Vec<Step> = values
        .iter()
        .map(|(label, delta)| {
            let start = running;
            running += delta;
            let kind = if *delta < 0.0 {
                StepKind::Decrease
            } else {
                StepKind::Increase
            };
            Step {
                label: label.clone(),
                start,
                end: running,
                kind,
            }
        })
        .collect();
    if !steps.is_empty() {
        steps.push(Step {
            label: WATERFALL_TOTAL.into(),
            start: 0.0,
            end: running,
            kind: StepKind::Total,
        });
    }
    steps
}

/// A box plot's numbers for one group: the box from the lower to the upper quartile, the
/// whiskers to the furthest values within 1.5 box lengths, and the values past them.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxStats {
    pub label: String,
    pub low: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub high: f64,
    pub outliers: Vec<f64>,
}

/// Box plot statistics per group, groups in the order they first appear. Quartiles are
/// interpolated as in Vega-Lite (and DuckDB's `quantile_cont`).
pub fn box_stats(values: &[(String, f64)]) -> Vec<BoxStats> {
    let mut groups: Vec<(String, Vec<f64>)> = Vec::new();
    for (label, v) in values {
        match groups.iter_mut().find(|g| g.0 == *label) {
            Some(group) => group.1.push(*v),
            None => groups.push((label.clone(), vec![*v])),
        }
    }
    groups
        .into_iter()
        .map(|(label, mut vs)| {
            vs.sort_by(f64::total_cmp);
            let q = |p: f64| {
                let at = p * (vs.len() - 1) as f64;
                let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
                vs[lo] + (vs[hi] - vs[lo]) * (at - lo as f64)
            };
            let (q1, median, q3) = (q(0.25), q(0.5), q(0.75));
            let reach = 1.5 * (q3 - q1);
            let inside = |v: &&f64| **v >= q1 - reach && **v <= q3 + reach;
            let low = vs.iter().find(inside).copied().unwrap_or(q1);
            let high = vs.iter().rev().find(inside).copied().unwrap_or(q3);
            let outliers = vs.iter().filter(|v| !inside(v)).copied().collect();
            BoxStats {
                label,
                low,
                q1,
                median,
                q3,
                high,
                outliers,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn treemap_tiles_fill_the_square_with_areas_in_proportion() {
        let values = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0, 0.0];
        let tiles = treemap(&values, 1.5);
        assert_eq!(tiles.len(), 7, "the zero value gets no tile");
        let total: f64 = values.iter().sum();
        for tile in &tiles {
            let area = (tile.x1 - tile.x0) * (tile.y1 - tile.y0);
            assert!((area - values[tile.index] / total).abs() < 1e-9, "{tile:?}");
            assert!(tile.x0 >= -1e-9 && tile.x1 <= 1.0 + 1e-9 && tile.y1 <= 1.0 + 1e-9);
        }
        assert_eq!(tiles[0].index, 0, "largest first");
    }

    #[test]
    fn waterfall_runs_up_and_down_then_totals() {
        let steps = waterfall(&[
            ("Sales".into(), 10.0),
            ("Costs".into(), -4.0),
            ("Tax".into(), -1.0),
        ]);
        let ends: Vec<(f64, f64, StepKind)> =
            steps.iter().map(|s| (s.start, s.end, s.kind)).collect();
        assert_eq!(
            ends,
            vec![
                (0.0, 10.0, StepKind::Increase),
                (10.0, 6.0, StepKind::Decrease),
                (6.0, 5.0, StepKind::Decrease),
                (0.0, 5.0, StepKind::Total),
            ]
        );
    }

    #[test]
    fn box_stats_find_quartiles_and_outliers() {
        let values: Vec<(String, f64)> = [1.0, 2.0, 3.0, 4.0, 5.0, 100.0]
            .iter()
            .map(|v| ("a".to_string(), *v))
            .collect();
        let stats = &box_stats(&values)[0];
        assert_eq!((stats.q1, stats.median, stats.q3), (2.25, 3.5, 4.75));
        assert_eq!((stats.low, stats.high), (1.0, 5.0));
        assert_eq!(stats.outliers, vec![100.0]);
    }

    #[test]
    fn gauge_ends_on_a_round_number() {
        let o = dv_core::ChartOptions::default();
        assert_eq!(o.gauge_end(73.0), 100.0);
        assert_eq!(o.gauge_end(180.0), 200.0);
        assert_eq!(o.gauge_end(2100.0), 2500.0);
        assert_eq!(o.gauge_end(0.0), 1.0);
        let set = dv_core::ChartOptions {
            gauge_max: Some(80.0),
            ..Default::default()
        };
        assert_eq!(set.gauge_end(73.0), 80.0);
    }
}
