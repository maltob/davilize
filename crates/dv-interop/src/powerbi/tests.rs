use std::io::Write;
use std::path::{Path, PathBuf};

use dv_core::{ChartType, Report};

use crate::{Format, ImportOptions, export, import};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn load(name: &str) -> Report {
    Report::load(&examples().join(name)).unwrap()
}

struct Trip {
    back: Report,
    export_warnings: Vec<String>,
    import_warnings: Vec<String>,
    _dir: tempfile::TempDir,
}

fn round_trip(name: &str, format: Format) -> Trip {
    let report = load(name);
    let dir = tempfile::tempdir().unwrap();
    let target = match format {
        Format::Pbit => dir.path().join("out.pbit"),
        _ => dir.path().join("project"),
    };
    let exported = export(&report, &examples(), format, &target).unwrap();
    let imported = import(
        &target,
        &dir.path().join("imported"),
        &ImportOptions::default(),
    )
    .unwrap();
    Trip {
        back: imported.report,
        export_warnings: exported.warnings,
        import_warnings: imported.warnings,
        _dir: dir,
    }
}

#[test]
fn joined_report_round_trips_through_a_project_folder() {
    let original = load("sample_joined.dvz");
    let t = round_trip("sample_joined.dvz", Format::Pbip);
    assert!(t.export_warnings.is_empty(), "{:?}", t.export_warnings);
    assert!(t.import_warnings.is_empty(), "{:?}", t.import_warnings);

    // Two tables, and the join came back as a relationship.
    assert_eq!(t.back.datasets.len(), 2);
    let sales = t
        .back
        .datasets
        .iter()
        .find(|d| d.name == "sales_managed")
        .unwrap();
    assert_eq!(sales.joins.len(), 1);
    assert_eq!(sales.joins[0].on, original.datasets[0].joins[0].on);

    let visual = &t.back.visuals[0];
    let before = &original.visuals[0];
    assert_eq!(visual.dataset, "sales_managed");
    assert_eq!(visual.chart, ChartType::Bar);
    assert_eq!(visual.dimensions, before.dimensions);
    assert_eq!(visual.measures[0].field, before.measures[0].field);
    assert_eq!(visual.measures[0].agg, before.measures[0].agg);
    let out = visual.measures[0].output_name();
    assert_eq!(visual.encodings.x, before.encodings.x);
    assert_eq!(visual.encodings.y.as_deref(), Some(out.as_str()));
    assert_eq!(visual.sort.as_ref().unwrap().by, out);
    assert_eq!(
        visual.sort.as_ref().unwrap().direction,
        before.sort.as_ref().unwrap().direction
    );
}

#[test]
fn the_project_folder_has_the_expected_layout() {
    let report = load("sample_dashboard.dvz");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("p");
    export(&report, &examples(), Format::Pbip, &out).unwrap();
    let name = crate::util::sanitize(&report.name);
    assert!(out.join(format!("{name}.pbip")).is_file());
    assert!(
        out.join(format!("{name}.SemanticModel/definition/model.tmdl"))
            .is_file()
    );
    assert!(
        out.join(format!("{name}.SemanticModel/definition/tables"))
            .is_dir()
    );
    assert!(
        out.join(format!("{name}.Report/definition/pages/pages.json"))
            .is_file()
    );
    assert!(out.join(format!("{name}.Report/definition.pbir")).is_file());
}

#[test]
fn dashboards_and_filters_round_trip_through_a_template() {
    let original = load("sample_dashboard.dvz");
    let t = round_trip("sample_dashboard.dvz", Format::Pbit);
    // A visual shown on two dashboards becomes one visual per page in Power BI.
    assert!(t.back.visuals.len() >= original.visuals.len());
    assert_eq!(t.back.dashboards.len(), original.dashboards.len());
    for (a, b) in t.back.dashboards[0]
        .items
        .iter()
        .zip(&original.dashboards[0].items)
    {
        assert_eq!((a.x, a.w), (b.x, b.w));
    }
    // Shared dashboard filters are applied to each visual in Power BI.
    for b in &original.visuals {
        let a = t.back.visuals.iter().find(|v| v.title == b.title).unwrap();
        assert!(a.filters.len() >= b.filters.len(), "{}", a.id);
    }
}

