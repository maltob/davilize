//! Engine tests for a dataset's own SQL: ordinary queries run, and a shared report
//! cannot use its SQL to write or read files, attach databases or change settings.

use std::fs;
use std::path::Path;

use dv_core::{Dataset, FileFormat, Source, SourceKind};

use crate::Engine;

const SAMPLE_CSV: &str =
    "region,units,revenue\nNorth,3,30.0\nSouth,5,55.5\nNorth,2,20.0\nWest,7,70.0\n";

fn engine_with_sales(dir: &Path) -> Engine {
    let path = dir.join("sample.csv");
    fs::write(&path, SAMPLE_CSV).unwrap();
    let engine = Engine::new().unwrap();
    engine
        .register_source(
            &Source {
                name: "sales".into(),
                kind: SourceKind::File {
                    path,
                    format: FileFormat::Csv,
                },
            },
            Path::new(""),
        )
        .unwrap();
    engine
}

fn dataset(name: &str, sql: &str) -> Dataset {
    Dataset {
        name: name.into(),
        source: "sales".into(),
        sql: Some(sql.into()),
        joins: Vec::new(),
        calculated_fields: Vec::new(),
    }
}

#[test]
fn ordinary_dataset_queries_still_run() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine_with_sales(dir.path());
    for (i, sql) in [
        "SELECT * FROM sales WHERE units >= 5",
        "select region, sum(units) AS units FROM sales GROUP BY region ORDER BY 2 DESC LIMIT 2;",
        "WITH t AS (SELECT region, revenue FROM sales) SELECT t.*, row_number() OVER (ORDER BY revenue) AS n FROM t",
        "SELECT a.region FROM sales a JOIN sales b USING (region) WHERE a.region IN (SELECT region FROM sales)",
        "SELECT region FROM sales UNION ALL SELECT 'East'",
        "SELECT region, CAST(units AS DOUBLE) / 2 AS half, upper(region) LIKE 'N%' AS north, current_date AS today FROM \"sales\"",
    ]
    .iter()
    .enumerate()
    {
        let name = format!("d{i}");
        engine
            .register_dataset(&dataset(&name, sql))
            .unwrap_or_else(|e| panic!("should accept {sql}: {e}"));
    }
    // A dataset can read an earlier dataset.
    engine
        .register_dataset(&dataset("later", "SELECT * FROM d0"))
        .unwrap();
}

#[test]
fn hostile_dataset_queries_are_refused_and_have_no_effect() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine_with_sales(dir.path());
    let written = dir.path().join("pwned.txt");
    let target = written.to_string_lossy().replace('\'', "''");
    let secret = dir.path().join("secret.txt");
    fs::write(&secret, "secret").unwrap();
    let secret = secret.to_string_lossy().replace('\'', "''");
    let hostile = [
        format!("SELECT * FROM sales; COPY (SELECT 'pwned') TO '{target}'"),
        format!("COPY (SELECT 'pwned') TO '{target}'"),
        format!("SELECT * FROM read_text('{secret}')"),
        format!("SELECT * FROM read_csv('{secret}')"),
        format!("SELECT * FROM '{secret}'"),
        "SELECT * FROM glob('*')".to_string(),
        "SELECT getenv('PATH') AS p FROM sales".to_string(),
        "SELECT current_setting('home_directory') AS h".to_string(),
        "SELECT * FROM duckdb_settings()".to_string(),
        "SELECT * FROM duckdb_databases".to_string(),
        "SELECT * FROM information_schema.tables".to_string(),
        "SELECT * FROM memory.main.sales".to_string(),
        "SELECT * FROM sales; ATTACH 'x.db' AS x".to_string(),
        "SELECT * FROM sales; SET enable_external_access = true".to_string(),
        "SELECT * FROM sales; INSTALL httpfs".to_string(),
        "SELECT * FROM sales WHERE units > $1".to_string(),
        "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r) SELECT * FROM r"
            .to_string(),
        "SELECT * FROM missing_table".to_string(),
        "SELECT main.upper(region) FROM sales".to_string(),
        "SELECT\u{0} 1".to_string(),
        "   ".to_string(),
    ];
    for sql in &hostile {
        let err = engine
            .register_dataset(&dataset("evil", sql))
            .expect_err(&format!("should refuse {sql}"));
        assert!(
            err.to_string().contains("dataset 'evil' sql"),
            "{sql} gave an unclear error: {err}"
        );
    }
    assert!(!written.exists(), "a refused query wrote a file");
    assert!(
        engine.query("SELECT * FROM evil").is_err(),
        "a refused dataset left a view behind"
    );
}
