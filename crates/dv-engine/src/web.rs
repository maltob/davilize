//! Web sources: fetching a URL's JSON or CSV pages (see [`dv_core::web`]) and signing in.
//!
//! Secrets come from [`crate::resolve_connection`]: the environment, then the store the
//! desktop app installs (its keychain). A Microsoft sign-in asks the token provider the app
//! installs; without one (the CLI) it uses the client-credentials flow with a client secret.

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

use dv_core::web::{self, GRAPH_SCOPE, Paging, WebAuth, WebFormat};
use serde_json::Value;

use crate::EngineError;
use crate::database::{redact, resolve_connection};

/// The largest response read from one page.
const MAX_PAGE_BYTES: u64 = 200 * 1024 * 1024;

/// What a Microsoft sign-in is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenRequest {
    /// The connection reference the account is kept under.
    pub connection: String,
    pub client_id: String,
    pub tenant: String,
    pub scope: String,
}

/// Why a token could not be had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// Nobody is signed in for this connection: the app should ask.
    SignInRequired,
    Failed(String),
}

type TokenProvider = dyn Fn(&TokenRequest) -> Result<String, TokenError> + Send + Sync;

static TOKEN_PROVIDER: OnceLock<Box<TokenProvider>> = OnceLock::new();

/// Installs the function that gets Microsoft access tokens (the desktop app's signed-in
/// accounts). Only the first call has an effect.
pub fn set_token_provider(
    provider: impl Fn(&TokenRequest) -> Result<String, TokenError> + Send + Sync + 'static,
) {
    let _ = TOKEN_PROVIDER.set(Box::new(provider));
}

/// A web source's settings, borrowed from the report.
pub struct WebSource<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub format: WebFormat,
    pub rows: Option<&'a str>,
    pub auth: &'a WebAuth,
    pub connection: &'a str,
    pub paging: Option<&'a Paging>,
    pub max_pages: u32,
}

/// The rows of a web source.
pub enum Fetched {
    /// JSON rows, one object (or value) each.
    Json(Vec<Value>),
    /// CSV text: the pages joined, with one header row.
    Csv(String),
}

/// How a request is signed.
enum Signing {
    None,
    Header(String, String),
    Query(String, String),
}

/// Reads every page of a web source.
pub fn fetch(source: &WebSource<'_>) -> Result<Fetched, EngineError> {
    let (signing, secret) = signing(source)?;
    let fail = |reason: String| EngineError::Web {
        source_name: source.name.to_string(),
        reason: redact(&reason, &secret),
    };
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(120))
        .user_agent(concat!("Davilize/", env!("CARGO_PKG_VERSION")))
        .build();
    let mut url = web::first_url(source.url, source.paging);
    let mut json_rows = Vec::new();
    let mut csv = String::new();
    for index in 0..u64::from(source.max_pages.max(1)) {
        let body = get(&agent, &url, &signing, source.format).map_err(&fail)?;
        let (page, count) = match source.format {
            WebFormat::Json => {
                let page: Value = serde_json::from_str(&body)
                    .map_err(|e| fail(format!("the response is not JSON: {e}")))?;
                let rows = web::page_rows(&page, source.rows).map_err(&fail)?;
                let count = rows.len();
                json_rows.extend(rows);
                (page, count)
            }
            WebFormat::Csv => {
                let mut lines = body.lines();
                let header = lines.next().unwrap_or_default();
                if csv.is_empty() {
                    csv.push_str(header);
                    csv.push('\n');
                }
                let mut count = 0;
                for line in lines.filter(|l| !l.trim().is_empty()) {
                    csv.push_str(line);
                    csv.push('\n');
                    count += 1;
                }
                (Value::Null, count)
            }
        };
        match source
            .paging
            .and_then(|p| web::next_url(source.url, p, &page, count, index))
        {
            Some(next) if next != url => url = next,
            _ => break,
        }
    }
    Ok(match source.format {
        WebFormat::Json => Fetched::Json(json_rows),
        WebFormat::Csv => Fetched::Csv(csv),
    })
}

