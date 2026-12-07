//! Web sources: a URL that returns JSON or CSV, optionally signed in and paged.
//!
//! This module holds the parts every platform shares: where a page's rows are, and which
//! URL comes next. Fetching is done by the engine (desktop, CLI) or the page (web), so
//! neither needs to agree on anything but these functions.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a web source's URL returns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebFormat {
    #[default]
    Json,
    Csv,
}

/// How a web source signs in. The secret itself never lives in the report: it comes from
/// the environment variable `DAVILIZE_CONN_<connection>` or the desktop app's keychain.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WebAuth {
    /// No sign-in.
    #[default]
    Anonymous,
    /// A user name and password (`user:password` as the secret), sent as HTTP Basic.
    Basic,
    /// A token sent as `Authorization: Bearer <token>`.
    Bearer,
    /// A key sent in a header (`header`, e.g. `X-API-Key`) or a URL parameter (`query`).
    ApiKey {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
    },
    /// A Microsoft account (Entra ID), for Microsoft Graph and other Microsoft APIs. The app
    /// signs in in a browser with a code; the CLI uses `client_id` with a client secret.
    Microsoft {
        /// The app registration's client (application) ID.
        client_id: String,
        /// A tenant ID or domain; `organizations` (the default) for any work account.
        #[serde(default = "default_tenant")]
        tenant: String,
        /// Permissions asked for, space separated. Defaults to Microsoft Graph's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
    },
}

fn default_tenant() -> String {
    "organizations".to_string()
}

impl WebAuth {
    /// Whether this sign-in needs a secret (or, for Microsoft, a signed-in account).
    pub fn needs_secret(&self) -> bool {
        !matches!(self, WebAuth::Anonymous)
    }
}

/// The scope asked for when a Microsoft sign-in names none: Microsoft Graph.
pub const GRAPH_SCOPE: &str = "https://graph.microsoft.com/.default";

/// How a web source's pages follow each other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Paging {
    /// Each JSON page holds the next page's URL at `path` (dot separated, e.g.
    /// `@odata.nextLink` for Microsoft Graph, `links.next`). Stops when it is missing.
    NextLink { path: String },
    /// A page number in the URL parameter `param`, from `start` (default 1). Stops at a page
    /// with no rows.
    Page {
        param: String,
        #[serde(default = "one")]
        start: u64,
    },
    /// A row offset in the URL parameter `param`, from 0, `size` rows at a time (the page
    /// size, also sent as `size_param` when given). Stops at a short page.
    Offset {
        param: String,
        size: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size_param: Option<String>,
    },
}

fn one() -> u64 {
    1
}

/// The most pages read from a source unless it says otherwise.
pub const DEFAULT_MAX_PAGES: u32 = 100;

/// The rows of one JSON page. `rows` is a dot-separated path to the array of rows (`data`,
/// `result.items`); without one, the page itself when it is an array, else its first
/// array field named `value`, `data`, `items`, `results`, `records` or `rows`, else the page
/// as one row.
pub fn page_rows(page: &Value, rows: Option<&str>) -> Result<Vec<Value>, String> {
    if let Some(path) = rows.filter(|p| !p.trim().is_empty()) {
        return match lookup(page, path) {
            Some(Value::Array(items)) => Ok(items.clone()),
            Some(Value::Null) | None => Err(format!("the response has nothing at '{path}'")),
            Some(other) => Ok(vec![other.clone()]),
        };
    }
    match page {
        Value::Array(items) => Ok(items.clone()),
        Value::Object(map) => {
            for key in ["value", "data", "items", "results", "records", "rows"] {
                if let Some(Value::Array(items)) = map.get(key) {
                    return Ok(items.clone());
                }
            }
            Ok(vec![page.clone()])
        }
        _ => Err("the response is not a JSON object or array".to_string()),
    }
}

/// The value at a dot-separated `path`. A key that itself contains dots (`@odata.nextLink`)
/// is found whole before the path is split.
pub fn lookup<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    if let Some(found) = value.get(path) {
        return Some(found);
    }
    // The longest key that matches first: "a.b.c" tries "a.b" then "a".
    let parts: Vec<&str> = path.split('.').collect();
    for take in (1..parts.len()).rev() {
        let key = parts[..take].join(".");
        if let Some(inner) = value.get(&key) {
            let remaining = parts[take..].join(".");
            if let Some(found) = lookup(inner, &remaining) {
                return Some(found);
            }
        }
    }
    None
}

