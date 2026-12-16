//! Error types.
//!
//! Internally every fallible operation returns [`AppError`] (a `thiserror` enum,
//! so `?` works everywhere). At the Tauri IPC boundary it is converted into
//! [`HttpError`], which keeps the `{ error, details }` JSON shape the frontend
//! consumes.

use std::error::Error as StdError;

use serde::{Deserialize, Serialize};

/// Unified backend error type.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("invalid URL: {0}")]
    Url(#[from] url::ParseError),

    #[error("HTTP status {0}")]
    HttpStatus(u16),

    #[error("request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("cache encode error: {0}")]
    Encode(#[from] rmp_serde::encode::Error),

    #[error("cache decode error: {0}")]
    Decode(#[from] rmp_serde::decode::Error),

    #[error("not an HLS playlist (content-type: {0})")]
    NotPlaylist(String),

    #[error("maximum playlist nesting depth exceeded")]
    RecursionLimit,

    #[error("HTTP client unavailable: {0}")]
    Client(String),

    #[error("request timed out")]
    Timeout,
}

/// Serialisable error returned to the webview.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpError {
    pub error: String,
    pub details: Option<String>,
}

impl HttpError {
    /// The message on its own, for commands that only report a `String`.
    pub fn into_message(self) -> String {
        self.error
    }
}

impl From<AppError> for HttpError {
    fn from(err: AppError) -> Self {
        let details = match &err {
            AppError::Http(inner) => StdError::source(inner).map(ToString::to_string),
            AppError::Url(inner) => Some(inner.to_string()),
            AppError::Io(inner) => Some(inner.to_string()),
            AppError::Json(inner) => Some(inner.to_string()),
            AppError::Encode(inner) => Some(inner.to_string()),
            AppError::Decode(inner) => Some(inner.to_string()),
            AppError::NotPlaylist(detail) => Some(detail.clone()),
            AppError::Client(detail) => Some(detail.clone()),
            AppError::HttpStatus(_) | AppError::RecursionLimit | AppError::Timeout => None,
        };

        Self {
            error: err.to_string(),
            details,
        }
    }
}
