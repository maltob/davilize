//! Connection secrets and Microsoft sign-ins, kept in the operating system's keychain
//! (Windows Credential Manager, macOS Keychain, the Linux kernel keyring).
//!
//! The engine looks a connection reference up in the environment first (as the CLI does),
//! then here. Microsoft sign-ins keep a refresh token here and access tokens in memory.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dv_engine::web::{self, DevicePoll, TokenError, TokenRequest};
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

const SERVICE: &str = "Davilize";

fn entry(key: &str) -> Result<keyring::Entry, ApiError> {
    keyring::Entry::new(SERVICE, key)
        .map_err(|e| ApiError::internal(format!("cannot reach the keychain: {e}")))
}

fn secret_key(connection: &str) -> String {
    format!("connection:{connection}")
}

fn account_key(connection: &str) -> String {
    format!("microsoft:{connection}")
}

/// The secret saved for a connection reference.
pub fn secret(connection: &str) -> Option<String> {
    entry(&secret_key(connection)).ok()?.get_password().ok()
}

/// Saves a connection's secret.
pub fn save_secret(connection: &str, value: &str) -> Result<(), ApiError> {
    dv_engine::connection_env_var(connection)?;
    entry(&secret_key(connection))?
        .set_password(value)
        .map_err(|e| ApiError::internal(format!("cannot save to the keychain: {e}")))?;
    remember_connection(connection);
    Ok(())
}

/// Forgets a connection's secret and its Microsoft sign-in.
pub fn forget(connection: &str) -> Result<(), ApiError> {
    for key in [secret_key(connection), account_key(connection)] {
        if let Ok(e) = entry(&key) {
            let _ = e.delete_credential();
        }
    }
    cache().remove(connection);
    let mut names = index();
    names.retain(|n| n != connection);
    write_index(&names);
    Ok(())
}

/// The keychain entry listing the names of saved connections (names only, no secrets), since
/// keychains cannot be searched the same way on every system.
const INDEX_KEY: &str = "connections";

fn index() -> Vec<String> {
    entry(INDEX_KEY)
        .ok()
        .and_then(|e| e.get_password().ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_index(names: &[String]) {
    if let (Ok(e), Ok(text)) = (entry(INDEX_KEY), serde_json::to_string(names)) {
        let _ = e.set_password(&text);
    }
}

/// Adds a connection to the list of saved ones (a secret saved before the list existed is
/// added the first time it is used).
pub fn remember_connection(connection: &str) {
    let mut names = index();
    if !names.iter().any(|n| n == connection) {
        names.push(connection.to_string());
        names.sort();
        write_index(&names);
    }
}

/// A saved database connection, for Add → Database.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SavedConnection {
    pub name: String,
    pub kind: dv_core::DbKind,
}

/// The saved connections whose secret is a database connection string.
pub fn database_connections() -> Vec<SavedConnection> {
    index()
        .into_iter()
        .filter_map(|name| {
            let kind = database_kind(&secret(&name)?)?;
            Some(SavedConnection { name, kind })
        })
        .collect()
}

/// The kind of database a connection string reaches, or `None` when it is not one (a token
/// or key for a web source).
pub fn database_kind(secret: &str) -> Option<dv_core::DbKind> {
    use dv_core::DbKind;
    let text = secret.trim();
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("mysql:") || lower.starts_with("mariadb:") {
        Some(DbKind::Mysql)
    } else if lower.starts_with("postgres:")
        || lower.starts_with("postgresql:")
        || lower.split_whitespace().any(|part| {
            ["host=", "dbname=", "port="]
                .iter()
                .any(|key| part.starts_with(key))
        })
    {
        Some(DbKind::Postgres)
    } else if [".sqlite", ".sqlite3", ".db", ".db3"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        Some(DbKind::Sqlite)
    } else {
        None
    }
}

#[cfg(test)]
mod kind_tests {
    use super::database_kind;
    use dv_core::DbKind;

    #[test]
    fn connection_strings_are_told_apart_from_tokens() {
        let cases = [
            ("mysql://root:pw@127.0.0.1:3306/shop", Some(DbKind::Mysql)),
            ("postgresql://u:p@db/sales", Some(DbKind::Postgres)),
            (
                "host=db.example.com user=me password=x dbname=sales",
                Some(DbKind::Postgres),
            ),
            ("dbname=sales", Some(DbKind::Postgres)),
            (r"C:\data\shop.sqlite", Some(DbKind::Sqlite)),
            ("/srv/app.db", Some(DbKind::Sqlite)),
            ("eyJhbGciOiJIUzI1NiJ9.e30.abc", None),
            ("user:password", None),
            ("", None),
        ];
        for (secret, kind) in cases {
            assert_eq!(database_kind(secret), kind, "{secret}");
        }
    }
}

/// A Microsoft account signed in for a connection.
#[derive(Serialize, Deserialize)]
struct Account {
    client_id: String,
    tenant: String,
    refresh_token: String,
}

type TokenCache = HashMap<String, (String, Instant)>;

fn cache() -> MutexGuard<'static, TokenCache> {
    static TOKENS: LazyLock<Mutex<TokenCache>> = LazyLock::new(Default::default);
    TOKENS.lock().unwrap_or_else(|e| e.into_inner())
}

