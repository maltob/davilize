//! The CLI contract: the commands, arguments, flags, accepted values and exit codes that
//! scripts and schedulers rely on. From 1.0 these change only by addition.
//!
//! `cli_surface_matches_contract` renders the surface from `--help` and compares it with
//! `tests/cli_contract.txt`. Removing or renaming anything there is a breaking change.
//! Adding a command, flag or value is fine: update the file in the same change (the
//! failure message prints the new text). See docs/cli.md.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Every command path, in the order they appear in the contract file.
const COMMANDS: &[&[&str]] = &[
    &[],
    &["import"],
    &["export"],
    &["inspect"],
    &["run-sql"],
    &["refresh"],
    &["publish"],
    &["param"],
    &["param", "list"],
    &["schedule"],
    &["schedule", "list"],
    &["schedule", "run"],
    &["serve"],
];

fn davilize(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_davilize"))
        .args(args)
        .env_remove("DAVILIZE_CONN_SAMPLE_DB")
        .output()
        .expect("davilize runs")
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .canonicalize()
        .expect("examples folder exists")
}

fn example(name: &str) -> String {
    examples().join(name).to_string_lossy().into_owned()
}

/// The contract lines for one command, read from its `--help`.
fn surface(path: &[&str]) -> Vec<String> {
    let mut args: Vec<&str> = path.to_vec();
    args.push("--help");
    let out = davilize(&args);
    assert!(out.status.success(), "help for {path:?} failed");
    let help = String::from_utf8(out.stdout).unwrap();

    let name = if path.is_empty() {
        "davilize".to_string()
    } else {
        format!("davilize {}", path.join(" "))
    };
    let mut lines = vec![format!("[{name}]")];
    let mut section = "";
    for raw in help.lines() {
        let line = raw.trim();
        if !raw.starts_with(' ') && raw.ends_with(':') {
            section = raw.trim_end_matches(':');
            continue;
        }
        if line.is_empty() {
            continue;
        }
        match section {
            "Commands" => {
                let command = line.split_whitespace().next().unwrap();
                if command != "help" {
                    lines.push(format!("command {command}"));
                }
            }
            "Arguments" if line.starts_with('<') || line.starts_with('[') => {
                let arg = line.split("  ").next().unwrap();
                lines.push(format!("arg {arg}"));
            }
            // Values with their own help are listed as "- name: text" under the flag.
            "Options" if line.starts_with("- ") => {
                let value = line[2..].split(':').next().unwrap().trim();
                match lines.last_mut() {
                    Some(last) if last.starts_with("  values ") => {
                        last.push_str(", ");
                        last.push_str(value);
                    }
                    _ => lines.push(format!("  values {value}")),
                }
            }
            "Options" if line.starts_with('-') => {
                let flag = line.split("  ").next().unwrap();
                lines.push(format!("flag {flag}"));
                if let Some(values) = possible_values(line) {
                    lines.push(format!("  values {values}"));
                }
            }
            "Options" => {
                if let Some(values) = possible_values(line) {
                    lines.push(format!("  values {values}"));
                }
            }
            _ => {}
        }
    }
    lines
}

fn possible_values(line: &str) -> Option<&str> {
    let start = line.find("[possible values: ")? + "[possible values: ".len();
    let end = line[start..].find(']')? + start;
    Some(&line[start..end])
}

#[test]
fn cli_surface_matches_contract() {
    let mut rendered = String::new();
    for path in COMMANDS {
        for line in surface(path) {
            rendered.push_str(&line);
            rendered.push('\n');
        }
        rendered.push('\n');
    }
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli_contract.txt");
    let expected = std::fs::read_to_string(&file)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if expected.trim_end() != rendered.trim_end() {
        let missing: Vec<&str> = expected
            .lines()
            .filter(|l| !l.is_empty() && !rendered.lines().any(|r| r == *l))
            .collect();
        panic!(
            "the CLI surface changed.\nRemoved from the contract (breaking): {missing:#?}\n\
             If only additions remain, replace tests/cli_contract.txt with:\n\n{rendered}"
        );
    }
}