#[test]
fn a_dashboard_parameter_filter_uses_the_default_value() {
    // The sample dashboards filter on region = the "region" parameter (default North).
    let t = round_trip("sample_dashboard.dvz", Format::Pbit);
    let visual = t
        .back
        .visuals
        .iter()
        .find(|v| v.title == "Revenue by region")
        .unwrap();
    let region = visual.filters.iter().find(|f| f.field == "region");
    assert!(region.is_some(), "{:?}", visual.filters);
    assert_eq!(region.unwrap().values[0], serde_json::json!("North"));
}

#[test]
fn a_snapshot_table_holds_its_rows_in_the_query() {
    use super::ModelColumn;
    use super::model::snapshot_query;
    let col = |name: &str, ty: &str| ModelColumn {
        name: name.into(),
        data_type: ty.into(),
        expression: None,
    };
    let columns = [
        col("customer", "string"),
        col("orders", "int64"),
        col("avg", "double"),
        col("day", "dateTime"),
        col("ok", "boolean"),
    ];
    let cells: Vec<Vec<String>> = vec![
        vec!["a \"b\"".into(), "".into()],
        vec!["2".into(), "".into()],
        vec!["1.5".into(), "".into()],
        vec!["2024-01-02 03:04:05".into(), "".into()],
        vec!["true".into(), "".into()],
    ];
    let refs: Vec<&Vec<String>> = cells.iter().collect();
    let m = snapshot_query(&columns, &refs).join("\n");
    assert!(m.contains("#table(type table [#\"customer\" = text, #\"orders\" = Int64.Type"));
    assert!(m.contains("{\"a \"\"b\"\"\", 2, 1.5, #datetime(2024, 1, 2, 3, 4, 5), true},"));
    assert!(m.contains("{\"\", null, null, null, null}"));
}

#[test]
fn a_chart_with_a_legend_keeps_one_value() {
    // Power BI rejects several values on a chart that has a legend.
    let t = round_trip("sample.dvz", Format::Pbit);
    assert!(
        t.export_warnings
            .iter()
            .any(|w| w.contains("product_region_mix") && w.contains("left out")),
        "{:?}",
        t.export_warnings
    );
}

#[test]
fn calculated_fields_become_calculated_columns() {
    let dir = tempfile::tempdir().unwrap();
    let mut original = load("sample.dvz");
    original.datasets[0].calculated_fields = vec![
        dv_core::CalculatedField {
            name: "margin".into(),
            expression: "\"revenue\" - \"units\"".into(),
            description: None,
        },
        dv_core::CalculatedField {
            name: "size".into(),
            expression: "CASE WHEN \"units\" > 3 THEN 'big' ELSE 'small' END".into(),
            description: None,
        },
    ];
    let file = dir.path().join("c.pbit");
    export(&original, &examples(), Format::Pbit, &file).unwrap();
    let back = import(&file, &dir.path().join("o"), &ImportOptions::default()).unwrap();
    let fields = &back.report.datasets[0].calculated_fields;
    assert_eq!(fields.len(), 2, "{:?}", back.warnings);
    assert_eq!(fields[0].expression, "\"revenue\" - \"units\"");
    assert_eq!(
        fields[1].expression,
        original.datasets[0].calculated_fields[1].expression
    );
}

