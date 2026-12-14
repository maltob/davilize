use std::sync::Arc;

use arrow::array::{ArrayRef, Date32Array, Float64Array, Int64Array, StringArray};
use arrow::record_batch::RecordBatch;
use dv_core::{Aggregate, ChartType, Encodings, Measure, Visual};
use serde_json::{Value, json};

use crate::html::{Scripts, escape_html, html_dashboards, html_report, json_for_script};
use crate::table::{Table, excel_serial};
use crate::vegalite::SCHEMA;
use crate::{
    ChartPlacement, DashboardView, RenderError, Rendered, prepare, prepare_with_cap, raster, svg,
    xlsx,
};

fn visual(id: &str, chart: ChartType, encodings: Encodings) -> Visual {
    Visual {
        options: Default::default(),
        id: id.into(),
        title: format!("Title {id}"),
        dataset: "sales".into(),
        chart,
        encodings,
        dimensions: vec![],
        measures: vec![],
        filters: vec![],
        sort: None,
        limit: None,
    }
}

fn enc(x: &str, y: &str) -> Encodings {
    Encodings {
        x: Some(x.into()),
        y: Some(y.into()),
        color: None,
        size: None,
    }
}

fn batch(columns: Vec<(&str, ArrayRef)>) -> RecordBatch {
    RecordBatch::try_from_iter(columns).unwrap()
}

fn regions() -> RecordBatch {
    batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["North", "South"])) as ArrayRef,
        ),
        (
            "total_revenue",
            Arc::new(Float64Array::from(vec![150.0, 60.0])) as ArrayRef,
        ),
    ])
}

#[test]
fn bar_spec_matches_golden() {
    let v = Visual {
        options: Default::default(),
        title: "Revenue by region".into(),
        ..visual(
            "revenue_by_region",
            ChartType::Bar,
            enc("region", "total_revenue"),
        )
    };
    let rendered = prepare(&v, &[regions()]).unwrap();
    let expected = json!({
        "$schema": SCHEMA,
        "title": "Revenue by region",
        "description": "Revenue by region",
        "data": {"values": [
            {"region": "North", "total_revenue": 150.0},
            {"region": "South", "total_revenue": 60.0}
        ]},
        "width": 640,
        "height": 400,
        "config": crate::style::chart_config(),
        "mark": {"type": "bar", "tooltip": true},
        "encoding": {
            "x": {"field": "region", "type": "nominal", "sort": null, "title": "Region"},
            "y": {"field": "total_revenue", "type": "quantitative", "title": "Total revenue",
                  "axis": {"labelExpr": rendered.spec["encoding"]["y"]["axis"]["labelExpr"]}}
        },
        "usermeta": {"chart": "bar", "x": "region", "y": "total_revenue", "color": null, "size": null,
                     "labels": {"region": "Region", "total_revenue": "Total revenue"}}
    });
    assert_eq!(rendered.spec, expected);
    assert!(rendered.notes.is_empty());
}

#[test]
fn line_spec_adds_colour_and_points() {
    let batches = [batch(vec![
        (
            "day",
            Arc::new(StringArray::from(vec!["Mon", "Mon", "Tue"])) as ArrayRef,
        ),
        (
            "v",
            Arc::new(Float64Array::from(vec![1.0, 2.0, 3.0])) as ArrayRef,
        ),
        (
            "g",
            Arc::new(StringArray::from(vec!["a", "b", "a"])) as ArrayRef,
        ),
    ])];
    let mut encodings = enc("day", "v");
    encodings.color = Some("g".into());
    let v = visual("line", ChartType::Line, encodings);
    let spec = prepare(&v, &batches).unwrap().spec;
    assert_eq!(
        spec["mark"],
        json!({"type": "line", "point": true, "tooltip": true})
    );
    assert_eq!(
        spec["encoding"]["color"],
        json!({"field": "g", "type": "nominal", "title": "G"})
    );
}

fn number(cell: &crate::Cell) -> f64 {
    match cell {
        crate::Cell::Number(v) => *v,
        other => panic!("expected a number, got {other:?}"),
    }
}

fn floats(values: impl IntoIterator<Item = f64>) -> ArrayRef {
    Arc::new(Float64Array::from_iter_values(values))
}

/// A dense cloud of `n` points in a small square, in no order.
fn cloud(n: usize) -> (Vec<f64>, Vec<f64>) {
    (0..n)
        .map(|i| {
            let i = i as f64;
            (
                40.0 + (i * 0.618_034).fract() * 10.0,
                40.0 + (i * 0.754_878).fract() * 10.0,
            )
        })
        .unzip()
}

#[test]
fn scatter_sample_spreads_over_the_rows_and_is_noted() {
    let n = 100_000;
    let batches = [batch(vec![
        ("x", floats((0..n).map(|i| i as f64))),
        ("y", floats((0..n).map(|i| (i % 7) as f64))),
    ])];
    let v = visual("scatter", ChartType::Scatter, enc("x", "y"));
    let rendered = prepare_with_cap(&v, &batches, 1000).unwrap();
    assert_eq!(rendered.table.total_rows, n);
    assert_eq!(rendered.table.rows.len(), 1000);
    let picked: Vec<f64> = rendered.table.rows.iter().map(|r| number(&r[0])).collect();
    assert!(picked.is_sorted(), "rows keep their order");
    assert_eq!((picked[0], picked[999]), (0.0, (n - 1) as f64));
    // Every tenth of the rows gives about a tenth of the sample.
    for tenth in 0..10 {
        let range = (tenth * n / 10) as f64..((tenth + 1) * n / 10) as f64;
        let share = picked.iter().filter(|v| range.contains(v)).count();
        assert!((80..=120).contains(&share), "tenth {tenth}: {share}");
    }
    assert_eq!(
        rendered.notes,
        vec![
            "Showing 1000 of 100000 points (a sample that keeps the lowest and highest values)"
                .to_string()
        ]
    );
    assert_eq!(
        rendered.spec["title"]["subtitle"],
        json!(rendered.notes.join(" | "))
    );
    let again = prepare_with_cap(&v, &batches, 1000).unwrap();
    assert_eq!(rendered.table, again.table, "the same rows every time");
}

#[test]
fn scatter_sample_keeps_every_point_that_stands_alone() {
    let (mut x, mut y) = cloud(200_000);
    // Extremes, and points inside the range that only the grid finds.
    let alone = [
        (0.0, 45.0),
        (45.0, 0.0),
        (100.0, 100.0),
        (20.0, 70.0),
        (80.0, 30.0),
    ];
    for (i, (px, py)) in alone.iter().enumerate() {
        x[i * 33_333 + 17] = *px;
        y[i * 33_333 + 17] = *py;
    }
    // Split over two batches, so row numbers run across them.
    let split = 90_000;
    let batches = [
        batch(vec![
            ("x", floats(x[..split].to_vec())),
            ("y", floats(y[..split].to_vec())),
        ]),
        batch(vec![
            ("x", floats(x[split..].to_vec())),
            ("y", floats(y[split..].to_vec())),
        ]),
    ];
    let v = visual("scatter", ChartType::Scatter, enc("x", "y"));
    let rendered = prepare_with_cap(&v, &batches, 1000).unwrap();
    assert_eq!(rendered.table.rows.len(), 1000);
    for (px, py) in alone {
        assert!(
            rendered
                .table
                .rows
                .iter()
                .any(|r| number(&r[0]) == px && number(&r[1]) == py),
            "({px}, {py}) is missing"
        );
    }
}

#[test]
fn scatter_sample_keeps_rare_colours_and_the_extremes_of_size() {
    let n = 50_000;
    let (x, y) = cloud(n);
    let mut colours = vec!["common"; n];
    colours[31_234] = "rare";
    let mut sizes = vec![5.0; n];
    sizes[41_111] = 99.0;
    let batches = [batch(vec![
        ("x", floats(x)),
        ("y", floats(y)),
        ("c", Arc::new(StringArray::from(colours)) as ArrayRef),
        ("s", floats(sizes)),
    ])];
    let mut encodings = enc("x", "y");
    encodings.color = Some("c".into());
    encodings.size = Some("s".into());
    let rendered =
        prepare_with_cap(&visual("s", ChartType::Scatter, encodings), &batches, 100).unwrap();
    let rows = &rendered.table.rows;
    assert_eq!(rows.len(), 100);
    assert!(
        rows.iter()
            .any(|r| r[2] == crate::Cell::Text("rare".into()))
    );
    assert!(rows.iter().any(|r| number(&r[3]) == 99.0));
}