fn code(out: &Output) -> i32 {
    out.status.code().expect("exited normally")
}

#[test]
fn exit_0_on_success() {
    let out = davilize(&["inspect", &example("sample.csv")]);
    assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn exit_2_on_usage_errors() {
    assert_eq!(code(&davilize(&["no-such-command"])), 2);
    assert_eq!(code(&davilize(&["refresh"])), 2);
    assert_eq!(
        code(&davilize(&[
            "refresh", "x.dvz", "--out", "o", "--format", "doc"
        ])),
        2
    );
    assert_eq!(
        code(&davilize(&["refresh", "x.dvz", "--out", "o", "--offline"])),
        2
    );
}

#[test]
fn exit_3_on_input_errors() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let out_dir = out_dir.to_str().unwrap();

    let missing = davilize(&["refresh", "does-not-exist.dvz", "--out", out_dir]);
    assert_eq!(
        code(&missing),
        3,
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );

    let broken = dir.path().join("broken.dvz");
    std::fs::write(&broken, "{ not json").unwrap();
    let broken = davilize(&["refresh", broken.to_str().unwrap(), "--out", out_dir]);
    assert_eq!(
        code(&broken),
        3,
        "{}",
        String::from_utf8_lossy(&broken.stderr)
    );

    let param = davilize(&[
        "refresh",
        &example("sample_params.dvz"),
        "--out",
        out_dir,
        "--param",
        "no_such_parameter=1",
    ]);
    assert_eq!(
        code(&param),
        3,
        "{}",
        String::from_utf8_lossy(&param.stderr)
    );

    let malformed = davilize(&[
        "refresh",
        &example("sample.dvz"),
        "--out",
        out_dir,
        "--param",
        "no-equals-sign",
    ]);
    assert_eq!(code(&malformed), 3);
}

#[test]
fn exit_4_on_query_errors() {
    let out = davilize(&[
        "run-sql",
        &example("sample.csv"),
        "SELECT no_such_column FROM sample",
    ]);
    assert_eq!(code(&out), 4, "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn exit_5_on_output_errors() {
    let dir = tempfile::tempdir().unwrap();
    // A file where the output folder should be.
    let blocker = dir.path().join("out");
    std::fs::write(&blocker, "a file").unwrap();
    let out = davilize(&[
        "refresh",
        &example("sample.dvz"),
        "--out",
        blocker.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 5, "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn exit_6_on_publish_errors() {
    // Nothing listens on port 1, so the connection is refused at once.
    let out = davilize(&[
        "publish",
        &example("sample.dvz"),
        "--target",
        "sftp://nobody@127.0.0.1:1/reports",
    ]);
    assert_eq!(code(&out), 6, "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn json_log_lines_are_json() {
    let out = davilize(&["--json", "refresh", "does-not-exist.dvz", "--out", "unused"]);
    assert_eq!(code(&out), 3);
    let stderr = String::from_utf8(out.stderr).unwrap();
    let mut seen = 0;
    for line in stderr.lines().filter(|l| !l.trim().is_empty()) {
        let event: serde_json::Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("not a JSON line ({e}): {line}"));
        assert!(event.get("level").is_some(), "no level in {line}");
        assert!(event.get("msg").is_some(), "no msg in {line}");
        seen += 1;
    }
    assert!(seen > 0, "no log lines on stderr");
}

#[test]
fn exit_4_when_dataset_sql_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(example("sample.csv"), dir.path().join("sample.csv")).unwrap();
    let report = serde_json::json!({
        "version": 1,
        "name": "refused",
        "sources": [{ "name": "sales_csv", "type": "file", "path": "sample.csv", "format": "csv" }],
        "datasets": [{
            "name": "bad",
            "source": "sales_csv",
            "sql": "SELECT * FROM read_text('sample.csv')"
        }],
        "visuals": []
    });
    let path = dir.path().join("refused.dvz");
    std::fs::write(&path, report.to_string()).unwrap();
    let out = davilize(&["run-sql", path.to_str().unwrap(), "SELECT * FROM bad"]);
    assert_eq!(code(&out), 4, "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("read_text"));
}