#[test]
fn a_pbix_imports_its_layout_with_placeholder_sources() {
    let report = load("sample_joined.dvz");
    let dir = tempfile::tempdir().unwrap();
    let pbit = dir.path().join("a.pbit");
    export(&report, &examples(), Format::Pbit, &pbit).unwrap();

    // A .pbix has the layout but a binary model, so drop the schema.
    let pbix = dir.path().join("a.pbix");
    {
        let mut src = zip::ZipArchive::new(std::fs::File::open(&pbit).unwrap()).unwrap();
        let mut out = zip::ZipWriter::new(std::fs::File::create(&pbix).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for i in 0..src.len() {
            let mut entry = src.by_index(i).unwrap();
            let name = entry
                .enclosed_name()
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if name == "DataModelSchema" {
                continue;
            }
            out.start_file(name, options).unwrap();
            std::io::copy(&mut entry, &mut out).unwrap();
        }
        out.start_file("DataModel", options).unwrap();
        out.write_all(&[0, 1, 2, 3]).unwrap();
        out.finish().unwrap();
    }
    let imported = import(&pbix, &dir.path().join("o"), &ImportOptions::default()).unwrap();
    assert!(imported.warnings.iter().any(|w| w.contains("could not be")));
    assert_eq!(imported.report.visuals.len(), 1);
    assert!(!imported.report.sources.is_empty());
    imported.report.validate().unwrap();
}

#[test]
fn a_written_pbix_reads_back_through_the_model_reader() {
    let report = load("sample_joined.dvz");
    let dir = tempfile::tempdir().unwrap();
    let pbix = dir.path().join("x.pbix");
    let exported = super::export_pbix(&report, &examples(), &pbix, &Default::default()).unwrap();
    assert!(exported.warnings.iter().any(|w| w.contains("snapshot")));
    assert!(!exported.warnings.iter().any(|w| w.contains("relationship")));

    // The model reader that decodes Desktop's own files must accept ours.
    let model = ripbi_core::ingest::semantic_model(&pbix).unwrap().value;
    let names: Vec<&str> = model.tables.iter().map(|t| t.name.as_str()).collect();
    assert!(
        names.contains(&"sales_managed") && names.contains(&"regions"),
        "{names:?}"
    );
    let sales = model
        .tables
        .iter()
        .find(|t| t.name == "sales_managed")
        .unwrap();
    let columns: Vec<&str> = sales.columns.iter().map(|c| c.name.as_str()).collect();
    assert!(columns.contains(&"revenue") && columns.contains(&"region"));
    assert_eq!(model.relationships.len(), 1);
    assert_eq!(model.relationships[0].from_column, "region");
    assert_eq!(model.relationships[0].to_table, "regions");

    let imported = import(&pbix, &dir.path().join("o"), &ImportOptions::default()).unwrap();
    imported.report.validate().unwrap();
    assert_eq!(imported.report.datasets.len(), 2);
    let sales = imported
        .report
        .datasets
        .iter()
        .find(|d| d.name == "sales_managed")
        .unwrap();
    assert_eq!(sales.joins.len(), 1);
    assert_eq!(imported.report.visuals.len(), report.visuals.len());
}

#[test]
fn a_multi_key_join_becomes_one_relationship_on_a_key_column() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    std::fs::write(
        data.join("fact.csv"),
        "n,year,region,amount\n1,2020,north,5\n2,2021,south,7\n3,2019,north,9\n",
    )
    .unwrap();
    std::fs::write(
        data.join("dim.csv"),
        "year,region,label\n2020,north,A\n2021,south,B\n",
    )
    .unwrap();
    let report: Report = serde_json::from_value(serde_json::json!({
        "version": 1, "name": "multi",
        "sources": [
            {"name": "fact_csv", "type": "file", "path": "fact.csv", "format": "csv"},
            {"name": "dim_csv", "type": "file", "path": "dim.csv", "format": "csv"}
        ],
        "datasets": [{"name": "fact", "source": "fact_csv", "joins": [{
            "with": "dim_csv", "kind": "left",
            "on": [{"left": "year", "right": "year"}, {"left": "region", "right": "region"}]}]}],
        "visuals": [], "parameters": [], "dashboards": []
    }))
    .unwrap();

    let pbix = data.join("m.pbix");
    let exported = super::export_pbix(&report, data, &pbix, &Default::default()).unwrap();
    assert!(
        !exported.warnings.iter().any(|w| w.contains("keys")),
        "{:?}",
        exported.warnings
    );
    let model = ripbi_core::ingest::semantic_model(&pbix).unwrap().value;
    assert_eq!(model.relationships.len(), 1);
    let rel = &model.relationships[0];
    assert!(rel.from_column.starts_with("key "), "{}", rel.from_column);
    assert!(rel.to_column.starts_with("key "), "{}", rel.to_column);
}