#[test]
fn scatter_sample_holds_to_the_cap_in_awkward_cases() {
    let n = 5_000;
    let v = |color: Option<&str>| {
        let mut encodings = enc("x", "y");
        encodings.color = color.map(Into::into);
        visual("s", ChartType::Scatter, encodings)
    };
    // A colour per row: no group can keep its own extremes.
    let ids: Vec<String> = (0..n).map(|i| format!("id{i}")).collect();
    let (x, y) = cloud(n);
    let many = [batch(vec![
        ("x", floats(x)),
        ("y", floats(y)),
        ("c", Arc::new(StringArray::from(ids)) as ArrayRef),
    ])];
    for cap in [1, 2, 10, 4_999] {
        let rendered = prepare_with_cap(&v(Some("c")), &many, cap).unwrap();
        assert_eq!(rendered.table.rows.len(), cap);
    }
    // One value throughout, and the widest possible range.
    let flat = [batch(vec![
        ("x", floats((0..n).map(|_| 3.0))),
        (
            "y",
            floats((0..n).map(|i| if i == 9 { f64::MAX } else { f64::MIN })),
        ),
    ])];
    let rendered = prepare_with_cap(&v(None), &flat, 10).unwrap();
    assert_eq!(rendered.table.rows.len(), 10);
    assert!(
        rendered
            .table
            .rows
            .iter()
            .any(|r| number(&r[1]) == f64::MAX)
    );
    // Rows without a position are not drawn, so they take no place in the sample.
    let gaps = [batch(vec![
        ("x", floats((0..n).map(|i| i as f64))),
        (
            "y",
            Arc::new(Float64Array::from_iter(
                (0..n).map(|i| (i % 1000 == 0).then_some(i as f64)),
            )) as ArrayRef,
        ),
    ])];
    let rendered = prepare_with_cap(&v(None), &gaps, 10).unwrap();
    assert_eq!(rendered.table.rows.len(), 5);
    assert!(
        rendered
            .table
            .rows
            .iter()
            .all(|r| r[1] != crate::Cell::Null)
    );
}

#[test]
fn box_plot_sample_keeps_each_category_and_its_range() {
    let n = 60_000;
    let labels: Vec<&str> = (0..n)
        .map(|i| if i == 777 { "small" } else { "big" })
        .collect();
    let mut values: Vec<f64> = (0..n).map(|i| (i % 101) as f64).collect();
    values[12_345] = 900.0;
    values[54_321] = -900.0;
    let batches = [batch(vec![
        ("g", Arc::new(StringArray::from(labels)) as ArrayRef),
        ("v", floats(values)),
    ])];
    let v = visual("b", ChartType::Boxplot, enc("g", "v"));
    let rendered = prepare_with_cap(&v, &batches, 2_000).unwrap();
    let stats = crate::layout::box_stats(&crate::layout::pairs(&rendered.table, "g", "v"));
    assert_eq!(stats.len(), 2);
    let big = stats.iter().find(|s| s.label == "big").unwrap();
    assert!((big.median - 50.0).abs() < 3.0, "median {}", big.median);
    assert_eq!((big.low, big.high), (0.0, 100.0));
    assert!(big.outliers.contains(&900.0) && big.outliers.contains(&-900.0));
}

#[test]
fn a_workbook_lists_more_rows_than_a_scatter_plot_draws() {
    let n = 30_000;
    let (x, y) = cloud(n);
    let batches = [batch(vec![("x", floats(x)), ("y", floats(y))])];
    let v = visual("s", ChartType::Scatter, enc("x", "y"));
    let drawn = prepare(&v, &batches).unwrap();
    assert_eq!(drawn.table.rows.len(), crate::MAX_POINTS);
    let listed = crate::prepare_for_workbook(&v, &batches).unwrap();
    assert_eq!(listed.table.rows.len(), n);
    assert!(listed.notes.is_empty());
}

#[test]
fn aggregated_charts_keep_the_first_rows_when_capped() {
    let batches = [regions()];
    let table = Table::from_batches(&batches, 1).unwrap();
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0][0], crate::Cell::Text("North".into()));
}

#[test]
fn table_grid_repeats_every_column_and_keeps_row_order() {
    let v = visual("grid", ChartType::Table, Encodings::default());
    let rendered = prepare(&v, &[regions()]).unwrap();
    assert_eq!(
        rendered.spec["repeat"]["column"],
        json!(["region", "total_revenue"])
    );
    assert_eq!(rendered.spec["data"]["values"][1]["__row"], json!(1));
    assert_eq!(
        rendered.spec["spec"]["encoding"]["text"]["field"],
        json!({"repeat": "column"})
    );
}

#[test]
fn heatmap_needs_a_colour_measure() {
    let v = visual("heat", ChartType::Heatmap, enc("region", "total_revenue"));
    let err = prepare(&v, &[regions()]).unwrap_err();
    assert!(matches!(
        err,
        RenderError::MissingEncoding {
            chart: "heatmap",
            channel: "color",
            ..
        }
    ));
}

#[test]
fn unknown_field_is_reported_with_the_visual_id() {
    let v = visual("bad", ChartType::Bar, enc("nope", "total_revenue"));
    let err = prepare(&v, &[regions()]).unwrap_err();
    assert_eq!(
        err.to_string(),
        "visual 'bad': field 'nope' is not in the query result"
    );
}

#[test]
fn table_uses_all_result_columns() {
    // A grouped visual's columns are its dimensions followed by measure aliases.
    let mut v = visual("g", ChartType::Table, Encodings::default());
    v.measures = vec![Measure {
        field: "revenue".into(),
        agg: Aggregate::Sum,
        alias: Some("total_revenue".into()),
    }];
    let rendered = prepare(&v, &[regions()]).unwrap();
    assert_eq!(rendered.table.columns.len(), 2);
}

#[test]
fn temporal_columns_get_excel_serials() {
    let batches = [batch(vec![
        ("day", Arc::new(Date32Array::from(vec![0, 1])) as ArrayRef),
        ("v", Arc::new(Int64Array::from(vec![1, 2])) as ArrayRef),
    ])];
    let table = Table::from_batches(&batches, 10).unwrap();
    match &table.rows[0][0] {
        crate::Cell::Time { serial, .. } => assert_eq!(*serial, 25569.0),
        other => panic!("expected a time cell, got {other:?}"),
    }
    assert_eq!(
        excel_serial(&arrow::datatypes::DataType::Date32, 1),
        25570.0
    );
}

#[test]
fn script_json_cannot_close_the_script_element() {
    let value = json!({"t": "</script><script>alert(1)</script> <!-- &"});
    let text = json_for_script(&value);
    assert!(!text.contains('<'));
    assert!(!text.contains('>'));
    assert!(!text.contains('&'));
    assert!(text.contains("\\u003c/script\\u003e"));
}

#[test]
fn html_escapes_titles_and_keeps_data_out_of_markup() {
    let mut v = visual("evil", ChartType::Bar, enc("region", "total_revenue"));
    v.title = "<img src=x onerror=alert(1)> & \"quotes\"".into();
    let batches = [batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec![
                "</script><script>alert(2)</script>",
            ])) as ArrayRef,
        ),
        (
            "total_revenue",
            Arc::new(Float64Array::from(vec![1.0])) as ArrayRef,
        ),
    ])];
    let rendered = prepare(&v, &batches).unwrap();
    let page = html_report("Report <b>", &[rendered], &Scripts::Cdn).unwrap();

    assert!(page.starts_with("<!doctype html>"));
    assert!(page.contains("&lt;img src=x onerror=alert(1)&gt; &amp; &quot;quotes&quot;"));
    assert!(page.contains("<title>Report &lt;b&gt;</title>"));
    assert!(!page.contains("<img src=x"));
    assert!(!page.contains("alert(2)</script>"));
    // Three library tags and one inline block: exactly four closing tags.
    assert_eq!(page.matches("</script>").count(), 4);
    assert!(page.contains("cdn.jsdelivr.net/npm/vega@6.4.0"));
    // Every CDN script is pinned by an integrity hash.
    assert_eq!(page.matches("integrity=\"sha384-").count(), 3);
    assert_eq!(page.matches("crossorigin=\"anonymous\"").count(), 3);
    assert_eq!(escape_html("'"), "&#x27;");
}

