//! Chooses which raw rows a chart draws when there are more than it can show.
//!
//! An even sample alone loses what people look for in a scatter plot: one outlier in five
//! million rows has a 1 in 500 chance of being among 10,000 points. So rows are picked in
//! three steps, each within the row cap:
//!
//! 1. The rows with the lowest and highest value of each measured field, for each group
//!    (the colour of a scatter plot, the category of a box plot).
//! 2. For a scatter plot, one row from every occupied cell of a grid over the chart, for each
//!    group, so a point with nothing near it is always drawn. The grid is as fine as fits in
//!    half the cap.
//! 3. One row from each of equal stretches of the rest, so dense areas still look dense. The
//!    row is at a pseudo-random place in its stretch: taking every n-th row would show only
//!    one weekday of daily data when n is a multiple of 7.
//!
//! The choice depends only on the rows, so a chart does not change when it is drawn again.

use std::collections::{HashMap, HashSet};

use arrow::array::{Array, AsArray};
use arrow::compute::cast;
use arrow::datatypes::{DataType, Float64Type, Int64Type};
use arrow::record_batch::RecordBatch;

use crate::RenderError;
use crate::table::{Kind, arrow_error};

/// The fields a sample is chosen by. A field that is missing from the rows is ignored.
#[derive(Debug, Clone, Copy, Default)]
pub struct SampleBy<'a> {
    /// Horizontal position, for the grid.
    pub x: Option<&'a str>,
    /// Vertical position, for the grid.
    pub y: Option<&'a str>,
    /// Another field whose lowest and highest values are kept, such as the size.
    pub also: Option<&'a str>,
    /// The field that splits rows into groups.
    pub group: Option<&'a str>,
}

/// Cells along each side of the finest grid. A cell is then about 3 pixels of a chart.
const GRID: f64 = 256.0;
const GRID_BITS: u32 = 8;
/// Group number of a row that cannot be drawn, because its position is empty.
const HIDDEN: u16 = u16::MAX;

/// The rows to draw, ascending: all of them when they fit in `cap`, otherwise `cap` of them
/// (fewer only when fewer have a position).
pub fn choose(
    batches: &[RecordBatch],
    cap: usize,
    by: SampleBy<'_>,
) -> Result<Vec<usize>, RenderError> {
    let total: usize = batches.iter().map(RecordBatch::num_rows).sum();
    if total <= cap {
        return Ok((0..total).collect());
    }
    let x = by.x.map(|f| numbers(batches, f)).transpose()?.flatten();
    let y = by.y.map(|f| numbers(batches, f)).transpose()?.flatten();
    let also = by.also.map(|f| numbers(batches, f)).transpose()?.flatten();
    let mut groups = match by.group {
        Some(field) => groups(batches, field)?,
        None => None,
    }
    .unwrap_or_else(|| vec![0; total]);
    for position in [&x, &y].into_iter().flatten() {
        for (group, value) in groups.iter_mut().zip(position) {
            if value.is_nan() {
                *group = HIDDEN;
            }
        }
    }

    let mut kept = vec![false; total];
    let mut count = 0;
    let keep = |rows: Vec<usize>, kept: &mut Vec<bool>, count: &mut usize| {
        for row in rows {
            if !std::mem::replace(&mut kept[row], true) {
                *count += 1;
            }
        }
    };

    let measured: Vec<&Vec<f64>> = [&x, &y, &also].into_iter().flatten().collect();
    let half = cap / 2;
    let per_group = extremes(&measured, &groups);
    if per_group.len() <= half {
        keep(per_group, &mut kept, &mut count);
    } else {
        // Too many groups for each to keep its own: keep those of the whole chart.
        let all: Vec<u16> = groups
            .iter()
            .map(|g| if *g == HIDDEN { HIDDEN } else { 0 })
            .collect();
        let overall = extremes(&measured, &all);
        if overall.len() <= cap {
            keep(overall, &mut kept, &mut count);
        }
    }
    if let (Some(x), Some(y)) = (&x, &y) {
        let rows = one_per_cell(x, y, &groups, &kept, half.saturating_sub(count));
        keep(rows, &mut kept, &mut count);
    }

    let open = |row: usize, kept: &[bool]| groups[row] != HIDDEN && !kept[row];
    let rest = (0..total).filter(|&row| open(row, &kept)).count();
    let wanted = (cap - count).min(rest);
    let mut stretch = 0;
    let mut seen = 0;
    for row in 0..total {
        if stretch == wanted {
            break;
        }
        if !open(row, &kept) {
            continue;
        }
        if seen == row_in_stretch(stretch, wanted, rest) {
            kept[row] = true;
        }
        seen += 1;
        if seen == boundary(stretch + 1, wanted, rest) {
            stretch += 1;
        }
    }
    Ok((0..total).filter(|&row| kept[row]).collect())
}

/// Where stretch `i` of `count` starts among `rows` rows. Computed in 64 bits: `usize` has 32
/// in WebAssembly, where `i * rows` is too large from about 86,000 rows.
fn boundary(i: usize, count: usize, rows: usize) -> usize {
    (i as u64 * rows as u64 / count as u64) as usize
}