/// The URL of the page after the one just read, or `None` when there is no next page.
///
/// * `first`: the source's URL (page one);
/// * `page`: the JSON of the page just read (`Value::Null` for CSV);
/// * `rows`: how many rows it had;
/// * `index`: its number, from 0.
pub fn next_url(
    first: &str,
    paging: &Paging,
    page: &Value,
    rows: usize,
    index: u64,
) -> Option<String> {
    match paging {
        Paging::NextLink { path } => match lookup(page, path) {
            Some(Value::String(next)) if !next.trim().is_empty() => Some(absolute(first, next)),
            _ => None,
        },
        Paging::Page { param, start } => {
            (rows > 0).then(|| set_param(first, param, &(start + index + 1).to_string()))
        }
        Paging::Offset {
            param,
            size,
            size_param,
        } => {
            if (rows as u64) < *size || *size == 0 {
                return None;
            }
            let url = set_param(first, param, &((index + 1) * size).to_string());
            Some(match size_param {
                Some(name) => set_param(&url, name, &size.to_string()),
                None => url,
            })
        }
    }
}

/// The URL of the first page: `url` with the paging parameters of page one.
pub fn first_url(url: &str, paging: Option<&Paging>) -> String {
    match paging {
        Some(Paging::Page { param, start }) => set_param(url, param, &start.to_string()),
        Some(Paging::Offset {
            param,
            size,
            size_param,
        }) => {
            let url = set_param(url, param, "0");
            match size_param {
                Some(name) => set_param(&url, name, &size.to_string()),
                None => url,
            }
        }
        _ => url.to_string(),
    }
}

/// A next link relative to the first URL (`/items?page=2`) made absolute.
fn absolute(base: &str, link: &str) -> String {
    if link.contains("://") {
        return link.to_string();
    }
    let origin_end = base
        .find("://")
        .map(|i| i + 3)
        .and_then(|start| base[start..].find('/').map(|i| start + i))
        .unwrap_or(base.len());
    if link.starts_with('/') {
        format!("{}{link}", &base[..origin_end])
    } else {
        let dir_end = base[..base.find('?').unwrap_or(base.len())]
            .rfind('/')
            .filter(|&i| i >= origin_end)
            .map_or(base.len(), |i| i + 1);
        if dir_end == base.len() {
            format!("{}/{link}", &base[..origin_end])
        } else {
            format!("{}{link}", &base[..dir_end])
        }
    }
}