#[test]
fn html_inline_mode_rejects_vendored_markup_that_would_break_out() {
    let rendered = prepare(
        &visual("v", ChartType::Bar, enc("region", "total_revenue")),
        &[regions()],
    )
    .unwrap();
    let err = html_report(
        "r",
        &[rendered],
        &Scripts::Inline {
            vega: "var a = '</SCRIPT>';",
            vega_lite: "",
            vega_embed: "",
        },
    )
    .unwrap_err();
    assert!(matches!(err, RenderError::Output(_)));
}

/// A bar chart rendered from the regions batch, with the given title.
fn dashboard_chart(id: &str, title: &str) -> Rendered {
    let mut v = visual(id, ChartType::Bar, enc("region", "total_revenue"));
    v.title = title.into();
    prepare(&v, &[regions()]).unwrap()
}

fn placed(x: u32, y: u32, w: u32, h: u32, title: &str) -> ChartPlacement {
    ChartPlacement {
        x,
        y,
        w,
        h,
        chart: dashboard_chart(&format!("c{x}{y}"), title),
    }
}

fn dashboard(charts: Vec<ChartPlacement>) -> DashboardView {
    DashboardView {
        id: "overview".into(),
        title: "Overview".into(),
        columns: 12,
        row_height: 80,
        charts,
    }
}

#[test]
fn dashboard_cells_are_placed_on_a_css_grid() {
    let page = html_dashboards(
        "Sales",
        &[dashboard(vec![
            placed(0, 0, 6, 4, "Left"),
            placed(6, 0, 6, 4, "Right"),
        ])],
        &Scripts::Cdn,
    )
    .unwrap();
    assert!(page.contains("grid-template-columns: repeat(12, 1fr); grid-auto-rows: 80px"));
    assert!(page.contains("grid-column: 1 / span 6; grid-row: 1 / span 4"));
    assert!(page.contains("grid-column: 7 / span 6; grid-row: 1 / span 4"));
    assert!(page.contains("<section class=\"dashboard\" id=\"dashboard-overview\">"));
    assert!(page.contains("<h2>Overview</h2>"));
    assert_eq!(page.matches("class=\"dash-item\"").count(), 2);
    assert!(page.contains("id=\"chart-0\"") && page.contains("id=\"chart-1\""));
    assert!(page.contains("cdn.jsdelivr.net/npm/vega@6.4.0"));
}

#[test]
fn dashboard_items_are_written_in_reading_order() {
    // Given out of order, cells appear top to bottom, then left to right, and the
    // chart ids (which index the specs) follow the same order.
    let page = html_dashboards(
        "Sales",
        &[dashboard(vec![
            placed(6, 4, 6, 2, "Bottom right"),
            placed(0, 4, 6, 2, "Bottom left"),
            placed(6, 0, 6, 4, "Top right"),
            placed(0, 0, 6, 4, "Top left"),
        ])],
        &Scripts::Cdn,
    )
    .unwrap();
    let at = |needle: &str| {
        page.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing"))
    };
    assert!(at("<h3>Top left</h3>") < at("<h3>Top right</h3>"));
    assert!(at("<h3>Top right</h3>") < at("<h3>Bottom left</h3>"));
    assert!(at("<h3>Bottom left</h3>") < at("<h3>Bottom right</h3>"));
    assert!(at("id=\"chart-0\"") < at("<h3>Top right</h3>"));
    assert!(at("id=\"chart-0\"") > at("<h3>Top left</h3>"));
    assert!(at("id=\"chart-1\"") < at("id=\"chart-2\""));
}

#[test]
fn dashboards_stack_in_one_column_on_phones() {
    let page = html_dashboards(
        "Sales",
        &[dashboard(vec![placed(0, 0, 6, 4, "A")])],
        &Scripts::Cdn,
    )
    .unwrap();
    assert!(page.contains("@media (max-width: 700px)"));
    assert!(page.contains("grid-template-columns: 1fr !important"));
    assert!(page.contains("grid-column: auto !important"));
    assert!(page.contains("grid-row: auto !important"));
    assert!(page.contains("height: calc(var(--rows) * var(--row-px))"));
    assert!(page.contains("--rows: 4"));
}

#[test]
fn dashboard_table_chart_shows_its_title_once() {
    // The card's heading is the only title: the table's Vega title is left out of the page.
    let mut v = visual(
        "t",
        ChartType::Table,
        Encodings {
            x: None,
            y: None,
            color: None,
            size: None,
        },
    );
    v.title = "Unique table title".into();
    let chart = prepare(&v, &[regions()]).unwrap();
    let view = dashboard(vec![ChartPlacement {
        x: 0,
        y: 0,
        w: 6,
        h: 4,
        chart,
    }]);
    let page = html_dashboards("Sales", &[view], &Scripts::Cdn).unwrap();
    assert_eq!(page.matches("Unique table title").count(), 1);
    assert!(page.contains("<h3>Unique table title</h3>"));
}

#[test]
fn dashboard_titles_are_escaped() {
    let hostile = "<img src=x onerror=alert(1)> & \"q\" </script><script>x()</script>";
    let mut view = dashboard(vec![placed(0, 0, 12, 2, hostile)]);
    view.title = hostile.into();
    let page = html_dashboards(hostile, &[view], &Scripts::Cdn).unwrap();
    assert!(!page.contains("<img src=x"));
    assert!(!page.contains("</script><script>x()"));
    assert!(page.contains("&lt;img src=x onerror=alert(1)&gt; &amp; &quot;q&quot;"));
    assert!(page.contains("<title>&lt;img"));
    // Three library tags and one inline block, as for a plain report.
    assert_eq!(page.matches("</script>").count(), 4);
}

#[test]
fn dashboard_charts_fill_their_cell_and_refit_on_resize() {
    let page = html_dashboards(
        "Sales",
        &[dashboard(vec![placed(0, 0, 6, 4, "A")])],
        &Scripts::Cdn,
    )
    .unwrap();
    assert!(page.contains("\"width\":\"container\""));
    assert!(page.contains("\"height\":\"container\""));
    assert!(page.contains("\"resize\":true"));

    // Plain report pages keep the fixed sizes and carry no dashboard styles.
    let plain = html_report("r", &[dashboard_chart("p", "Plain")], &Scripts::Cdn).unwrap();
    assert!(!plain.contains("\"container\""));
    assert!(!plain.contains("dash-grid"));
    assert!(!plain.contains("@media (max-width: 700px)"));
}

#[test]
fn report_without_dashboards_keeps_the_plain_layout() {
    let page = html_report("r", &[dashboard_chart("p", "Plain")], &Scripts::Cdn).unwrap();
    assert!(page.contains("<section class=\"visual\">"));
    assert!(page.contains("<div class=\"chart\" id=\"chart-0\" role=\"img\" aria-label=\"Bar chart: Total revenue by Region."));
    assert!(!page.contains("dashboard"));
}

#[test]
fn dashboard_page_with_no_dashboards_says_so() {
    let page = html_dashboards("Sales", &[], &Scripts::Cdn).unwrap();
    assert!(page.contains("This report has no dashboards."));
    assert!(!page.contains("class=\"dash-grid\""));
}

#[test]
fn svg_draws_bars_and_escapes_text() {
    let mut v = visual("bars", ChartType::Bar, enc("region", "total_revenue"));
    v.title = "A & B".into();
    let rendered = prepare(&v, &[regions()]).unwrap();
    let text = svg::render(&rendered).unwrap();
    assert!(text.starts_with("<svg "));
    assert!(text.contains("A &amp; B"));
    // One white background rect plus one rect per bar.
    assert_eq!(text.matches("<rect x=").count(), 3);
    assert!(text.trim_end().ends_with("</svg>"));
}