/// The row taken from stretch `i`: the same one every time, but at no fixed spacing.
fn row_in_stretch(i: usize, count: usize, rows: usize) -> usize {
    let start = boundary(i, count, rows);
    let length = boundary(i + 1, count, rows) - start;
    // SplitMix64, a small and well-spread hash of the stretch's number.
    let mut z = (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    start + ((z ^ (z >> 31)) % length as u64) as usize
}

/// The first row with the lowest and the first with the highest value of each field, per group.
fn extremes(fields: &[&Vec<f64>], groups: &[u16]) -> Vec<usize> {
    let mut rows = HashSet::new();
    for values in fields {
        // Lowest and highest row by group number; groups are numbered from 0.
        let mut ends: Vec<Option<(usize, usize)>> = Vec::new();
        for (row, (&value, &group)) in values.iter().zip(groups).enumerate() {
            if group == HIDDEN || value.is_nan() {
                continue;
            }
            let group = usize::from(group);
            if group >= ends.len() {
                ends.resize(group + 1, None);
            }
            match &mut ends[group] {
                Some((low, high)) => {
                    if value < values[*low] {
                        *low = row;
                    }
                    if value > values[*high] {
                        *high = row;
                    }
                }
                end => *end = Some((row, row)),
            }
        }
        rows.extend(
            ends.into_iter()
                .flatten()
                .flat_map(|(low, high)| [low, high]),
        );
    }
    rows.into_iter().collect()
}

/// One row from every grid cell, per group, that holds no kept row yet. Cells are doubled in
/// size until at most `budget` rows are needed. Empty when even one cell per group is too many.
fn one_per_cell(x: &[f64], y: &[f64], groups: &[u16], kept: &[bool], budget: usize) -> Vec<usize> {
    let across = cells(x, groups);
    let up = cells(y, groups);
    // The first row of each finest cell (a kept one if there is any).
    let mut first: HashMap<(u16, u8, u8), usize> = HashMap::new();
    for (row, &group) in groups.iter().enumerate() {
        if group == HIDDEN {
            continue;
        }
        let chosen = first
            .entry((group, across(x[row]), up(y[row])))
            .or_insert(row);
        if kept[row] && !kept[*chosen] {
            *chosen = row;
        }
    }
    for shift in 0..=GRID_BITS {
        let mut coarse: HashMap<(u16, u16, u16), usize> = HashMap::new();
        for (&(group, cx, cy), &row) in &first {
            let key = (group, u16::from(cx) >> shift, u16::from(cy) >> shift);
            let chosen = coarse.entry(key).or_insert(row);
            // A kept row covers the cell; otherwise the first row, whatever the map's order.
            if (!kept[row], row) < (!kept[*chosen], *chosen) {
                *chosen = row;
            }
        }
        let rows: Vec<usize> = coarse.into_values().filter(|&row| !kept[row]).collect();
        if rows.len() <= budget {
            return rows;
        }
    }
    Vec::new()
}

/// Maps a value to its cell along one side of the finest grid.
fn cells(values: &[f64], groups: &[u16]) -> impl Fn(f64) -> u8 {
    let (low, high) = values
        .iter()
        .zip(groups)
        .filter(|(_, group)| **group != HIDDEN)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (v, _)| {
            (low.min(*v), high.max(*v))
        });
    // Halved first, so the widest possible range does not overflow.
    let span = high / 2.0 - low / 2.0;
    move |value| {
        if span > 0.0 {
            // `as` saturates, so the highest value is in the last cell.
            ((value / 2.0 - low / 2.0) / span * GRID) as u8
        } else {
            0
        }
    }
}

/// A field as numbers, with NaN for empty values. Text becomes the order it first appears in,
/// as a category axis shows it. `None` when the rows have no such field.
fn numbers(batches: &[RecordBatch], field: &str) -> Result<Option<Vec<f64>>, RenderError> {
    let mut out = Vec::new();
    let mut codes: HashMap<String, f64> = HashMap::new();
    for batch in batches {
        let Some(column) = batch.column_by_name(field) else {
            return Ok(None);
        };
        match Kind::of(column.data_type()) {
            Kind::Quantitative => {
                let cast = cast(column, &DataType::Float64).map_err(arrow_error)?;
                out.extend(
                    cast.as_primitive::<Float64Type>()
                        .iter()
                        .map(|v| v.filter(|v| v.is_finite()).unwrap_or(f64::NAN)),
                );
            }
            Kind::Temporal => {
                let cast = cast(column, &DataType::Int64).map_err(arrow_error)?;
                out.extend(
                    cast.as_primitive::<Int64Type>()
                        .iter()
                        .map(|v| v.map_or(f64::NAN, |v| v as f64)),
                );
            }
            Kind::Nominal => {
                let text = cast(column, &DataType::Utf8).map_err(arrow_error)?;
                for value in text.as_string::<i32>() {
                    let value = value.unwrap_or_default();
                    let code = match codes.get(value) {
                        Some(code) => *code,
                        None => {
                            let next = codes.len() as f64;
                            codes.insert(value.to_string(), next);
                            next
                        }
                    };
                    out.push(code);
                }
            }
        }
    }
    Ok(Some(out))
}

/// Each row's group number. `None` when the rows have no such field, when it is a measured
/// value rather than a category, or when there are too many categories to tell apart.
fn groups(batches: &[RecordBatch], field: &str) -> Result<Option<Vec<u16>>, RenderError> {
    let nominal = batches
        .first()
        .and_then(|batch| batch.column_by_name(field))
        .is_some_and(|column| Kind::of(column.data_type()) == Kind::Nominal);
    if !nominal {
        return Ok(None);
    }
    let codes = numbers(batches, field)?.unwrap_or_default();
    Ok(codes
        .into_iter()
        .map(|code| (code < f64::from(HIDDEN)).then_some(code as u16))
        .collect())
}
