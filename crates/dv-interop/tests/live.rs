//! Datasets over Postgres and MySQL sources exported as live queries, and read back.

use dv_core::{Dataset, DbKind, Join, JoinKey, JoinKind, Report, Source, SourceKind, Visual};
use dv_interop::{ExportOptions, Format, ImportOptions, export_with, import};

fn report() -> Report {
    let mut report = Report::new("Live");
    for (name, kind) in [("shop", DbKind::Mysql), ("wh", DbKind::Postgres)] {
        report.sources.push(Source {
            name: name.into(),
            kind: SourceKind::Database {
                kind,
                connection: format!("{name}-db"),
            },
        });
    }
    let sql = |name: &str, sql: &str| Dataset {
        name: name.into(),
        source: if name.starts_with("pg") { "wh" } else { "shop" }.into(),
        sql: Some(sql.into()),
        joins: vec![],
        calculated_fields: vec![],
    };
    report.datasets.push(sql(
        "orders",
        r#"SELECT * FROM "shop"."orders" WHERE "units" > 1"#,
    ));
    report
        .datasets
        .push(sql("regions", r#"SELECT * FROM "shop"."regions""#));
    report
        .datasets
        .push(sql("pg_stock", r#"SELECT item, qty FROM "wh"."stock""#));
    report.datasets.push(Dataset {
        name: "joined".into(),
        source: "orders".into(),
        sql: None,
        joins: vec![Join {
            with: "regions".into(),
            kind: JoinKind::Left,
            on: vec![JoinKey {
                left: "region".into(),
                right: "region".into(),
                ..Default::default()
            }],
        }],
        calculated_fields: vec![],
    });
    let visual: Visual = serde_json::from_value(serde_json::json!({
        "id": "units", "title": "Units", "dataset": "joined", "chart": "bar",
        "encodings": { "x": "manager", "y": "units" }, "dimensions": ["manager"],
        "measures": [{ "field": "units", "agg": "sum", "alias": "units" }]
    }))
    .unwrap();
    report.visuals.push(visual);
    report
}

fn targets(name: &str) -> Option<String> {
    match name {
        "shop-db" => {
            Some("host=db.example.com port=3307 user=reader password=hunter2 database=shop".into())
        }
        "wh-db" => Some("postgresql://analyst:hunter2@pg.example.com/warehouse".into()),
        _ => None,
    }
}

fn columns(name: &str) -> Result<Vec<(String, String)>, String> {
    Ok(match name {
        "orders" => vec![
            ("region".into(), "string".into()),
            ("units".into(), "int64".into()),
        ],
        "regions" => vec![
            ("region".into(), "string".into()),
            ("manager".into(), "string".into()),
        ],
        _ => vec![
            ("item".into(), "string".into()),
            ("qty".into(), "int64".into()),
        ],
    })
}

fn all_text(dir: &std::path::Path) -> String {
    let mut text = String::new();
    for entry in walkdir(dir) {
        let bytes = std::fs::read(&entry).unwrap();
        if entry.extension().is_some_and(|e| e == "pbit") {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
            for i in 0..zip.len() {
                let mut f = zip.by_index(i).unwrap();
                let mut buf = Vec::new();
                std::io::Read::read_to_end(&mut f, &mut buf).unwrap();
                text.push_str(&String::from_utf8_lossy(&buf).replace('\0', ""));
            }
        } else {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    text
}

fn walkdir(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(walkdir(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn live_exports_keep_the_database_and_never_the_password() {
    let report = report();
    for format in [Format::Twb, Format::Pbit, Format::Pbip] {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join(match format {
            Format::Twb => "live.twb",
            Format::Pbit => "live.pbit",
            _ => "live_pbip",
        });
        let options = ExportOptions {
            connection_targets: Some(&targets),
            dataset_columns: Some(&columns),
            write_snapshot: Some(&|_| panic!("nothing should be saved as CSV")),
            ..Default::default()
        };
        let exported = export_with(&report, dir.path(), format, &out, &options).unwrap();
        assert!(
            !exported
                .warnings
                .iter()
                .any(|w| w.contains("live connection")),
            "{format:?}: {:?}",
            exported.warnings
        );
        let text = all_text(dir.path());
        assert!(!text.contains("hunter2"), "{format:?} holds the password");
        assert!(text.contains("db.example.com"), "{format:?}");
        assert!(text.contains("warehouse"), "{format:?}");

        let back_dir = tempfile::tempdir().unwrap();
        let imported = import(&out, back_dir.path(), &ImportOptions::default()).unwrap();
        let back = imported.report;
        let kinds: Vec<DbKind> = back
            .sources
            .iter()
            .filter_map(|s| match &s.kind {
                SourceKind::Database { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect();
        assert!(
            kinds.contains(&DbKind::Mysql),
            "{format:?}: {:?}",
            back.sources
        );
        assert!(kinds.contains(&DbKind::Postgres), "{format:?}");
        assert!(
            !back
                .sources
                .iter()
                .any(|s| matches!(s.kind, SourceKind::File { .. })),
            "{format:?}: {:?}",
            back.sources
        );
        let sqls: Vec<&str> = back
            .datasets
            .iter()
            .filter_map(|d| d.sql.as_deref())
            .collect();
        assert!(
            sqls.iter()
                .any(|s| s.contains(r#"."orders" WHERE "units" > 1"#)),
            "{format:?}: {sqls:?}"
        );
        assert!(
            back.datasets.iter().any(|d| !d.joins.is_empty()),
            "{format:?}: the join is kept"
        );
        assert!(
            imported
                .warnings
                .iter()
                .any(|w| w.contains("host=db.example.com")),
            "{format:?}: {:?}",
            imported.warnings
        );
        back.validate().unwrap();
    }
}

#[test]
fn unconfigured_or_duckdb_only_datasets_fall_back_to_snapshots() {
    let mut report = report();
    report.datasets[2].sql = Some(r#"SELECT item, qty::double AS q FROM "wh"."stock""#.into());
    let dir = tempfile::tempdir().unwrap();
    let saved = std::cell::RefCell::new(Vec::new());
    let write = |s: &dv_interop::Snapshot| {
        std::fs::write(&s.path, "item,q\na,1\n").unwrap();
        saved.borrow_mut().push(s.dataset.clone());
        Ok(())
    };
    let only_shop = |name: &str| (name == "shop-db").then(|| targets(name)).flatten();
    let options = ExportOptions {
        connection_targets: Some(&only_shop),
        write_snapshot: Some(&write),
        ..Default::default()
    };
    let exported = export_with(
        &report,
        dir.path(),
        Format::Twb,
        &dir.path().join("x.twb"),
        &options,
    )
    .unwrap();
    assert_eq!(*saved.borrow(), ["pg_stock"]);
    assert!(
        exported
            .warnings
            .iter()
            .any(|w| w.contains("pg_stock") && w.contains("not configured")),
        "{:?}",
        exported.warnings
    );

    // Configured, but with DuckDB-only SQL.
    saved.borrow_mut().clear();
    let options = ExportOptions {
        connection_targets: Some(&targets),
        write_snapshot: Some(&write),
        ..Default::default()
    };
    let exported = export_with(
        &report,
        dir.path(),
        Format::Twb,
        &dir.path().join("y.twb"),
        &options,
    )
    .unwrap();
    assert_eq!(*saved.borrow(), ["pg_stock"]);
    assert!(
        exported
            .warnings
            .iter()
            .any(|w| w.contains("pg_stock") && w.contains("'::'")),
        "{:?}",
        exported.warnings
    );
}