#[test]
fn svg_colours_series_alphabetically_like_vega_lite() {
    // Rows arrive West, North, South; Vega-Lite colours North, South, West in
    // that order, so North must get the first palette colour here too.
    let data = batch(vec![
        (
            "product",
            Arc::new(StringArray::from(vec!["a", "a", "a"])) as ArrayRef,
        ),
        (
            "total_revenue",
            Arc::new(Float64Array::from(vec![3.0, 2.0, 1.0])) as ArrayRef,
        ),
        (
            "region",
            Arc::new(StringArray::from(vec!["West", "North", "South"])) as ArrayRef,
        ),
    ]);
    let mut e = enc("product", "total_revenue");
    e.color = Some("region".into());
    let v = visual("series", ChartType::Line, e);
    let text = svg::render(&prepare(&v, &[data]).unwrap()).unwrap();
    let legend = |name: &str| {
        let at = text.find(&format!(">{name}</text>")).expect(name);
        let rect = text[..at].rfind("<rect").unwrap();
        let fill = text[rect..].find("fill=\"#").unwrap() + rect + 6;
        text[fill..fill + 7].to_string()
    };
    assert_eq!(legend("North"), "#b87400");
    assert_eq!(legend("South"), "#2a7db0");
    assert_eq!(legend("West"), "#009e73");
}

fn heat_data() -> RecordBatch {
    batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["West", "West", "East", "East"])) as ArrayRef,
        ),
        (
            "product",
            Arc::new(StringArray::from(vec!["a<b", "c", "a<b", "c"])) as ArrayRef,
        ),
        (
            "total",
            Arc::new(Float64Array::from(vec![0.0, 50.0, 100.0, 100.0])) as ArrayRef,
        ),
    ])
}

fn heat_visual() -> Visual {
    let mut e = enc("region", "product");
    e.color = Some("total".into());
    visual("h", ChartType::Heatmap, e)
}

#[test]
fn svg_heatmap_colours_cells_on_a_viridis_scale_with_a_legend() {
    let text = svg::render(&prepare(&heat_visual(), &[heat_data()]).unwrap()).unwrap();
    assert!(text.starts_with("<svg "));
    // Lowest value is the first viridis stop, highest is the last.
    assert!(text.contains("fill=\"#440154\""), "min colour missing");
    assert!(text.contains("fill=\"#fde725\""), "max colour missing");
    // Gradient legend with both ends labelled.
    assert!(text.contains("linearGradient") && text.contains("url(#heat)"));
    assert!(text.contains(">100</text>") && text.contains(">0</text>"));
    // Axis labels are escaped, never raw markup.
    assert!(text.contains("a&lt;b") && !text.contains("a<b"));
    // Background + 4 cells + legend bar.
    assert_eq!(text.matches("<rect x=").count(), 6);
}

#[test]
fn svg_heatmap_needs_a_colour_measure() {
    let v = visual("h", ChartType::Heatmap, enc("region", "total_revenue"));
    let rendered = prepare(&v, &[regions()]);
    // Either prepare or render must refuse it, with the visual named.
    let err = match rendered {
        Err(e) => e,
        Ok(r) => svg::render(&r).unwrap_err(),
    };
    assert!(err.to_string().contains('h'), "{err}");
}

#[test]
fn svg_draws_a_table_grid_with_header_and_escaped_cells() {
    let data = batch(vec![
        (
            "name",
            Arc::new(StringArray::from(vec!["a & b", "<script>"])) as ArrayRef,
        ),
        (
            "total",
            Arc::new(Float64Array::from(vec![1.5, 20.0])) as ArrayRef,
        ),
    ]);
    let mut v = visual("t", ChartType::Table, Encodings::default());
    v.title = "People".into();
    let text = svg::render(&prepare(&v, &[data]).unwrap()).unwrap();
    assert!(text.starts_with("<svg "));
    assert!(text.contains(">Name</text>") && text.contains(">Total</text>"));
    assert!(text.contains("a &amp; b") && text.contains("&lt;script&gt;"));
    assert!(!text.contains("<script>"));
    // Numbers are right-aligned, text left-aligned.
    assert!(text.contains("text-anchor=\"end\" fill=\"#1f2933\">20<"));
    assert!(text.trim_end().ends_with("</svg>"));
}

#[test]
fn svg_table_caps_rows_and_says_so() {
    let n = 100;
    let data = batch(vec![(
        "n",
        Arc::new(Int64Array::from((0..n).collect::<Vec<i64>>())) as ArrayRef,
    )]);
    let v = visual("t", ChartType::Table, Encodings::default());
    let text = svg::render(&prepare(&v, &[data]).unwrap()).unwrap();
    assert!(text.contains("Showing the first 40 of 100 rows."));
}

#[test]
fn xlsx_is_a_zip_with_one_sheet_per_visual() {
    let a = prepare(
        &visual("first", ChartType::Bar, enc("region", "total_revenue")),
        &[regions()],
    )
    .unwrap();
    let b = prepare(
        &visual("second", ChartType::Table, Encodings::default()),
        &[regions()],
    )
    .unwrap();
    let bytes = xlsx::workbook(&[a, b]).unwrap();
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    // Zip entry names are stored uncompressed: one worksheet part per visual.
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("xl/worksheets/sheet1.xml"));
    assert!(text.contains("xl/worksheets/sheet2.xml"));
    assert!(!text.contains("xl/worksheets/sheet3.xml"));
}

#[test]
fn png_and_pdf_have_their_file_signatures() {
    let numeric = batch(vec![
        (
            "x",
            Arc::new(Float64Array::from(vec![1.0, 2.0, 3.0])) as ArrayRef,
        ),
        (
            "y",
            Arc::new(Float64Array::from(vec![2.0, 1.0, 3.0])) as ArrayRef,
        ),
    ]);
    let rendered = prepare(&visual("p", ChartType::Scatter, enc("x", "y")), &[numeric]).unwrap();
    let svg_text = svg::render(&rendered).unwrap();
    let png = raster::png(&svg_text).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(png.len() > 1000);
    let pdf = raster::pdf(&svg_text).unwrap();
    assert_eq!(&pdf[..5], b"%PDF-");
}

#[test]
fn spec_builders_are_pure_json() {
    // A spec must survive a JSON round trip unchanged (no non-finite numbers).
    let rendered = prepare(
        &visual("j", ChartType::Bar, enc("region", "total_revenue")),
        &[regions()],
    )
    .unwrap();
    let text = serde_json::to_string(&rendered.spec).unwrap();
    let back: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(back, rendered.spec);
}

#[test]
fn bar_summary_names_the_measure_axis_count_and_extremes() {
    let rendered = prepare(
        &visual("bars", ChartType::Bar, enc("region", "total_revenue")),
        &[regions()],
    )
    .unwrap();
    assert_eq!(
        crate::chart_summary(&rendered),
        "Bar chart: Total revenue by Region. 2 bars. Highest: North 150, lowest: South 60."
    );
}

#[test]
fn summary_is_capped_at_250_characters() {
    let long = "x".repeat(400);
    let data = batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec![long.as_str()])) as ArrayRef,
        ),
        (
            "total_revenue",
            Arc::new(Float64Array::from(vec![1.0])) as ArrayRef,
        ),
    ]);
    let rendered = prepare(
        &visual("long", ChartType::Bar, enc("region", "total_revenue")),
        &[data],
    )
    .unwrap();
    let summary = crate::chart_summary(&rendered);
    assert!(summary.chars().count() <= 250);
    assert!(summary.ends_with("..."));
}

#[test]
fn scatter_and_table_summaries_describe_their_data() {
    let xs = Arc::new(Float64Array::from(vec![1.0, 4.0, 2.5])) as ArrayRef;
    let ys = Arc::new(Float64Array::from(vec![10.0, 5.0, 7.5])) as ArrayRef;
    let scatter = prepare(
        &visual("s", ChartType::Scatter, enc("x", "y")),
        &[batch(vec![("x", xs), ("y", ys)])],
    )
    .unwrap();
    assert_eq!(
        crate::chart_summary(&scatter),
        "Scatter plot: Y against X. 3 points. X from 1 to 4, Y from 5 to 10."
    );

    let table = prepare(
        &visual("t", ChartType::Table, Encodings::default()),
        &[regions()],
    )
    .unwrap();
    let summary = crate::chart_summary(&table);
    assert!(
        summary.starts_with("Table: 2 rows. Columns: Region, Total revenue"),
        "{summary}"
    );
}