/// GETs one page as text.
fn get(
    agent: &ureq::Agent,
    url: &str,
    signing: &Signing,
    format: WebFormat,
) -> Result<String, String> {
    let target = match signing {
        Signing::Query(name, value) => web::set_param(url, name, value),
        _ => url.to_string(),
    };
    let accept = match format {
        WebFormat::Json => "application/json",
        WebFormat::Csv => "text/csv, text/plain;q=0.9, */*;q=0.5",
    };
    let mut request = agent.get(&target).set("Accept", accept);
    if let Signing::Header(name, value) = signing {
        request = request.set(name, value);
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(ureq::Error::Status(code, response)) => {
            let detail = response.into_string().unwrap_or_default();
            let detail: String = detail.chars().take(300).collect();
            let hint = match code {
                401 | 403 => " (check the sign-in for this source)",
                404 => " (check the URL)",
                429 => " (too many requests: try again later)",
                _ => "",
            };
            let detail = detail.trim();
            return Err(if detail.is_empty() {
                format!("HTTP {code}{hint}")
            } else {
                format!("HTTP {code}{hint}: {detail}")
            });
        }
        Err(e) => return Err(e.to_string()),
    };
    let mut body = String::new();
    response
        .into_reader()
        .take(MAX_PAGE_BYTES)
        .read_to_string(&mut body)
        .map_err(|e| format!("cannot read the response: {e}"))?;
    Ok(body)
}

/// How to sign the source's requests, and the secret to keep out of error messages.
fn signing(source: &WebSource<'_>) -> Result<(Signing, String), EngineError> {
    let kind = match source.auth {
        WebAuth::Anonymous => "",
        WebAuth::Basic => "basic",
        WebAuth::Bearer => "bearer",
        WebAuth::ApiKey { .. } => "api_key",
        WebAuth::Microsoft { .. } => "microsoft",
    };
    let secret = || {
        resolve_connection(source.connection).map_err(|e| match e {
            EngineError::MissingConnection {
                connection,
                env_var,
                ..
            } => EngineError::MissingConnection {
                connection,
                env_var,
                secret: kind,
            },
            other => other,
        })
    };
    Ok(match source.auth {
        WebAuth::Anonymous => (Signing::None, String::new()),
        WebAuth::Basic => {
            let secret = secret()?;
            let header = format!("Basic {}", base64(secret.as_bytes()));
            (Signing::Header("Authorization".into(), header), secret)
        }
        WebAuth::Bearer => {
            let secret = secret()?;
            (
                Signing::Header("Authorization".into(), format!("Bearer {secret}")),
                secret,
            )
        }
        WebAuth::ApiKey { header, query } => {
            let secret = secret()?;
            match (header, query) {
                (_, Some(name)) => (Signing::Query(name.clone(), secret.clone()), secret),
                (Some(name), None) => (Signing::Header(name.clone(), secret.clone()), secret),
                (None, None) => (Signing::Header("X-API-Key".into(), secret.clone()), secret),
            }
        }
        WebAuth::Microsoft {
            client_id,
            tenant,
            scope,
        } => {
            let request = TokenRequest {
                connection: source.connection.to_string(),
                client_id: client_id.clone(),
                tenant: tenant.clone(),
                scope: scope.clone().unwrap_or_else(|| GRAPH_SCOPE.to_string()),
            };
            let token = microsoft_token(source.name, &request)?;
            (
                Signing::Header("Authorization".into(), format!("Bearer {token}")),
                token,
            )
        }
    })
}

/// An access token for a Microsoft sign-in.
fn microsoft_token(source_name: &str, request: &TokenRequest) -> Result<String, EngineError> {
    if let Some(provider) = TOKEN_PROVIDER.get() {
        return provider(request).map_err(|e| match e {
            TokenError::SignInRequired => EngineError::SignInRequired {
                source_name: source_name.to_string(),
                request: Box::new(request.clone()),
            },
            TokenError::Failed(reason) => EngineError::Web {
                source_name: source_name.to_string(),
                reason,
            },
        });
    }
    // The CLI and schedules: an app registration's client secret, no person signed in.
    let secret = resolve_connection(&request.connection).map_err(|e| match e {
        EngineError::MissingConnection {
            connection,
            env_var,
            ..
        } => EngineError::MissingConnection {
            connection,
            env_var,
            secret: "microsoft",
        },
        other => other,
    })?;
    client_credentials_token(request, &secret).map_err(|reason| EngineError::Web {
        source_name: source_name.to_string(),
        reason: redact(&reason, &secret),
    })
}

/// The Microsoft identity platform's token endpoint for a tenant.
pub fn token_endpoint(tenant: &str) -> String {
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token")
}

/// Gets a token with the client-credentials flow (app-only permissions).
fn client_credentials_token(request: &TokenRequest, secret: &str) -> Result<String, String> {
    if request.tenant == "organizations" || request.tenant == "common" {
        return Err(
            "signing in without a person (the command line) needs the tenant ID or domain in the source's auth, not 'organizations'"
                .into(),
        );
    }
    let body = form_json(
        &token_endpoint(&request.tenant),
        &[
            ("client_id", request.client_id.as_str()),
            ("client_secret", secret),
            ("scope", request.scope.as_str()),
            ("grant_type", "client_credentials"),
        ],
    )?;
    tokens_of(&body)
        .map(|t| t.access_token)
        .ok_or_else(|| error_text(&body))
}

