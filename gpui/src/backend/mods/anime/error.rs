//! Typed errors for the anime mod.
//!
//! The contract (docs/ANIME_MOD.md) asks for `{ code, message, details? }`
//! instead of the app-wide `{ error, details }` shape, so the webview can switch
//! on `code` and show a specific state (captcha, timeout, unsupported, ...).

use serde::{Deserialize, Serialize};

pub const BAD_RULE: &str = "bad_rule";
pub const HTTP: &str = "http";
pub const TIMEOUT: &str = "timeout";
pub const NO_RESULTS: &str = "no_results";
pub const CAPTCHA_REQUIRED: &str = "captcha_required";
pub const PARSE: &str = "parse";
pub const UNSUPPORTED: &str = "unsupported";
pub const WEBVIEW_REQUIRED: &str = "webview_required";
pub const IO: &str = "io";
pub const NOT_FOUND: &str = "not_found";
pub const CONFLICT: &str = "conflict";

/// A rule failure that survives the IPC boundary with its cause intact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

impl AnimeError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            details: None,
        }
    }

    #[must_use]
    pub fn with_details(mut self, details: impl Into<String>) -> Self {
        self.details = Some(details.into());
        self
    }

    pub fn bad_rule(message: impl Into<String>) -> Self {
        Self::new(BAD_RULE, message)
    }

    pub fn http(message: impl Into<String>) -> Self {
        Self::new(HTTP, message)
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(TIMEOUT, message)
    }

    pub fn no_results(message: impl Into<String>) -> Self {
        Self::new(NO_RESULTS, message)
    }

    pub fn captcha_required(message: impl Into<String>) -> Self {
        Self::new(CAPTCHA_REQUIRED, message)
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(PARSE, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(UNSUPPORTED, message)
    }

    pub fn webview_required(message: impl Into<String>) -> Self {
        Self::new(WEBVIEW_REQUIRED, message)
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new(IO, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(CONFLICT, message)
    }

    /// Maps the app-wide error enum onto the mod's codes.
    pub fn from_app(err: crate::error::AppError) -> Self {
        use crate::error::AppError;

        let details = err.to_string();
        match err {
            AppError::Timeout => Self::timeout("request timed out"),
            AppError::HttpStatus(status) => {
                Self::http(format!("HTTP status {status}")).with_details(details)
            }
            AppError::Http(_) => Self::http("request failed").with_details(details),
            AppError::Url(_) | AppError::Client(_) => {
                Self::bad_rule("invalid request URL").with_details(details)
            }
            AppError::Json(_) => Self::parse("invalid JSON").with_details(details),
            AppError::Io(_) => Self::io("storage failure").with_details(details),
            AppError::Encode(_)
            | AppError::Decode(_)
            | AppError::NotPlaylist(_)
            | AppError::RecursionLimit => Self::parse("unexpected response").with_details(details),
        }
    }
}

impl std::fmt::Display for AnimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.details {
            Some(details) => write!(f, "[{}] {} ({details})", self.code, self.message),
            None => write!(f, "[{}] {}", self.code, self.message),
        }
    }
}

impl std::error::Error for AnimeError {}

impl From<crate::error::AppError> for AnimeError {
    fn from(err: crate::error::AppError) -> Self {
        Self::from_app(err)
    }
}

impl From<serde_json::Error> for AnimeError {
    fn from(err: serde_json::Error) -> Self {
        Self::parse("invalid JSON").with_details(err.to_string())
    }
}

impl From<std::io::Error> for AnimeError {
    fn from(err: std::io::Error) -> Self {
        Self::io("storage failure").with_details(err.to_string())
    }
}

pub type AnimeResult<T> = Result<T, AnimeError>;