#[test]
fn line_series_get_marker_shapes_but_numeric_colour_does_not() {
    let categorical = batch(vec![
        (
            "day",
            Arc::new(StringArray::from(vec!["Mon", "Tue"])) as ArrayRef,
        ),
        (
            "v",
            Arc::new(Float64Array::from(vec![1.0, 2.0])) as ArrayRef,
        ),
        ("g", Arc::new(StringArray::from(vec!["a", "b"])) as ArrayRef),
    ]);
    let mut e = enc("day", "v");
    e.color = Some("g".into());
    let spec = prepare(&visual("l", ChartType::Line, e), &[categorical])
        .unwrap()
        .spec;
    assert_eq!(spec["encoding"]["shape"]["field"], json!("g"));
    assert_eq!(
        spec["encoding"]["shape"]["scale"]["range"],
        json!(crate::style::shape_range())
    );

    let numeric = batch(vec![
        (
            "x",
            Arc::new(Float64Array::from(vec![1.0, 2.0])) as ArrayRef,
        ),
        (
            "y",
            Arc::new(Float64Array::from(vec![1.0, 2.0])) as ArrayRef,
        ),
        (
            "g",
            Arc::new(Float64Array::from(vec![0.1, 0.9])) as ArrayRef,
        ),
    ]);
    let mut e = enc("x", "y");
    e.color = Some("g".into());
    let spec = prepare(&visual("n", ChartType::Scatter, e), &[numeric])
        .unwrap()
        .spec;
    assert!(spec["encoding"].get("shape").is_none());
}

#[test]
fn specs_carry_a_theme_neutral_config() {
    let rendered = prepare(
        &visual("c", ChartType::Bar, enc("region", "total_revenue")),
        &[regions()],
    )
    .unwrap();
    assert_eq!(rendered.spec["config"]["background"], json!("transparent"));
    assert_eq!(
        rendered.spec["config"]["range"]["category"],
        json!(crate::style::PALETTE)
    );
}

#[test]
fn html_charts_are_images_named_by_their_summary_with_a_data_table() {
    let rendered = prepare(
        &visual("h", ChartType::Bar, enc("region", "total_revenue")),
        &[regions()],
    )
    .unwrap();
    let page = html_report("R", &[rendered], &Scripts::Cdn).unwrap();
    assert!(page.contains(
        "role=\"img\" aria-label=\"Bar chart: Total revenue by Region. 2 bars. Highest: North 150, lowest: South 60.\""
    ));
    assert!(page.contains("<details class=\"data\">"));
    assert!(page.contains("<th scope=\"col\">Region</th>"));
    assert!(page.contains("<td class=\"num\">150</td>"));
    // The card already shows the title, so the embedded spec does not repeat it.
    assert!(!page.contains("\"title\":\"Title h\""));
}

#[test]
fn html_summary_and_table_cells_are_escaped() {
    let data = batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["<b>x</b>"])) as ArrayRef,
        ),
        (
            "total_revenue",
            Arc::new(Float64Array::from(vec![1.0])) as ArrayRef,
        ),
    ]);
    let rendered = prepare(
        &visual("e", ChartType::Bar, enc("region", "total_revenue")),
        &[data],
    )
    .unwrap();
    let page = html_report("R", &[rendered], &Scripts::Cdn).unwrap();
    assert!(page.contains("&lt;b&gt;x&lt;/b&gt;"));
    assert!(!page.contains("<b>x</b>"));
}

#[test]
fn data_table_stops_at_200_rows_and_says_so() {
    let labels: Vec<String> = (0..205).map(|i| format!("row {i}")).collect();
    let values: Vec<f64> = (0..205).map(f64::from).collect();
    let data = batch(vec![
        ("label", Arc::new(StringArray::from(labels)) as ArrayRef),
        ("v", Arc::new(Float64Array::from(values)) as ArrayRef),
    ]);
    let rendered = prepare(
        &visual("many", ChartType::Table, Encodings::default()),
        &[data],
    )
    .unwrap();
    let block = crate::html::data_table(&rendered.table);
    assert_eq!(block.matches("<tr>").count(), 201);
    assert!(block.contains("Showing first 200 of 205 rows."));
}

#[test]
fn dashboard_charts_get_the_same_summary_and_table() {
    let dash = dashboard(vec![placed(0, 0, 6, 4, "Top")]);
    let page = html_dashboards("R", &[dash], &Scripts::Cdn).unwrap();
    assert!(page.contains("role=\"img\" aria-label=\"Bar chart: Total revenue by Region."));
    assert!(page.contains("<details class=\"data\">"));
}

#[test]
fn svg_bars_use_the_shared_palette() {
    let svg_text = svg::render(
        &prepare(
            &visual("p", ChartType::Bar, enc("region", "total_revenue")),
            &[regions()],
        )
        .unwrap(),
    )
    .unwrap();
    assert!(svg_text.contains(crate::style::PALETTE[0]));
}

fn sales_by_product() -> RecordBatch {
    batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["North", "North", "South", "South"])) as ArrayRef,
        ),
        (
            "product",
            Arc::new(StringArray::from(vec!["A", "B", "A", "B"])) as ArrayRef,
        ),
        (
            "revenue",
            Arc::new(Float64Array::from(vec![30.0, 10.0, 20.0, 20.0])) as ArrayRef,
        ),
    ])
}

fn with_options(mut v: Visual, options: dv_core::ChartOptions) -> Visual {
    v.options = options;
    v
}

#[test]
fn horizontal_bars_swap_the_axes() {
    let options = dv_core::ChartOptions {
        orientation: Some(dv_core::Orientation::Horizontal),
        ..Default::default()
    };
    let v = with_options(
        visual("h", ChartType::Bar, enc("region", "total_revenue")),
        options,
    );
    let rendered = prepare(&v, &[regions()]).unwrap();
    assert_eq!(rendered.spec["encoding"]["y"]["field"], "region");
    assert_eq!(rendered.spec["encoding"]["x"]["field"], "total_revenue");
    // The SVG draws them across too: every bar starts at the plot's left edge and is
    // shorter than it is wide, and the category names sit at the left, right-aligned.
    let svg = svg::render(&rendered).unwrap();
    let bars: Vec<&str> = svg
        .lines()
        .filter(|l| l.starts_with("<rect x=\"160.00\""))
        .collect();
    assert!(!bars.is_empty(), "{svg}");
    for bar in bars {
        let attr = |name: &str| -> f64 {
            let at = bar.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
            bar[at..].split('"').next().unwrap().parse().unwrap()
        };
        assert!(attr("width") > attr("height"), "{bar}");
    }
    assert!(
        svg.contains("text-anchor=\"end\" fill=\"#616e7c\">North<"),
        "{svg}"
    );
}

#[test]
fn svg_stacks_areas_with_a_series() {
    let mut e = enc("region", "revenue");
    e.color = Some("product".into());
    let flat = svg::render(
        &prepare(
            &visual("a", ChartType::Area, e.clone()),
            &[sales_by_product()],
        )
        .unwrap(),
    )
    .unwrap();
    let percent = with_options(
        visual("p", ChartType::Area, e),
        dv_core::ChartOptions {
            stack: Some(dv_core::Stack::Percent),
            ..Default::default()
        },
    );
    let full = svg::render(&prepare(&percent, &[sales_by_product()]).unwrap()).unwrap();
    // Stacked areas are opaque bands; 100% areas reach the top of a 0–1 axis.
    assert!(flat.contains("fill-opacity=\"0.75\""), "{flat}");
    assert!(full.contains(">1<"), "{full}");
}

#[test]
fn bar_stacking_follows_the_option() {
    let mut e = enc("region", "revenue");
    e.color = Some("product".into());
    let stacked = prepare(
        &visual("s", ChartType::Bar, e.clone()),
        &[sales_by_product()],
    )
    .unwrap();
    assert_eq!(stacked.spec["encoding"]["y"]["stack"], "zero");

    let grouped = with_options(
        visual("g", ChartType::Bar, e.clone()),
        dv_core::ChartOptions {
            stack: Some(dv_core::Stack::Grouped),
            ..Default::default()
        },
    );
    let spec = prepare(&grouped, &[sales_by_product()]).unwrap().spec;
    assert_eq!(spec["encoding"]["y"]["stack"], Value::Null);
    assert_eq!(spec["encoding"]["xOffset"]["field"], "product");

    let percent = with_options(
        visual("p", ChartType::Bar, e),
        dv_core::ChartOptions {
            stack: Some(dv_core::Stack::Percent),
            ..Default::default()
        },
    );
    let rendered = prepare(&percent, &[sales_by_product()]).unwrap();
    assert_eq!(rendered.spec["encoding"]["y"]["stack"], "normalize");
    // The SVG stacks too: each category's bars reach the top of the plot (100%).
    let svg = svg::render(&rendered).unwrap();
    assert!(svg.contains(">1<"), "{svg}");
}

