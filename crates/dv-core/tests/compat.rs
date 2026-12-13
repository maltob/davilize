//! Reports saved by earlier versions must keep opening, and saving them again must not
//! lose or change anything. Each folder under `tests/compat/` holds reports as a released
//! version wrote them. Never edit these files: add a new folder for a new version instead.
//! See "Compatibility" in docs/reports.md.

use std::fs;
use std::path::Path;

use dv_core::Report;
use serde_json::Value;

fn fixtures() -> Vec<std::path::PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compat");
    let mut files = Vec::new();
    for version in fs::read_dir(&root).unwrap() {
        for file in fs::read_dir(version.unwrap().path()).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "dvz") {
                files.push(path);
            }
        }
    }
    files.sort();
    assert!(files.len() >= 10, "compat fixtures are missing: {files:?}");
    files
}

#[test]
fn reports_from_earlier_versions_open_and_save_unchanged() {
    for path in fixtures() {
        let text = fs::read_to_string(&path).unwrap();
        let report = Report::from_json(&text)
            .unwrap_or_else(|e| panic!("{} no longer opens: {e}", path.display()));
        let saved = report.to_json().unwrap();
        let before: Value = serde_json::from_str(&text).unwrap();
        let after: Value = serde_json::from_str(&saved).unwrap();
        if let Err(at) = kept(&before, &after, "") {
            panic!("{} changes when saved again, at {at}", path.display());
        }
        // Saving is deterministic: a second save is byte-identical to the first.
        let again = Report::from_json(&saved).unwrap().to_json().unwrap();
        assert_eq!(
            saved,
            again,
            "{} does not save deterministically",
            path.display()
        );
    }
}

/// Whether `after` keeps everything in `before`: every field with the same value. Fields
/// `after` adds must be empty (`[]`, `{}`, `null` or `false`), since saving writes some
/// defaults that a hand-written file can leave out. Returns the path of the first difference.
fn kept(before: &Value, after: &Value, at: &str) -> Result<(), String> {
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => {
            for (key, value) in b {
                let here = format!("{at}/{key}");
                kept(value, a.get(key).ok_or(format!("{here} (dropped)"))?, &here)?;
            }
            for (key, value) in a {
                let empty = matches!(value, Value::Null | Value::Bool(false))
                    || value.as_array().is_some_and(Vec::is_empty)
                    || value.as_object().is_some_and(|o| o.is_empty());
                if !b.contains_key(key) && !empty {
                    return Err(format!("{at}/{key} (added with a value)"));
                }
            }
            Ok(())
        }
        (Value::Array(b), Value::Array(a)) if b.len() == a.len() => b
            .iter()
            .zip(a)
            .enumerate()
            .try_for_each(|(i, (b, a))| kept(b, a, &format!("{at}/{i}"))),
        _ if before == after => Ok(()),
        _ => Err(format!("{at} ({before} became {after})")),
    }
}
