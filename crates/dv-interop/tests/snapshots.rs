//! Datasets Power BI and Tableau cannot rebuild (custom SQL, IP lookups) are exported as CSV
//! files of their rows, written beside the export.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use dv_core::{
    CalculatedField, Dataset, FileFormat, Join, JoinKey, JoinKind, KeyMatch, Report, Source,
    SourceKind,
};
use dv_interop::{ExportOptions, Format, Snapshot, export_with, snapshots};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// The sample report (whose `big_orders` dataset is a SQL query) plus a dataset that looks
/// each order's region up in a list of networks.
fn report(networks: &Path) -> Report {
    let mut report = Report::load(&examples().join("sample.dvz")).unwrap();
    report.sources.push(Source {
        name: "networks".into(),
        kind: SourceKind::File {
            path: networks.to_path_buf(),
            format: FileFormat::Csv,
        },
    });
    report.datasets.push(Dataset {
        name: "lookup".into(),
        source: "sales_csv".into(),
        sql: None,
        joins: vec![Join {
            with: "networks".into(),
            kind: JoinKind::Left,
            on: vec![JoinKey {
                left: "region".into(),
                right: "cidr".into(),
                matches: KeyMatch::IpInNetwork,
                right_end: None,
            }],
        }],
        calculated_fields: vec![CalculatedField {
            name: "double_units".into(),
            expression: "units * 2".into(),
            description: None,
        }],
    });
    report
}

#[test]
fn snapshots_cover_sql_and_ip_joins_but_not_sql_in_a_pbix() {
    let dir = tempfile::tempdir().unwrap();
    let report = report(&dir.path().join("networks.csv"));
    let out = dir.path().join("out.twb");
    let names = |list: Vec<Snapshot>| list.into_iter().map(|s| s.dataset).collect::<Vec<_>>();
    assert_eq!(
        names(snapshots(&report, Format::Twb, &out)),
        ["big_orders", "lookup"]
    );
    assert_eq!(names(snapshots(&report, Format::Pbix, &out)), ["lookup"]);
    let lookup = snapshots(&report, Format::Pbit, &dir.path().join("out.pbit"))
        .pop()
        .unwrap();
    assert_eq!(lookup.exclude, ["double_units"]);
    assert_eq!(lookup.path, dir.path().join("out.lookup.csv"));
    let project = snapshots(&report, Format::Pbip, &dir.path().join("out_pbip"))
        .pop()
        .unwrap();
    assert_eq!(
        project.path,
        dir.path().join("out_pbip").join("out_pbip.lookup.csv")
    );
}

#[test]
fn exported_workbook_reads_the_snapshot_files() {
    let dir = tempfile::tempdir().unwrap();
    let networks = dir.path().join("networks.csv");
    std::fs::write(&networks, "cidr,label\n10.0.0.0/8,VPN\n").unwrap();
    let report = report(&networks);
    let written = RefCell::new(Vec::new());
    let write = |s: &Snapshot| {
        std::fs::write(&s.path, "order_id,region,cidr,label\n1001,North,,\n")
            .map_err(|e| e.to_string())?;
        written.borrow_mut().push(s.dataset.clone());
        Ok(())
    };
    let options = ExportOptions {
        write_snapshot: Some(&write),
        ..Default::default()
    };
    let out = dir.path().join("out.twb");
    let exported = export_with(&report, &examples(), Format::Twb, &out, &options).unwrap();
    assert_eq!(*written.borrow(), ["big_orders", "lookup"]);
    assert!(exported.files.contains(&dir.path().join("out.lookup.csv")));
    let ip_warning = exported
        .warnings
        .iter()
        .find(|w| w.contains("'lookup'"))
        .expect("a warning for the IP lookup");
    assert!(
        ip_warning.contains("an IP lookup") && ip_warning.contains("out.lookup.csv"),
        "{ip_warning}"
    );
    let xml = std::fs::read_to_string(&out).unwrap();
    assert!(
        xml.contains("out.lookup.csv"),
        "the workbook reads the snapshot"
    );
    assert!(
        xml.contains("out.big_orders.csv"),
        "the workbook reads the SQL snapshot"
    );

    // Power BI too.
    let pbit = dir.path().join("out.pbit");
    let exported = export_with(&report, &examples(), Format::Pbit, &pbit, &options).unwrap();
    assert!(
        exported
            .warnings
            .iter()
            .any(|w| w.contains("Power BI cannot run"))
    );
    assert!(dir.path().join("out.lookup.csv").exists());
}

#[test]
fn without_a_writer_the_export_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let networks = dir.path().join("networks.csv");
    std::fs::write(&networks, "cidr,label\n10.0.0.0/8,VPN\n").unwrap();
    let report = report(&networks);
    let out = dir.path().join("plain.twb");
    dv_interop::export(&report, &examples(), Format::Twb, &out).unwrap();
    assert!(!dir.path().join("plain.lookup.csv").exists());
}

#[test]
fn datasets_over_web_and_database_sources_are_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let mut report = report(&dir.path().join("networks.csv"));
    let api: Source = serde_json::from_value(serde_json::json!({
        "name": "api", "type": "web", "url": "https://example.com/rows.json"
    }))
    .unwrap();
    report.sources.push(api);
    report.sources.push(Source {
        name: "warehouse".into(),
        kind: SourceKind::Database {
            kind: dv_core::DbKind::Mysql,
            connection: "warehouse".into(),
        },
    });
    for (name, source) in [("people", "api"), ("stock", "warehouse")] {
        report.datasets.push(Dataset {
            name: name.into(),
            source: source.into(),
            sql: None,
            joins: vec![],
            calculated_fields: vec![],
        });
    }
    let out = dir.path().join("out.pbix");
    let names: Vec<_> = snapshots(&report, Format::Pbix, &out)
        .into_iter()
        .map(|s| s.dataset)
        .collect();
    assert_eq!(names, ["lookup", "people", "stock"]);
}