#[test]
fn bar_labels_add_a_text_layer() {
    let v = with_options(
        visual("l", ChartType::Bar, enc("region", "total_revenue")),
        dv_core::ChartOptions {
            labels: true,
            ..Default::default()
        },
    );
    let spec = prepare(&v, &[regions()]).unwrap().spec;
    assert_eq!(spec["layer"][1]["mark"]["type"], "text");
    assert!(spec.get("mark").is_none());
}

#[test]
fn legend_can_move_below_or_be_hidden() {
    let v = with_options(
        visual("b", ChartType::Line, enc("region", "total_revenue")),
        dv_core::ChartOptions {
            legend: Some(dv_core::LegendPosition::None),
            hide_points: true,
            ..Default::default()
        },
    );
    let spec = prepare(&v, &[regions()]).unwrap().spec;
    assert_eq!(spec["config"]["legend"]["disable"], true);
    assert_eq!(spec["mark"]["point"], false);
}

#[test]
fn area_charts_fill_under_the_line() {
    let v = visual("a", ChartType::Area, enc("region", "total_revenue"));
    let rendered = prepare(&v, &[regions()]).unwrap();
    assert_eq!(rendered.spec["mark"]["type"], "area");
    assert!(svg::render(&rendered).unwrap().contains("<polygon"));
    assert!(crate::chart_summary(&rendered).starts_with("Area chart"));
}

#[test]
fn pie_groups_small_slices_as_other() {
    let names: Vec<String> = (1..=9).map(|i| format!("p{i}")).collect();
    let values: Vec<f64> = (1..=9).map(f64::from).collect();
    let data = batch(vec![
        ("name", Arc::new(StringArray::from(names)) as ArrayRef),
        ("total", Arc::new(Float64Array::from(values)) as ArrayRef),
    ]);
    let v = with_options(
        visual("pie", ChartType::Pie, enc("name", "total")),
        dv_core::ChartOptions {
            donut: true,
            ..Default::default()
        },
    );
    let rendered = prepare(&v, &[data]).unwrap();
    assert_eq!(rendered.spec["mark"]["type"], "arc");
    assert!(rendered.spec["mark"]["innerRadius"].is_number());
    let svg = svg::render(&rendered).unwrap();
    // Six slices and "Other" (1 + 2 + 3), and the donut's hole.
    assert_eq!(svg.matches("<path").count(), 7, "{svg}");
    assert!(svg.contains("Other (6, 13%)"), "{svg}");
}

#[test]
fn kpi_shows_one_big_number() {
    let data = batch(vec![(
        "sum_revenue",
        Arc::new(Float64Array::from(vec![1234.5])) as ArrayRef,
    )]);
    let e = Encodings {
        y: Some("sum_revenue".into()),
        ..Default::default()
    };
    let rendered = prepare(&visual("k", ChartType::Kpi, e), &[data]).unwrap();
    assert_eq!(rendered.spec["layer"][0]["mark"]["type"], "text");
    assert!(svg::render(&rendered).unwrap().contains(">1234.5<"));
    assert_eq!(crate::chart_summary(&rendered), "Sum revenue: 1234.5.");
}

#[test]
fn histogram_bins_values_weighted_by_their_counts() {
    let data = batch(vec![
        (
            "age",
            Arc::new(Int64Array::from(vec![1, 2, 9, 10])) as ArrayRef,
        ),
        (
            "count_age",
            Arc::new(Int64Array::from(vec![5, 5, 1, 1])) as ArrayRef,
        ),
    ]);
    let v = with_options(
        visual("hist", ChartType::Histogram, enc("age", "count_age")),
        dv_core::ChartOptions {
            bins: Some(2),
            ..Default::default()
        },
    );
    let rendered = prepare(&v, &[data]).unwrap();
    assert_eq!(rendered.spec["encoding"]["x"]["bin"]["maxbins"], 2);
    assert_eq!(rendered.spec["encoding"]["y"]["aggregate"], "sum");
    let svg = svg::render(&rendered).unwrap();
    assert!(svg.contains("Number of rows"));
    assert!(svg.matches("<rect").count() >= 3, "{svg}");
}

#[test]
fn options_are_left_out_of_the_file_when_default() {
    let v = visual("v", ChartType::Bar, enc("region", "total_revenue"));
    let text = serde_json::to_string(&v).unwrap();
    assert!(!text.contains("options"));
    let round: Visual = serde_json::from_str(&text).unwrap();
    assert_eq!(round.options, dv_core::ChartOptions::default());
}

/// Profit steps for a waterfall, and a second measure for a combo's line.
fn profit_steps() -> RecordBatch {
    batch(vec![
        (
            "step",
            Arc::new(StringArray::from(vec!["Sales", "Costs", "Tax"])) as ArrayRef,
        ),
        (
            "amount",
            Arc::new(Float64Array::from(vec![100.0, -40.0, -15.0])) as ArrayRef,
        ),
        (
            "margin",
            Arc::new(Float64Array::from(vec![0.5, 0.2, 0.1])) as ArrayRef,
        ),
    ])
}

#[test]
fn combo_draws_bars_and_a_line_on_its_own_axis() {
    let mut e = enc("step", "amount");
    e.size = Some("margin".into());
    let rendered = prepare(&visual("c", ChartType::Combo, e), &[profit_steps()]).unwrap();
    let spec = &rendered.spec;
    assert_eq!(spec["layer"][0]["mark"]["type"], "bar");
    assert_eq!(spec["layer"][1]["mark"]["type"], "line");
    assert_eq!(spec["layer"][1]["encoding"]["y"]["field"], "margin");
    assert_eq!(spec["resolve"]["scale"]["y"], "independent");
    let svg = svg::render(&rendered).unwrap();
    assert_eq!(svg.matches("<polyline").count(), 1, "{svg}");
    assert_eq!(
        svg.matches("<rect").count(),
        4,
        "background and three bars: {svg}"
    );
    assert!(
        crate::chart_summary(&rendered)
            .starts_with("Combo chart: Amount (bars) and Margin (line) by Step.")
    );
}

#[test]
fn waterfall_floats_each_step_and_ends_with_a_total() {
    let rendered = prepare(
        &visual("w", ChartType::Waterfall, enc("step", "amount")),
        &[profit_steps()],
    )
    .unwrap();
    let rows = rendered.spec["data"]["values"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1]["__start"], 100.0);
    assert_eq!(rows[1]["__end"], 60.0);
    assert_eq!(rows[3]["step"], "Total");
    assert_eq!(rows[3]["__end"], 45.0);
    assert_eq!(rendered.spec["encoding"]["y2"]["field"], "__end");
    let svg = svg::render(&rendered).unwrap();
    assert_eq!(
        svg.matches("fill=\"#c2453d\"").count(),
        2,
        "two falls: {svg}"
    );
    assert!(crate::chart_summary(&rendered).ends_with("Total: 45."));
}

#[test]
fn treemap_tiles_carry_their_rows() {
    let rendered = prepare(
        &visual("t", ChartType::Treemap, enc("region", "total_revenue")),
        &[regions()],
    )
    .unwrap();
    let rows = rendered.spec["data"]["values"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["region"], "North");
    assert!(
        rows[0]["__x1"].as_f64().unwrap() > 0.5,
        "the larger tile takes most of the width"
    );
    let svg = svg::render(&rendered).unwrap();
    assert!(svg.contains(">North<") && svg.contains(">150<"), "{svg}");
}

#[test]
fn boxplot_uses_raw_values() {
    let data = batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["N", "N", "N", "N", "S", "S"])) as ArrayRef,
        ),
        (
            "revenue",
            Arc::new(Float64Array::from(vec![1.0, 2.0, 3.0, 40.0, 5.0, 7.0])) as ArrayRef,
        ),
    ]);
    let rendered = prepare(
        &visual("b", ChartType::Boxplot, enc("region", "revenue")),
        &[data],
    )
    .unwrap();
    assert_eq!(rendered.spec["mark"]["type"], "boxplot");
    let svg = svg::render(&rendered).unwrap();
    assert_eq!(svg.matches("<circle").count(), 1, "40 is an outlier: {svg}");
    assert!(crate::chart_summary(&rendered).starts_with("Box plot: Revenue by Region. 2 groups."));
}

