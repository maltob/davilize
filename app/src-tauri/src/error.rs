//! Error type returned to the frontend. Every failure becomes `{ kind, message }`.

use dv_core::CoreError;
use dv_engine::EngineError;
use dv_render::RenderError;
use serde::Serialize;

/// A user-facing error. `kind` lets the UI pick a wording or an icon.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApiError {
    /// One of: `cancelled`, `invalid`, `query`, `source`, `io`, `output`, `internal`, and
    /// `credentials` (a connection has no secret yet) or `sign_in` (a Microsoft account is
    /// needed), which name the `connection` to ask for.
    pub kind: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    /// For `credentials`: what to ask for (`database`, `basic`, `bearer`, `api_key`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<&'static str>,
    /// For `sign_in`: the app registration and tenant to sign in to, and the scope.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<Box<SignInRequest>>,
}

/// What a Microsoft sign-in is for, as the app needs it to start one.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SignInRequest {
    pub client_id: String,
    pub tenant: String,
    pub scope: String,
}

impl ApiError {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            connection: None,
            secret: None,
            sign_in: None,
        }
    }

    /// A connection with no secret: the app asks for one and keeps it in the keychain.
    pub fn credentials(connection: &str, secret: &'static str, message: impl Into<String>) -> Self {
        Self {
            connection: Some(connection.to_string()),
            secret: Some(secret),
            ..Self::new("credentials", message)
        }
    }

    /// A Microsoft account to sign in.
    pub fn sign_in(request: &dv_engine::web::TokenRequest, message: impl Into<String>) -> Self {
        Self {
            connection: Some(request.connection.clone()),
            sign_in: Some(Box::new(SignInRequest {
                client_id: request.client_id.clone(),
                tenant: request.tenant.clone(),
                scope: request.scope.clone(),
            })),
            ..Self::new("sign_in", message)
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid", message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }

    pub fn cancelled() -> Self {
        Self::new("cancelled", "The query was cancelled.")
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// DuckDB reports an interrupted query with an `INTERRUPT` error.
fn is_interrupt(err: &duckdb::Error) -> bool {
    err.to_string().contains("INTERRUPT")
}

impl From<EngineError> for ApiError {
    fn from(err: EngineError) -> Self {
        let kind = match &err {
            EngineError::Duckdb(inner) if is_interrupt(inner) => return ApiError::cancelled(),
            EngineError::Duckdb(_) => "query",
            EngineError::InvalidSpec(_) | EngineError::Unsupported(_) => "invalid",
            EngineError::MissingConnection {
                connection, secret, ..
            } => {
                return ApiError::credentials(connection, secret, err.to_string());
            }
            EngineError::SignInRequired { request, .. } => {
                return ApiError::sign_in(request, err.to_string());
            }
            EngineError::Web { .. }
            | EngineError::Attach { .. }
            | EngineError::Extension { .. } => "source",
            EngineError::Io { .. } => "io",
        };
        ApiError::new(kind, err.to_string())
    }
}

impl From<CoreError> for ApiError {
    fn from(err: CoreError) -> Self {
        let kind = match &err {
            CoreError::Io { .. } => "io",
            CoreError::Json(_) | CoreError::UnsupportedVersion { .. } | CoreError::Invalid(_) => {
                "invalid"
            }
        };
        ApiError::new(kind, err.to_string())
    }
}

impl From<RenderError> for ApiError {
    fn from(err: RenderError) -> Self {
        let kind = match &err {
            RenderError::Output(_) => "output",
            _ => "invalid",
        };
        ApiError::new(kind, err.to_string())
    }
}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        ApiError::new("io", err.to_string())
    }
}
