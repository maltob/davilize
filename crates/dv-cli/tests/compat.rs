//! Reports saved by earlier versions must keep giving the same results. Runs every report in
//! `dv-core/tests/compat/` whose sources are local files, and compares each visual's rows with
//! those in `compat/expected/`. The report files are opened and re-saved by dv-core's own
//! `compat` test.
//!
//! `compat/data/` is a copy of the example data, so that changing an example changes nothing
//! here. Never edit the expected rows to make this pass: people's reports would change too.

use std::path::{Path, PathBuf};
use std::process::Command;

use dv_core::{Report, SourceKind, remote_url};

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
}

/// A CSV file's lines, sorted: most results have no promised order.
fn rows(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    lines.sort();
    lines
}

#[test]
fn reports_from_earlier_versions_give_the_same_results() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compat");
    let reports = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dv-core/tests/compat");
    let mut ran = 0;
    for path in files(&reports).iter().flat_map(|version| files(version)) {
        let report = Report::load(&path).unwrap();
        let local = report.sources.iter().all(|source| {
            matches!(&source.kind, SourceKind::File { path, .. } if remote_url(path).is_none())
        });
        if !local {
            continue;
        }
        let version = path.parent().unwrap().file_name().unwrap();
        let stem = path.file_stem().unwrap();
        let name = format!("{}/{}", version.display(), stem.display());

        let dir = tempfile::tempdir().unwrap();
        for data in files(&here.join("data")) {
            std::fs::copy(&data, dir.path().join(data.file_name().unwrap())).unwrap();
        }
        let copy = dir.path().join(path.file_name().unwrap());
        std::fs::copy(&path, &copy).unwrap();
        let out_dir = dir.path().join("out");
        let out = Command::new(env!("CARGO_BIN_EXE_davilize"))
            .arg("refresh")
            .arg(&copy)
            .arg("--out")
            .arg(&out_dir)
            // Drawing a PNG and the page as well shows that every chart still draws.
            .args(["--format", "csv,png,html"])
            .output()
            .expect("davilize runs");
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        let expected = here.join("expected").join(version).join(stem);
        for visual in &report.visuals {
            let file = format!("{}.csv", visual.id);
            assert_eq!(
                rows(&out_dir.join(&file)),
                rows(&expected.join(&file)),
                "{name}: '{}' gives other rows than it did",
                visual.id
            );
            assert!(out_dir.join(format!("{}.png", visual.id)).exists());
        }
        ran += 1;
    }
    assert!(ran >= 7, "only {ran} reports ran");
}