#[test]
fn kpi_gauge_fills_a_half_circle_up_to_the_value() {
    let data = batch(vec![(
        "total",
        Arc::new(Float64Array::from(vec![73.0])) as ArrayRef,
    )]);
    let e = Encodings {
        y: Some("total".into()),
        ..Default::default()
    };
    let v = with_options(
        visual("g", ChartType::Kpi, e),
        dv_core::ChartOptions {
            gauge: true,
            ..Default::default()
        },
    );
    let rendered = prepare(&v, &[data]).unwrap();
    let arc = &rendered.spec["layer"][0];
    assert_eq!(arc["mark"]["type"], "arc");
    assert_eq!(
        arc["transform"][2]["calculate"],
        "clamp(datum[\"total\"], 0, 100)"
    );
    let svg = svg::render(&rendered).unwrap();
    assert_eq!(svg.matches("<path").count(), 2, "track and fill: {svg}");
    assert!(svg.contains(">100<"));
    assert_eq!(crate::chart_summary(&rendered), "Total: 73. Gauge to 100.");
}

fn shapes_data() -> RecordBatch {
    batch(vec![
        (
            "geom",
            Arc::new(StringArray::from(vec![
                r#"{"type":"Polygon","coordinates":[[[0,0],[10,0],[10,10],[0,10],[0,0]]]}"#,
                r#"{"type":"Polygon","coordinates":[[[10,0],[20,0],[20,10],[10,10],[10,0]]]}"#,
            ])) as ArrayRef,
        ),
        (
            "total",
            Arc::new(Float64Array::from(vec![1.0, 9.0])) as ArrayRef,
        ),
    ])
}

fn shapes_visual() -> Visual {
    let e = Encodings {
        x: Some("geom".into()),
        y: None,
        color: Some("total".into()),
        size: None,
    };
    visual("m", ChartType::Map, e)
}

#[test]
fn map_spec_draws_geojson_shapes_in_a_projection() {
    let spec = prepare(&shapes_visual(), &[shapes_data()]).unwrap().spec;
    let text = spec.to_string();
    assert!(text.contains("geoshape"), "{text}");
    assert!(text.contains("mercator"), "{text}");
    assert_eq!(spec["usermeta"]["chart"], "map");
    // GeoJSON's counter-clockwise outer ring is turned clockwise for d3-geo.
    let ring = &spec["layer"][1]["data"]["values"][0]["__shape"]["geometry"]["coordinates"][0];
    assert_eq!(ring[1], json!([0, 10]), "{ring}");
}

#[test]
fn svg_map_fills_shapes_on_a_viridis_scale() {
    let text = svg::render(&prepare(&shapes_visual(), &[shapes_data()]).unwrap()).unwrap();
    assert_eq!(text.matches("stroke-width=\"0.75\"").count(), 2, "{text}");
    assert!(text.contains("fill=\"#440154\"") && text.contains("fill=\"#fde725\""));
    assert!(text.contains(">Total</text>"));
}

#[test]
fn svg_map_draws_points_at_longitude_and_latitude() {
    let data = batch(vec![
        (
            "lon",
            Arc::new(Float64Array::from(vec![-0.1, 2.35, 13.4])) as ArrayRef,
        ),
        (
            "lat",
            Arc::new(Float64Array::from(vec![51.5, 48.85, 52.5])) as ArrayRef,
        ),
    ]);
    let v = visual("p", ChartType::Map, enc("lon", "lat"));
    let rendered = prepare(&v, &[data]).unwrap();
    let text = svg::render(&rendered).unwrap();
    assert_eq!(text.matches("<circle").count(), 3, "{text}");
    assert!(rendered.spec.to_string().contains("longitude"));
    assert!(crate::summary::chart_summary(&rendered).starts_with("Map: 3 points"));
}

#[test]
fn world_countries_are_found_by_name_code_and_number() {
    let atlas = crate::world::coarse();
    assert_eq!(atlas.countries.len(), 177);
    for key in ["France", "FR", "fra", "250", "france "] {
        assert_eq!(
            atlas.find(key).map(|c| c.name.as_str()),
            Some("France"),
            "{key}"
        );
    }
    assert_eq!(atlas.find("USA").unwrap().name, "United States of America");
    assert_eq!(
        atlas.find("United States").unwrap().name,
        "United States of America"
    );
    assert_eq!(atlas.find("Cote d'Ivoire").unwrap().name, "Côte d'Ivoire");
    assert_eq!(atlas.find("UK").unwrap().name, "United Kingdom");
    assert_eq!(atlas.find("36").unwrap().name, "Australia");
    assert!(
        atlas.find("N/A").is_none() && atlas.find("").is_none() && atlas.find("Atlantis").is_none()
    );
    // Decoded outlines are in degrees: France's mainland is around 2°E, 47°N.
    let text = atlas.find("France").unwrap().geometry.to_string();
    assert!(text.contains("MultiPolygon"));
    assert_eq!(crate::world::fine().countries.len(), 241);
    assert!(crate::world::fine().find("Singapore").is_some());
    assert!(atlas.find("Singapore").is_none());
}

fn countries_data() -> RecordBatch {
    batch(vec![
        (
            "country",
            Arc::new(StringArray::from(vec!["France", "DEU", "es", "Atlantis"])) as ArrayRef,
        ),
        (
            "total",
            Arc::new(Float64Array::from(vec![1.0, 2.0, 3.0, 4.0])) as ArrayRef,
        ),
    ])
}

fn countries_visual() -> Visual {
    let e = Encodings {
        x: Some("country".into()),
        y: None,
        color: Some("total".into()),
        size: None,
    };
    visual("c", ChartType::Map, e)
}

#[test]
fn country_maps_colour_the_named_countries_over_a_fitted_basemap() {
    let spec = prepare(&countries_visual(), &[countries_data()])
        .unwrap()
        .spec;
    let layers = spec["layer"].as_array().unwrap();
    assert_eq!(layers.len(), 2);
    // The basemap is the bundled TopoJSON; Western Europe is small enough for the 1:50m one.
    assert_eq!(layers[0]["data"]["format"]["type"], "topojson");
    assert_eq!(
        layers[0]["data"]["values"]["objects"]["countries"]["geometries"]
            .as_array()
            .unwrap()
            .len(),
        241
    );
    // Three countries matched; "Atlantis" is left out. Their names stay for the tooltip.
    let rows = layers[1]["data"]["values"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1]["country"], "DEU");
    assert_eq!(rows[1]["__shape"]["type"], "Feature");
    // The projection is fitted to Western Europe, not the world.
    let fit = spec["projection"]["fit"]["geometry"]["coordinates"].to_string();
    assert!(!fit.contains("-180") && !fit.contains("180]"), "{fit}");
}

#[test]
fn the_basemap_can_be_hidden() {
    let mut v = countries_visual();
    v.options.hide_basemap = true;
    let spec = prepare(&v, &[countries_data()]).unwrap().spec;
    assert_eq!(spec["layer"].as_array().unwrap().len(), 1);
}

#[test]
fn svg_country_maps_draw_the_basemap_and_colour_the_countries() {
    let rendered = prepare(&countries_visual(), &[countries_data()]).unwrap();
    let text = svg::render(&rendered).unwrap();
    // Grey neighbours behind, clipped to the plot.
    assert!(text.contains("clip-path=\"url(#map-clip)\""));
    let grey = text
        .matches(&format!("fill=\"{}\"", crate::vegalite::BASEMAP_FILL))
        .count();
    assert!(grey > 10, "{grey} countries in view");
    // France lowest (first viridis stop), Spain highest (last).
    assert!(text.contains("fill=\"#440154\"") && text.contains("fill=\"#fde725\""));
    let mut hidden = countries_visual();
    hidden.options.hide_basemap = true;
    let text = svg::render(&prepare(&hidden, &[countries_data()]).unwrap()).unwrap();
    assert!(!text.contains(crate::vegalite::BASEMAP_FILL));
    // PNG still renders.
    let first = svg::render(&rendered).unwrap();
    assert!(raster::png(&first).is_ok());
}

#[test]
fn map_summaries_count_only_the_places_drawn() {
    let rendered = prepare(&countries_visual(), &[countries_data()]).unwrap();
    // France, DEU and es; "Atlantis" names no country.
    assert!(crate::summary::chart_summary(&rendered).starts_with("Map: 3 shapes"));
}

