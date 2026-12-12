//! Generic "proxy any HTTP request" command support.
//!
//! Requests originate in the webview, so URLs, methods and headers are
//! untrusted input: they are validated while the request is built on top of the
//! shared pooled client, with a per-call deadline.

use std::collections::HashMap;
use std::time::Duration;

use log::debug;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE};
use reqwest::{Method, RequestBuilder};
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::http;

const DEFAULT_TIMEOUT_SECS: f64 = 20.0;
/// Upper bound on a single proxied request.
const MAX_TIMEOUT_SECS: f64 = 120.0;

#[derive(Debug, Serialize, Deserialize)]
pub struct HttpRequestOptions {
    pub url: String,
    pub method: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub body: Option<serde_json::Value>,
    /// Fractional seconds are accepted, so `timeout_ms / 1000` works as-is.
    pub timeout_secs: Option<f64>,
    /// Whether the answer may be stored in the URL-keyed response cache.
    ///
    /// A caller that validates the payload itself must opt out: the cache sees
    /// a `200` and cannot tell a real answer from an error envelope, and a
    /// refusal stored for ten minutes outlives the reason it happened.
    #[serde(default = "cache_by_default")]
    pub cache: bool,
}

fn cache_by_default() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
    #[serde(default)]
    pub cached: bool,
}

impl HttpResponse {
    /// A response served from the cache.
    pub fn cached(body: String) -> Self {
        Self {
            status: 200,
            headers: HashMap::new(),
            body,
            cached: true,
        }
    }
}

pub async fn http_request(options: HttpRequestOptions) -> Result<HttpResponse, AppError> {
    let HttpRequestOptions {
        url,
        method,
        headers,
        body,
        timeout_secs,
        cache: _,
    } = options;

    let method = parse_method(method.as_deref());
    let headers = build_headers(headers);
    let sends_json = is_json(&headers);

    let mut request = http::client()?
        .request(method.clone(), &url)
        .timeout(request_timeout(timeout_secs))
        .headers(headers);

    if let Some(body) = body.filter(|_| has_body(&method)) {
        request = attach_body(request, body, sends_json);
    }

    debug!("{method} {url}");
    let response = request.send().await?;
    let status = response.status().as_u16();
    let headers = collect_headers(response.headers());
    let body = response.text().await?;

    debug!("{method} {url} -> {status} ({} bytes)", body.len());

    Ok(HttpResponse {
        status,
        headers,
        body,
        cached: false,
    })
}

/// Methods that may carry a request body.
fn has_body(method: &Method) -> bool {
    [Method::POST, Method::PUT, Method::PATCH].contains(method)
}

/// Whether the caller declared a JSON payload.
fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("application/json"))
}

/// Serialises `body` as JSON when the caller declared JSON, otherwise as a raw
/// string (or the JSON text as a last resort).
fn attach_body(
    request: RequestBuilder,
    body: serde_json::Value,
    sends_json: bool,
) -> RequestBuilder {
    if sends_json {
        return request.json(&body);
    }

    match body {
        serde_json::Value::String(text) => request.body(text),
        other => request.body(other.to_string()),
    }
}

fn collect_headers(headers: &HeaderMap) -> HashMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_owned(), value.to_owned()))
        })
        .collect()
}

/// Clamps the caller-provided deadline into a sane range.
fn request_timeout(timeout_secs: Option<f64>) -> Duration {
    let seconds = timeout_secs
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .min(MAX_TIMEOUT_SECS);

    Duration::from_secs_f64(seconds)
}

fn parse_method(method: Option<&str>) -> Method {
    match method.map(str::to_ascii_uppercase).as_deref() {
        Some("POST") => Method::POST,
        Some("PUT") => Method::PUT,
        Some("DELETE") => Method::DELETE,
        Some("PATCH") => Method::PATCH,
        Some("HEAD") => Method::HEAD,
        _ => Method::GET,
    }
}

fn build_headers(headers: Option<HashMap<String, String>>) -> HeaderMap {
    let headers = headers.unwrap_or_default();
    let mut map = HeaderMap::with_capacity(headers.len() + 1);
    map.insert(
        reqwest::header::USER_AGENT,
        HeaderValue::from_static(http::APP_USER_AGENT),
    );

    for (name, value) in headers {
        // Malformed pairs are skipped rather than failing the whole request.
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(&value),
        ) {
            map.insert(name, value);
        }
    }

    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_get_and_normalises_case() {
        assert_eq!(parse_method(None), Method::GET);
        assert_eq!(parse_method(Some("post")), Method::POST);
        assert_eq!(parse_method(Some("PATCH")), Method::PATCH);
        assert_eq!(parse_method(Some("nonsense")), Method::GET);
    }

    #[test]
    fn request_timeouts_are_clamped() {
        assert_eq!(request_timeout(None), Duration::from_secs_f64(20.0));
        assert_eq!(request_timeout(Some(8.5)), Duration::from_secs_f64(8.5));
        assert_eq!(request_timeout(Some(0.0)), Duration::from_secs_f64(20.0));
        assert_eq!(request_timeout(Some(-1.0)), Duration::from_secs_f64(20.0));
        assert_eq!(
            request_timeout(Some(f64::NAN)),
            Duration::from_secs_f64(20.0)
        );
        assert_eq!(
            request_timeout(Some(9999.0)),
            Duration::from_secs_f64(120.0)
        );
    }

    #[test]
    fn only_write_methods_carry_a_body() {
        assert!(has_body(&Method::POST));
        assert!(has_body(&Method::PATCH));
        assert!(!has_body(&Method::GET));
        assert!(!has_body(&Method::DELETE));
    }

    #[test]
    fn detects_json_payloads() {
        let json = HeaderMap::from_iter([(
            CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )]);
        assert!(is_json(&json));
        assert!(!is_json(&HeaderMap::new()));
    }

    #[test]
    fn ignores_unparsable_headers() {
        let headers = build_headers(Some(HashMap::from([
            ("Accept".to_owned(), "application/json".to_owned()),
            ("bad header".to_owned(), "x".to_owned()),
        ])));

        assert!(headers.contains_key("accept"));
        assert_eq!(headers.len(), 2); // user-agent + accept
    }
}