#[test]
fn tmdl_tables_parse_back() {
    use super::model::{parse_tmdl_table, tmdl_table};
    use super::{ModelColumn, ModelTable};
    let table = ModelTable {
        name: "Sales Data".into(),
        columns: vec![
            ModelColumn {
                name: "region".into(),
                data_type: "string".into(),
                expression: None,
            },
            ModelColumn {
                name: "margin".into(),
                data_type: "double".into(),
                expression: Some("[revenue] - [cost]".into()),
            },
        ],
        measures: vec![("Total".into(), "SUM('Sales Data'[revenue])".into())],
        csv_path: None,
        key_columns: Vec::new(),
        snapshot: false,
        live: None,
    };
    let query = vec![
        "let".to_string(),
        "    Source = Csv.Document(File.Contents(\"C:/d/x.csv\"))".into(),
        "in".into(),
        "    Source".into(),
    ];
    let parsed = parse_tmdl_table(&tmdl_table(&table, Some(&query))).unwrap();
    assert_eq!(parsed.name, "Sales Data");
    assert_eq!(parsed.columns.len(), 2);
    assert_eq!(
        parsed.columns[1].expression.as_deref(),
        Some("[revenue] - [cost]")
    );
    assert_eq!(parsed.measures[0].0, "Total");
    assert_eq!(parsed.csv_path.as_deref(), Some("C:/d/x.csv"));
}

/// Builds a `.pbix` from the joined example by dropping its readable model.
fn joined_pbix(dir: &Path) -> PathBuf {
    let report = load("sample_joined.dvz");
    let pbit = dir.join("a.pbit");
    export(&report, &examples(), Format::Pbit, &pbit).unwrap();
    let pbix = dir.join("a.pbix");
    let mut src = zip::ZipArchive::new(std::fs::File::open(&pbit).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(std::fs::File::create(&pbix).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for i in 0..src.len() {
        let mut entry = src.by_index(i).unwrap();
        let name = entry
            .enclosed_name()
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if name != "DataModelSchema" {
            out.start_file(name, options).unwrap();
            std::io::copy(&mut entry, &mut out).unwrap();
        }
    }
    out.start_file("DataModel", options).unwrap();
    out.write_all(&[0, 1, 2, 3]).unwrap();
    out.finish().unwrap();
    pbix
}

#[test]
fn a_pbix_visual_is_built_on_the_table_holding_its_measures() {
    let dir = tempfile::tempdir().unwrap();
    let pbix = joined_pbix(dir.path());
    let imported = import(&pbix, &dir.path().join("o"), &ImportOptions::default()).unwrap();
    // The measure comes from sales_managed and the dimension from regions.
    assert_eq!(imported.report.visuals[0].dataset, "sales_managed");
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| w.contains("built on 'sales_managed'"))
    );
}

#[test]
fn a_pbix_joins_tables_whose_csv_files_share_a_column() {
    let dir = tempfile::tempdir().unwrap();
    let pbix = joined_pbix(dir.path());
    std::fs::write(dir.path().join("regions.csv"), "region,manager\nEast,Ann\n").unwrap();
    std::fs::write(
        dir.path().join("sales_managed.csv"),
        "region,revenue\nEast,10\n",
    )
    .unwrap();
    let imported = import(&pbix, &dir.path().join("o"), &ImportOptions::default()).unwrap();
    let dataset = imported
        .report
        .datasets
        .iter()
        .find(|d| d.name == "sales_managed")
        .unwrap();
    assert_eq!(dataset.joins.len(), 1);
    assert_eq!(dataset.joins[0].on[0].left, "region");
    assert!(!imported.warnings.iter().any(|w| w.contains("not related")));
    assert!(!imported.warnings.iter().any(|w| w.contains("not found")));
    imported.report.validate().unwrap();
}