/// `url` with the query parameter `name` set to `value` (replaced if present).
pub fn set_param(url: &str, name: &str, value: &str) -> String {
    let (base, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let (path, query) = match base.split_once('?') {
        Some((p, q)) => (p, q),
        None => (base, ""),
    };
    let encoded = encode(value);
    let mut pairs: Vec<String> = query
        .split('&')
        .filter(|p| !p.is_empty())
        .filter(|p| p.split('=').next() != Some(name))
        .map(str::to_string)
        .collect();
    pairs.push(format!("{name}={encoded}"));
    let mut out = format!("{path}?{}", pairs.join("&"));
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Percent-encodes a query value.
fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Checks a web source's settings: an http(s) URL with no credentials in it, and paging
/// that makes sense for its format.
pub fn check_source(
    name: &str,
    url: &str,
    format: WebFormat,
    paging: Option<&Paging>,
) -> Result<(), String> {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(format!(
            "web source '{name}' needs an http:// or https:// URL"
        ));
    }
    let authority = lower
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .unwrap_or_default();
    if authority.contains('@') {
        return Err(format!(
            "web source '{name}' has a user or password in its URL; set auth instead, so the secret stays out of the report"
        ));
    }
    if format == WebFormat::Csv && matches!(paging, Some(Paging::NextLink { .. })) {
        return Err(format!(
            "web source '{name}' reads CSV, which has no next link; page by number or offset instead"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rows_are_found_by_path_or_by_common_names() {
        let graph = json!({ "@odata.context": "x", "value": [{ "a": 1 }, { "a": 2 }] });
        assert_eq!(page_rows(&graph, None).unwrap().len(), 2);
        let nested = json!({ "result": { "items": [1, 2, 3] } });
        assert_eq!(page_rows(&nested, Some("result.items")).unwrap().len(), 3);
        assert_eq!(page_rows(&json!([1]), None).unwrap().len(), 1);
        assert_eq!(
            page_rows(&json!({ "a": 1 }), None).unwrap(),
            [json!({ "a": 1 })]
        );
        assert!(page_rows(&nested, Some("missing")).is_err());
    }

    #[test]
    fn keys_with_dots_are_found_whole() {
        let page = json!({ "@odata.nextLink": "https://g/next", "links": { "next": "/p2" } });
        assert_eq!(
            lookup(&page, "@odata.nextLink"),
            Some(&json!("https://g/next"))
        );
        assert_eq!(lookup(&page, "links.next"), Some(&json!("/p2")));
    }

    #[test]
    fn next_links_are_followed_and_made_absolute() {
        let paging = Paging::NextLink {
            path: "links.next".into(),
        };
        let first = "https://api.example.com/v1/items?limit=2";
        let page = json!({ "links": { "next": "/v1/items?cursor=abc" } });
        assert_eq!(
            next_url(first, &paging, &page, 2, 0).as_deref(),
            Some("https://api.example.com/v1/items?cursor=abc")
        );
        assert_eq!(next_url(first, &paging, &json!({}), 2, 0), None);
        let graph = Paging::NextLink {
            path: "@odata.nextLink".into(),
        };
        let page =
            json!({ "@odata.nextLink": "https://graph.microsoft.com/v1.0/users?$skiptoken=x" });
        assert_eq!(
            next_url(first, &graph, &page, 1, 0).as_deref(),
            Some("https://graph.microsoft.com/v1.0/users?$skiptoken=x")
        );
    }

    #[test]
    fn page_numbers_and_offsets_stop_at_the_end() {
        let paging = Paging::Page {
            param: "page".into(),
            start: 1,
        };
        let url = "https://x/items?q=a%20b";
        assert_eq!(
            first_url(url, Some(&paging)),
            "https://x/items?q=a%20b&page=1"
        );
        assert_eq!(
            next_url(url, &paging, &Value::Null, 10, 0).as_deref(),
            Some("https://x/items?q=a%20b&page=2")
        );
        assert_eq!(next_url(url, &paging, &Value::Null, 0, 4), None);

        let offset = Paging::Offset {
            param: "offset".into(),
            size: 50,
            size_param: Some("limit".into()),
        };
        assert_eq!(
            first_url("https://x/i", Some(&offset)),
            "https://x/i?offset=0&limit=50"
        );
        assert_eq!(
            next_url("https://x/i", &offset, &Value::Null, 50, 1).as_deref(),
            Some("https://x/i?offset=100&limit=50")
        );
        assert_eq!(next_url("https://x/i", &offset, &Value::Null, 12, 2), None);
    }

    #[test]
    fn params_are_replaced_not_repeated() {
        assert_eq!(
            set_param("https://x/a?page=1&b=2", "page", "3"),
            "https://x/a?b=2&page=3"
        );
        assert_eq!(
            set_param("https://x/a#top", "k", "a b"),
            "https://x/a?k=a%20b#top"
        );
    }

    #[test]
    fn urls_with_credentials_are_refused() {
        assert!(check_source("s", "https://user:pw@x.com/a", WebFormat::Json, None).is_err());
        assert!(check_source("s", "ftp://x.com/a", WebFormat::Json, None).is_err());
        assert!(check_source("s", "https://x.com/a?email=a@b.c", WebFormat::Json, None).is_ok());
    }

    #[test]
    fn auth_reads_from_json() {
        let auth: WebAuth =
            serde_json::from_value(json!({ "type": "microsoft", "client_id": "abc" })).unwrap();
        assert_eq!(
            auth,
            WebAuth::Microsoft {
                client_id: "abc".into(),
                tenant: "organizations".into(),
                scope: None
            }
        );
        let key: WebAuth =
            serde_json::from_value(json!({ "type": "api_key", "header": "X-Key" })).unwrap();
        assert!(key.needs_secret());
    }
}