#[test]
fn regions_are_found_by_name_and_code_and_the_column_decides() {
    use crate::world::{Places, regions};
    let r = regions();
    assert_eq!(r.find("California", None).unwrap().code, "US-CA");
    assert_eq!(r.find("US-TX", None).unwrap().name, "Texas");
    // "WA" is Washington unless the column is Australian.
    assert_eq!(r.find("WA", None).unwrap().country, "USA");
    assert_eq!(r.find("WA", Some("AUS")).unwrap().name, "Western Australia");
    assert_eq!(r.find("Ontario", None).unwrap().country, "CAN");

    let states = Places::of(["CA", "TX", "Georgia", "New York"]);
    assert!(matches!(states, Places::Regions { .. }));
    let countries = Places::of(["Georgia", "France", "Spain"]);
    assert!(matches!(countries, Places::Countries));
    let australian = Places::of(["Victoria", "Queensland", "New South Wales", "WA"]);
    let Places::Regions { country } = &australian else {
        panic!("regions expected")
    };
    assert_eq!(country.as_deref(), Some("AUS"));
    assert!(australian.shape("WA", crate::world::coarse()).is_some());
}

#[test]
fn state_maps_draw_the_named_states() {
    let data = batch(vec![
        (
            "state",
            Arc::new(StringArray::from(vec!["CA", "NV", "Oregon"])) as ArrayRef,
        ),
        (
            "total",
            Arc::new(Float64Array::from(vec![1.0, 2.0, 3.0])) as ArrayRef,
        ),
    ]);
    let e = Encodings {
        x: Some("state".into()),
        y: None,
        color: Some("total".into()),
        size: None,
    };
    let rendered = prepare(&visual("s", ChartType::Map, e), &[data]).unwrap();
    assert_eq!(
        rendered.spec["layer"][1]["data"]["values"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let fit = rendered.spec["projection"]["fit"]["geometry"]["coordinates"].to_string();
    // Fitted to the US West, not the world.
    assert!(!fit.contains("-180"), "{fit}");
    let text = svg::render(&rendered).unwrap();
    assert!(text.contains("fill=\"#440154\"") && text.contains("fill=\"#fde725\""));
}

#[test]
fn maps_can_use_the_equal_earth_projection() {
    let mut v = countries_visual();
    v.options.projection = Some(dv_core::Projection::EqualEarth);
    let rendered = prepare(&v, &[countries_data()]).unwrap();
    assert_eq!(rendered.spec["projection"]["type"], "equalEarth");
    let text = svg::render(&rendered).unwrap();
    assert!(text.contains("fill=\"#440154\"") && !text.contains("NaN"));
    let back: dv_core::ChartOptions =
        serde_json::from_value(json!({"projection": "equal_earth"})).unwrap();
    assert_eq!(back.projection, Some(dv_core::Projection::EqualEarth));
}

/// `chart` over total_revenue (the sum of revenue) by region, with revenue as money.
fn money(chart: ChartType) -> Visual {
    let mut v = with_options(
        visual("m", chart, enc("region", "total_revenue")),
        dv_core::ChartOptions {
            formats: [(
                "revenue".to_string(),
                dv_core::NumberFormat {
                    style: dv_core::NumberStyle::Currency,
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        },
    );
    v.measures = vec![Measure {
        field: "revenue".into(),
        agg: Aggregate::Sum,
        alias: Some("total_revenue".into()),
    }];
    v
}

#[test]
fn a_money_format_reaches_every_chart_and_output() {
    let big = batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["North", "South"])) as ArrayRef,
        ),
        (
            "total_revenue",
            floats([56_015_341_610.729996, 2_500_000.0]),
        ),
    ]);
    for chart in [
        ChartType::Bar,
        ChartType::Line,
        ChartType::Area,
        ChartType::Pie,
        ChartType::Treemap,
        ChartType::Waterfall,
        ChartType::Kpi,
        ChartType::Table,
    ] {
        let rendered = prepare(&money(chart), std::slice::from_ref(&big)).unwrap();
        let svg = svg::render(&rendered).unwrap();
        assert!(svg.contains(">$") || svg.contains("($"), "{chart:?}: {svg}");
        let spec = rendered.spec.to_string();
        assert!(
            spec.contains("__text1") || chart == ChartType::Table,
            "{spec}"
        );
        assert!(
            spec.contains(":56015341610.7"),
            "the rows keep plain numbers"
        );
        assert_eq!(
            rendered.spec["usermeta"]["formats"]["total_revenue"]["style"],
            "currency"
        );
    }
    let rendered = prepare(&money(ChartType::Bar), &[big]).unwrap();
    let label = rendered.spec["encoding"]["y"]["axis"]["labelExpr"].as_str();
    assert!(label.unwrap().contains("'B'"), "{label:?}");
    assert_eq!(
        rendered.spec["encoding"]["tooltip"][1],
        json!({"field": "__text1", "type": "nominal", "title": "Total revenue"})
    );
    assert!(crate::chart_summary(&rendered).contains("Highest: North $56,015,341,610.73"));
    assert!(crate::html::data_table(&rendered.table).contains("$2,500,000.00"));
    assert!(xlsx::workbook(&[rendered]).is_ok());
}

#[test]
fn a_count_and_a_share_of_100_percent_are_not_money() {
    let mut v = money(ChartType::Bar);
    v.measures[0].agg = Aggregate::Count;
    let rendered = prepare(&v, &[regions()]).unwrap();
    assert!(!rendered.spec.to_string().contains("\"$\""));

    let mut v = money(ChartType::Bar);
    v.measures[0].alias = Some("revenue".into());
    v.encodings.y = Some("revenue".into());
    v.encodings.color = Some("product".into());
    v.options.stack = Some(dv_core::Stack::Percent);
    let rendered = prepare(&v, &[sales_by_product()]).unwrap();
    assert_eq!(
        rendered.spec["encoding"]["y"]["axis"],
        json!({"format": ".0%"})
    );
    assert!(!svg::render(&rendered).unwrap().contains(">$"));
}

#[test]
fn large_numbers_on_an_axis_are_short_without_a_format() {
    let data = batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["North", "South"])) as ArrayRef,
        ),
        (
            "sum_net_amount",
            Arc::new(Float64Array::from(vec![2e9, 1.2e9])) as ArrayRef,
        ),
    ]);
    let v = visual("big", ChartType::Bar, enc("region", "sum_net_amount"));
    let rendered = prepare(&v, &[data]).unwrap();
    let label = &rendered.spec["encoding"]["y"]["axis"]["labelExpr"];
    let label = label.as_str().unwrap();
    assert!(
        label.starts_with("abs(datum.value) >= 1000000 ?") && label.ends_with(": datum.label"),
        "{label}"
    );
    let svg = svg::render(&rendered).unwrap();
    assert!(svg.contains(">2B<") && !svg.contains("2000000000"), "{svg}");
}

#[test]
fn a_chart_calls_its_fields_by_readable_or_given_names() {
    let mut v = visual("n", ChartType::Bar, enc("region", "sum_total_revenue"));
    v.measures = vec![dv_core::Measure {
        field: "total_revenue".into(),
        agg: Aggregate::Sum,
        alias: None,
    }];
    assert_eq!(v.label_of("sum_total_revenue"), "Sum of total revenue");
    assert_eq!(v.label_of("recipient_name"), "Recipient name");
    assert_eq!(v.label_of("COVID-19_outlays"), "COVID-19 outlays");
    assert_eq!(v.label_of("_"), "_");

    v.options
        .names
        .insert("sum_total_revenue".into(), "Net <sales>".into());
    let data = batch(vec![
        (
            "region",
            Arc::new(StringArray::from(vec!["North"])) as ArrayRef,
        ),
        (
            "sum_total_revenue",
            Arc::new(Float64Array::from(vec![5.0])) as ArrayRef,
        ),
    ]);
    let rendered = prepare(&v, &[data]).unwrap();
    assert_eq!(rendered.spec["encoding"]["y"]["title"], "Net <sales>");
    assert_eq!(rendered.spec["encoding"]["y"]["field"], "sum_total_revenue");
    assert_eq!(rendered.spec["encoding"]["x"]["title"], "Region");
    let svg = svg::render(&rendered).unwrap();
    assert!(svg.contains(">Net &lt;sales&gt;<"), "{svg}");
    assert!(crate::html::data_table(&rendered.table).contains(">Net &lt;sales&gt;<"));
    assert!(crate::chart_summary(&rendered).starts_with("Bar chart: Net <sales> by Region."));
}