/// `examples/sample_joined.pbix` was saved by Power BI Desktop, so its model is
/// the real compressed `DataModel`.
#[test]
fn a_real_pbix_model_is_read_without_placeholders() {
    let dir = tempfile::tempdir().unwrap();
    let imported = import(
        &examples().join("sample_joined.pbix"),
        dir.path(),
        &ImportOptions::default(),
    )
    .unwrap();
    // The file records the author's absolute data paths, which exist only on their machine.
    let other: Vec<_> = imported
        .warnings
        .iter()
        .filter(|w| !w.contains("was not found at"))
        .collect();
    assert!(other.is_empty(), "{other:?}");
    let sales = imported
        .report
        .datasets
        .iter()
        .find(|d| d.name == "sales_managed")
        .unwrap();
    assert_eq!(sales.joins.len(), 1);
    assert_eq!(sales.joins[0].on[0].left, "region");
    assert_eq!(imported.report.visuals[0].dataset, "sales_managed");
    imported.report.validate().unwrap();
}

/// The browser reads a .pbix model from memory; it must see what the file reader sees.
#[test]
fn a_pbix_model_reads_the_same_from_memory() {
    let report = load("sample_joined.dvz");
    let dir = tempfile::tempdir().unwrap();
    let pbix = dir.path().join("x.pbix");
    super::export_pbix(&report, &examples(), &pbix, &Default::default()).unwrap();

    let from_file = ripbi_core::ingest::semantic_model(&pbix).unwrap().value;
    let bytes = std::fs::read(&pbix).unwrap();
    let from_memory = ripbi_core::ingest::semantic_model_from_archive_bytes(&bytes, &pbix)
        .unwrap()
        .value;
    let shape = |m: &ripbi_core::TabularDatabase| {
        m.tables
            .iter()
            .map(|t| {
                let columns: Vec<String> = t.columns.iter().map(|c| c.name.clone()).collect();
                (t.name.clone(), columns)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&from_file), shape(&from_memory));
    assert_eq!(
        from_file.relationships.len(),
        from_memory.relationships.len()
    );
    assert!(!from_memory.relationships.is_empty());
}

fn text_under(dir: &Path) -> String {
    let mut out = String::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.push_str(&text_under(&path));
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            out.push_str(&text);
        }
    }
    out
}

#[test]
fn a_country_map_becomes_a_filled_map_and_a_geo_file_map_a_table() {
    let mut report = load("sample.dvz");
    report.visuals.truncate(1);
    report.visuals[0].chart = ChartType::Map;
    // Coloured by the measure, as a country map is.
    let measure = report.visuals[0].encodings.y.take();
    report.visuals[0].encodings.color = measure;
    let dir = tempfile::tempdir().unwrap();
    let exported = export(&report, &examples(), Format::Pbip, &dir.path().join("p")).unwrap();
    let text = text_under(dir.path());
    assert!(text.contains("filledMap"));
    // The colour scale is written as Power BI saves Fill colors > fx > Gradient.
    assert!(
        text.contains("linearGradient3")
            && text.contains("#440154")
            && text.contains("#21918c")
            && text.contains("dataViewWildcard")
    );
    assert!(
        !exported.warnings.iter().any(|w| w.contains("Fill colors")),
        "{:?}",
        exported.warnings
    );
    // The template (.pbit) carries it too; its layout is UTF-16LE.
    let pbit = dir.path().join("m.pbit");
    export(&report, &examples(), Format::Pbit, &pbit).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&pbit).unwrap()).unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut zip.by_name("Report/Layout").unwrap(), &mut bytes).unwrap();
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    assert!(String::from_utf16_lossy(&units).contains("linearGradient3"));
    // And back: the filled map imports as a map of the same places.
    let back = import(
        &dir.path().join("p"),
        &dir.path().join("back"),
        &ImportOptions::default(),
    )
    .unwrap();
    let map = back
        .report
        .visuals
        .iter()
        .find(|v| v.chart == ChartType::Map)
        .expect("a map visual");
    assert_eq!(map.encodings.x, report.visuals[0].encodings.x);
    assert!(
        map.encodings.color.is_some(),
        "the coloured measure comes back"
    );

    report.visuals[0].encodings.x = Some("geom".into());
    let dir = tempfile::tempdir().unwrap();
    let exported = export(&report, &examples(), Format::Pbip, &dir.path().join("p")).unwrap();
    assert!(!text_under(dir.path()).contains("filledMap"));
    assert!(
        exported
            .warnings
            .iter()
            .any(|w| w.contains("became a table")),
        "{:?}",
        exported.warnings
    );
}