/// A device-code sign-in in progress: the person opens `verification_uri` and enters
/// `user_code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    /// Microsoft's own instruction, in the person's language.
    pub message: String,
    /// Seconds between polls.
    pub interval: u64,
    /// Seconds until the code expires.
    pub expires_in: u64,
}

/// Tokens from a sign-in or a refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Seconds the access token lasts.
    pub expires_in: u64,
}

/// Where a device-code sign-in stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    /// Not signed in yet: poll again after the interval.
    Pending,
    /// Polled too often: wait longer.
    SlowDown,
    Done(Tokens),
}

/// The scopes asked for when a person signs in: the source's, plus `offline_access` so the
/// sign-in lasts (a refresh token).
fn delegated_scope(request: &TokenRequest) -> String {
    format!("{} offline_access", request.scope)
}

fn form_json(url: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    match ureq::post(url).send_form(form) {
        Ok(r) => r.into_json().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(_, r)) => r.into_json().map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

fn error_text(body: &Value) -> String {
    body["error_description"]
        .as_str()
        .or_else(|| body["error"].as_str())
        .unwrap_or("the sign-in service did not answer as expected")
        .lines()
        .next()
        .unwrap_or_default()
        .to_string()
}

fn tokens_of(body: &Value) -> Option<Tokens> {
    Some(Tokens {
        access_token: body["access_token"].as_str()?.to_string(),
        refresh_token: body["refresh_token"].as_str().map(str::to_string),
        expires_in: body["expires_in"].as_u64().unwrap_or(3600),
    })
}

/// Starts a device-code sign-in.
pub fn start_device_code(request: &TokenRequest) -> Result<DeviceCode, String> {
    let url = format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/devicecode",
        request.tenant
    );
    let scope = delegated_scope(request);
    let body = form_json(
        &url,
        &[
            ("client_id", request.client_id.as_str()),
            ("scope", scope.as_str()),
        ],
    )?;
    let text = |key: &str| body[key].as_str().map(str::to_string);
    match (
        text("device_code"),
        text("user_code"),
        text("verification_uri"),
    ) {
        (Some(device_code), Some(user_code), Some(verification_uri)) => Ok(DeviceCode {
            message: text("message").unwrap_or_else(|| {
                format!("Open {verification_uri} and enter the code {user_code}.")
            }),
            device_code,
            user_code,
            verification_uri,
            interval: body["interval"].as_u64().unwrap_or(5),
            expires_in: body["expires_in"].as_u64().unwrap_or(900),
        }),
        _ => Err(error_text(&body)),
    }
}

/// Asks whether a device-code sign-in has finished.
pub fn poll_device_code(request: &TokenRequest, device_code: &str) -> Result<DevicePoll, String> {
    let body = form_json(
        &token_endpoint(&request.tenant),
        &[
            ("client_id", request.client_id.as_str()),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    )?;
    if let Some(tokens) = tokens_of(&body) {
        return Ok(DevicePoll::Done(tokens));
    }
    match body["error"].as_str() {
        Some("authorization_pending") => Ok(DevicePoll::Pending),
        Some("slow_down") => Ok(DevicePoll::SlowDown),
        Some("expired_token") => Err("the code expired before you signed in; try again".into()),
        Some("authorization_declined") => Err("the sign-in was declined".into()),
        _ => Err(error_text(&body)),
    }
}

/// Swaps a refresh token for a new access token (and usually a new refresh token).
pub fn refresh_tokens(request: &TokenRequest, refresh_token: &str) -> Result<Tokens, String> {
    let scope = delegated_scope(request);
    let body = form_json(
        &token_endpoint(&request.tenant),
        &[
            ("client_id", request.client_id.as_str()),
            ("refresh_token", refresh_token),
            ("scope", scope.as_str()),
            ("grant_type", "refresh_token"),
        ],
    )?;
    tokens_of(&body).ok_or_else(|| error_text(&body))
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The bytes at `url` (a plain GET, no sign-in). Used to fetch the engine files an offline
/// interactive report carries from the Davilize site.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(120))
        .build();
    let response = agent
        .get(url)
        .call()
        .map_err(|e| format!("cannot download {url}: {e}"))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(response.into_reader(), 200 << 20),
        &mut bytes,
    )
    .map_err(|e| format!("cannot download {url}: {e}"))?;
    Ok(bytes)
}

/// The engine files for an offline interactive report, from the Davilize site at `site`.
pub fn download_assets(site: &str, paths: &[&str]) -> Result<Vec<Vec<u8>>, String> {
    paths
        .iter()
        .map(|p| download(&format!("{site}{p}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
    }
}