fn remember(request: &TokenRequest, tokens: &web::Tokens) {
    if let Some(refresh_token) = &tokens.refresh_token {
        let account = Account {
            client_id: request.client_id.clone(),
            tenant: request.tenant.clone(),
            refresh_token: refresh_token.clone(),
        };
        if let (Ok(e), Ok(text)) = (
            entry(&account_key(&request.connection)),
            serde_json::to_string(&account),
        ) {
            let _ = e.set_password(&text);
        }
    }
    // Renewed a few minutes early.
    let lasts = Duration::from_secs(tokens.expires_in.saturating_sub(300).max(60));
    cache().insert(
        request.connection.clone(),
        (tokens.access_token.clone(), Instant::now() + lasts),
    );
}

/// The engine's token provider: a cached access token, or a refreshed one, or "sign in".
pub fn token(request: &TokenRequest) -> Result<String, TokenError> {
    if let Some((token, until)) = cache().get(&request.connection)
        && Instant::now() < *until
    {
        return Ok(token.clone());
    }
    let account: Account = entry(&account_key(&request.connection))
        .ok()
        .and_then(|e| e.get_password().ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or(TokenError::SignInRequired)?;
    // A sign-in for another app registration or tenant does not count.
    if account.client_id != request.client_id || account.tenant != request.tenant {
        return Err(TokenError::SignInRequired);
    }
    // An expired or revoked sign-in asks again rather than failing.
    let tokens = web::refresh_tokens(request, &account.refresh_token)
        .map_err(|_| TokenError::SignInRequired)?;
    remember(request, &tokens);
    Ok(tokens.access_token)
}

/// What the app shows while a person signs in.
#[derive(Debug, Clone, Serialize)]
pub struct SignInCode {
    pub user_code: String,
    pub verification_uri: String,
    pub message: String,
    pub expires_in: u64,
}

struct Pending {
    request: TokenRequest,
    device_code: String,
    interval: u64,
    until: Instant,
}

fn pending() -> MutexGuard<'static, HashMap<String, Pending>> {
    static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts signing in for a connection: returns the code to enter at Microsoft's page.
pub fn start_sign_in(request: TokenRequest) -> Result<SignInCode, ApiError> {
    dv_engine::connection_env_var(&request.connection)?;
    let code = web::start_device_code(&request)
        .map_err(|e| ApiError::new("source", format!("cannot start the sign-in: {e}")))?;
    pending().insert(
        request.connection.clone(),
        Pending {
            request,
            device_code: code.device_code.clone(),
            interval: code.interval,
            until: Instant::now() + Duration::from_secs(code.expires_in),
        },
    );
    Ok(SignInCode {
        user_code: code.user_code,
        verification_uri: code.verification_uri,
        message: code.message,
        expires_in: code.expires_in,
    })
}

/// Waits until the person has signed in (or the code expires, or they cancel).
pub fn finish_sign_in(connection: &str) -> Result<(), ApiError> {
    loop {
        let (request, device_code, interval, until) = {
            let list = pending();
            let Some(p) = list.get(connection) else {
                return Err(ApiError::cancelled());
            };
            (
                p.request.clone(),
                p.device_code.clone(),
                p.interval,
                p.until,
            )
        };
        if Instant::now() > until {
            pending().remove(connection);
            return Err(ApiError::new(
                "source",
                "The code expired. Start the sign-in again.",
            ));
        }
        std::thread::sleep(Duration::from_secs(interval.max(1)));
        match web::poll_device_code(&request, &device_code) {
            Ok(DevicePoll::Pending) => {}
            Ok(DevicePoll::SlowDown) => {
                if let Some(p) = pending().get_mut(connection) {
                    p.interval += 5;
                }
            }
            Ok(DevicePoll::Done(tokens)) => {
                pending().remove(connection);
                remember(&request, &tokens);
                return Ok(());
            }
            Err(e) => {
                pending().remove(connection);
                return Err(ApiError::new("source", format!("The sign-in failed: {e}")));
            }
        }
    }
}

/// Stops waiting for a sign-in.
pub fn cancel_sign_in(connection: &str) {
    pending().remove(connection);
}
