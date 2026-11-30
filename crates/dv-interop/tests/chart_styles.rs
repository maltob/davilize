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
    kpi.encodings = Encodings { y: kpi.encodings.y.clone(), ..Default::default() };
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
    let imported = import(&target, &dir.path().join("imported"), &ImportOptions::default()).unwrap();
    (imported.report, imported.warnings)
}

fn charts(report: &Report) -> Vec<(ChartType, ChartOptions)> {
    report.visuals.iter().map(|v| (v.chart, v.options.clone())).collect()
}

#[test]
fn styles_round_trip_through_a_power_bi_template() {
    let (back, warnings) = trip(Format::Pbit, "out.pbit");
    let got = charts(&back);
    assert_eq!(got.len(), 5, "{got:?} {warnings:?}");
    assert_eq!(got[0].0, ChartType::Bar);
    assert!(got[0].1.horizontal(), "{got:?}");
    assert_eq!((got[1].0, got[1].1.stack), (ChartType::Bar, Some(Stack::Percent)));
    assert_eq!(got[2].0, ChartType::Area);
    assert_eq!((got[3].0, got[3].1.donut), (ChartType::Pie, true));
    assert_eq!(got[4].0, ChartType::Kpi);
    assert!(back.visuals[4].encodings.y.is_some());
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
