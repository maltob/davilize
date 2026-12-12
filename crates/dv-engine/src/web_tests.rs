//! Web sources read from a small HTTP server on this machine.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use duckdb::arrow::array::Int64Array;
use dv_core::web::{Paging, WebAuth, WebFormat};
use dv_core::{Source, SourceKind};

use crate::{Engine, EngineError};

/// A request the server saw: its path and query, and its headers (lowercase names).
#[derive(Debug, Clone)]
struct Seen {
    target: String,
    headers: Vec<(String, String)>,
}

/// Serves `respond(target) -> (status, body)` on a free port until the test ends. Returns
/// the base URL and the requests seen.
fn serve(
    respond: impl Fn(&str) -> (u16, String) + Send + 'static,
) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let target = line.split_whitespace().nth(1).unwrap_or("/").to_string();
            let mut headers = Vec::new();
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':') {
                    headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                }
            }
            let (status, body) = respond(&target);
            log.lock().unwrap().push(Seen { target, headers });
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (base, seen)
}

fn web(name: &str, url: String) -> Source {
    Source {
        name: name.into(),
        kind: SourceKind::Web {
            url,
            format: WebFormat::Json,
            rows: None,
            auth: WebAuth::Anonymous,
            connection: None,
            paging: None,
            max_pages: None,
        },
    }
}

fn set(
    source: &mut Source,
    f: impl FnOnce(&mut WebAuth, &mut Option<Paging>, &mut WebFormat, &mut Option<String>),
) {
    if let SourceKind::Web {
        auth,
        paging,
        format,
        rows,
        ..
    } = &mut source.kind
    {
        f(auth, paging, format, rows);
    }
}

fn count(engine: &Engine, sql: &str) -> i64 {
    let batches = engine
        .query(&format!("SELECT CAST(({sql}) AS BIGINT)"))
        .unwrap();
    batches[0]
        .column(0)
        .as_any()
        .downcast_ref::<Int64Array>()
        .unwrap()
        .value(0)
}

#[test]
fn json_pages_are_followed_by_next_link() {
    let (base, seen) = serve(|target| {
        let body = if target.contains("skip=2") {
            r#"{"value": [{"id": 3, "name": "c"}]}"#.to_string()
        } else {
            r#"{"value": [{"id": 1, "name": "a"}, {"id": 2, "name": "b"}], "@odata.nextLink": "/users?skip=2"}"#
                .to_string()
        };
        (200, body)
    });
    let mut source = web("users", format!("{base}/users"));
    set(&mut source, |_, paging, _, rows| {
        *paging = Some(Paging::NextLink {
            path: "@odata.nextLink".into(),
        });
        *rows = Some("value".into());
    });
    let engine = Engine::new().unwrap();
    engine.register_source(&source, Path::new("")).unwrap();
    assert_eq!(count(&engine, r#"SELECT count(*) FROM "users""#), 3);
    assert_eq!(count(&engine, r#"SELECT max(id) FROM "users""#), 3);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn csv_pages_by_number_stop_at_an_empty_page() {
    let (base, _) = serve(|target| {
        let body = if target.ends_with("page=1") {
            "city,people\nOslo,700\nBergen,290\n"
        } else if target.ends_with("page=2") {
            "city,people\nTromso,77\n"
        } else {
            "city,people\n"
        };
        (200, body.to_string())
    });
    let mut source = web("cities", format!("{base}/cities.csv"));
    set(&mut source, |_, paging, format, _| {
        *format = WebFormat::Csv;
        *paging = Some(Paging::Page {
            param: "page".into(),
            start: 1,
        });
    });
    let engine = Engine::new().unwrap();
    engine.register_source(&source, Path::new("")).unwrap();
    assert_eq!(count(&engine, r#"SELECT sum(people) FROM "cities""#), 1067);
}

/// Saves `value` as the secret for `reference`, as the app's keychain would. Not an environment
/// variable: tests run in parallel, and on Linux setting one while DuckDB's C++ code reads the
/// environment on another thread can crash the process, whatever the variable is called.
fn save_secret(reference: &str, value: &str) {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    static SECRETS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
    SECRETS
        .lock()
        .unwrap()
        .insert(reference.to_string(), value.to_string());
    crate::set_secret_store(|name| SECRETS.lock().unwrap().get(name).cloned());
}

#[test]
fn secrets_sign_requests_and_stay_out_of_errors() {
    let (base, seen) = serve(|target| {
        if target.contains("key=s3cret-key") {
            (200, r#"[{"a": 1}]"#.to_string())
        } else {
            (401, "no".to_string())
        }
    });
    save_secret("dv-web-test-key", "s3cret-key");
    let mut source = web("keyed", format!("{base}/data"));
    if let SourceKind::Web {
        auth, connection, ..
    } = &mut source.kind
    {
        *auth = WebAuth::ApiKey {
            header: None,
            query: Some("key".into()),
        };
        *connection = Some("dv-web-test-key".into());
    }
    let engine = Engine::new().unwrap();
    engine.register_source(&source, Path::new("")).unwrap();
    assert_eq!(count(&engine, r#"SELECT count(*) FROM "keyed""#), 1);

    // A bearer token is a header, and a refused one is reported without the token.
    save_secret("dv-web-test-token", "tok-123");
    let mut bearer = web("bearer", format!("{base}/other"));
    if let SourceKind::Web {
        auth, connection, ..
    } = &mut bearer.kind
    {
        *auth = WebAuth::Bearer;
        *connection = Some("dv-web-test-token".into());
    }
    let err = engine.register_source(&bearer, Path::new("")).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("HTTP 401"), "{text}");
    assert!(!text.contains("tok-123"), "{text}");
    let last = seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last.target, "/other");
    assert!(
        last.headers
            .iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer tok-123")
    );
}

#[test]
fn a_missing_secret_says_what_to_ask_for() {
    let mut source = web("needs", "http://127.0.0.1:9/never".into());
    if let SourceKind::Web {
        auth, connection, ..
    } = &mut source.kind
    {
        *auth = WebAuth::Basic;
        *connection = Some("dv-web-test-unset".into());
    }
    let engine = Engine::new().unwrap();
    match engine.register_source(&source, Path::new("")).unwrap_err() {
        EngineError::MissingConnection {
            connection, secret, ..
        } => {
            assert_eq!(connection, "dv-web-test-unset");
            assert_eq!(secret, "basic");
        }
        other => panic!("expected MissingConnection, got {other:?}"),
    }
}
