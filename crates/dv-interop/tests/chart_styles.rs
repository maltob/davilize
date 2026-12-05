//! Chart types and style options survive a trip through Power BI and Tableau files.

use std::path::{Path, PathBuf};

use dv_core::{ChartOptions, ChartType, Encodings, LegendPosition, Orientation, Report, Stack};
use dv_interop::{Format, ImportOptions, export, import};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// The sample report's bar and line charts, restyled, plus a pie and a KPI card.
fn styled_report() -> Report {
    let mut report = Report::load(&examples().join("sample.dvz")).unwrap();
    let bar = report.visuals[0].clone();
    let line = report.visuals[1].clone();
    let mut visuals = Vec::new();

    let mut across = bar.clone();
    across.id = "across".into();
    across.options.orientation = Some(Orientation::Horizontal);
    visuals.push(across);

    let mut shares = line.clone();
    shares.id = "shares".into();
    shares.chart = ChartType::Bar;
    shares.options.stack = Some(Stack::Percent);
    visuals.push(shares);

    let mut area = line;
    area.id = "area".into();
    area.chart = ChartType::Area;
    visuals.push(area);

    let mut pie = bar.clone();
    pie.id = "pie".into();
    pie.chart = ChartType::Pie;
    pie.options.donut = true;
    visuals.push(pie);

    let mut kpi = bar;
    kpi.id = "kpi".into();
    kpi.chart = ChartType::Kpi;
    kpi.dimensions.clear();
    kpi.sort = None;
    kpi.encodings = Encodings {
        y: kpi.encodings.y.clone(),
        ..Default::default()
    };
    kpi.options.legend = Some(LegendPosition::None);
    visuals.push(kpi);

    report.visuals = visuals;
    report.dashboards.clear();
    report
}

fn trip(format: Format, file: &str) -> (Report, Vec<String>) {
    let report = styled_report();
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join(file);
    export(&report, &examples(), format, &target).unwrap();
    let imported = import(
        &target,
        &dir.path().join("imported"),
        &ImportOptions::default(),
    )
    .unwrap();
    (imported.report, imported.warnings)
}

fn charts(report: &Report) -> Vec<(ChartType, ChartOptions)> {
    report
        .visuals
        .iter()
        .map(|v| (v.chart, v.options.clone()))
        .collect()
}

#[test]
fn styles_round_trip_through_a_power_bi_template() {
    let (back, warnings) = trip(Format::Pbit, "out.pbit");
    let got = charts(&back);
    assert_eq!(got.len(), 5, "{got:?} {warnings:?}");
    assert_eq!(got[0].0, ChartType::Bar);
    assert!(got[0].1.horizontal(), "{got:?}");
    assert_eq!(
        (got[1].0, got[1].1.stack),
        (ChartType::Bar, Some(Stack::Percent))
    );
    assert_eq!(got[2].0, ChartType::Area);
    assert_eq!((got[3].0, got[3].1.donut), (ChartType::Pie, true));
    assert_eq!(got[4].0, ChartType::Kpi);
    assert!(back.visuals[4].encodings.y.is_some());
}

/// The sample bar chart as a combo (with a row count as the line), treemap, waterfall and gauge.
fn new_types_report() -> Report {
    let mut report = Report::load(&examples().join("sample.dvz")).unwrap();
    let bar = report.visuals[0].clone();
    let mut visuals = Vec::new();

    let mut combo = bar.clone();
    combo.id = "combo".into();
    combo.chart = ChartType::Combo;
    combo.measures.push(dv_core::Measure {
        field: "revenue".into(),
        agg: dv_core::Aggregate::Count,
        alias: None,
    });
    combo.encodings.size = Some("count_revenue".into());
    visuals.push(combo);

    for (id, chart) in [
        ("treemap", ChartType::Treemap),
        ("waterfall", ChartType::Waterfall),
    ] {
        let mut v = bar.clone();
        v.id = id.into();
        v.chart = chart;
        visuals.push(v);
    }

    let mut gauge = bar;
    gauge.id = "gauge".into();
    gauge.chart = ChartType::Kpi;
    gauge.dimensions.clear();
    gauge.sort = None;
    gauge.encodings = Encodings {
        y: gauge.encodings.y.clone(),
        ..Default::default()
    };
    gauge.options.gauge = true;
    visuals.push(gauge);

    report.visuals = visuals;
    report.dashboards.clear();
    report
}

fn trip_new(format: Format, file: &str) -> (Report, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join(file);
    let exported = export(&new_types_report(), &examples(), format, &target).unwrap();
    let imported = import(
        &target,
        &dir.path().join("imported"),
        &ImportOptions::default(),
    )
    .unwrap();
    // What changed on the way out, then on the way back in.
    (
        imported.report,
        [exported.warnings, imported.warnings].concat(),
    )
}

#[test]
fn combo_treemap_waterfall_and_gauge_round_trip_through_power_bi() {
    let (back, warnings) = trip_new(Format::Pbit, "new.pbit");
    let got = charts(&back);
    assert_eq!(got.len(), 4, "{got:?} {warnings:?}");
    assert_eq!(got[0].0, ChartType::Combo, "{:?}", back.visuals[0]);
    assert!(back.visuals[0].encodings.size.is_some());
    assert_eq!(got[1].0, ChartType::Treemap);
    assert_eq!(back.visuals[1].encodings.x.as_deref(), Some("region"));
    assert_eq!(got[2].0, ChartType::Waterfall);
    assert_eq!((got[3].0, got[3].1.gauge), (ChartType::Kpi, true));
}

#[test]
fn treemaps_round_trip_through_tableau_and_the_rest_say_what_changed() {
    let (back, warnings) = trip_new(Format::Twb, "new.twb");
    let got = charts(&back);
    assert_eq!(got.len(), 4, "{got:?} {warnings:?}");
    assert_eq!(got[1].0, ChartType::Treemap, "{:?}", back.visuals[1]);
    assert_eq!(back.visuals[1].encodings.x.as_deref(), Some("region"));
    let said = |word: &str| warnings.iter().any(|w| w.contains(word));
    assert!(
        said("Dual Axis") && said("Gantt") && said("gauge"),
        "{warnings:?}"
    );
}

#[test]
fn styles_round_trip_through_a_tableau_workbook() {
    let (back, warnings) = trip(Format::Twb, "out.twb");
    let got = charts(&back);
    assert_eq!(got.len(), 5, "{got:?} {warnings:?}");
    assert_eq!(got[0].0, ChartType::Bar);
    assert!(got[0].1.horizontal(), "{got:?}");
    assert_eq!(back.visuals[0].encodings.x.as_deref(), Some("region"));
    assert_eq!(got[2].0, ChartType::Area);
    assert_eq!(got[3].0, ChartType::Pie);
    assert_eq!(back.visuals[3].encodings.x.as_deref(), Some("region"));
    assert_eq!(got[4].0, ChartType::Kpi, "{:?}", back.visuals[4]);
}
