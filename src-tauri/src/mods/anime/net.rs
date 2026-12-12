//! Rule-aware HTTP.
//!
//! Requests go through the app's pooled client ([`crate::http::client`]) so
//! connections are reused, but headers are the rule's: `userAgent` (empty means
//! the app browser UA) and a referer derived from `baseURL`. Bodies support the
//! three shapes a Kazumi API rule can ask for: no body, form, JSON.

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue, CONTENT_TYPE, REFERER, USER_AGENT};
use serde_json::{Map, Value};
use url::Url;

use super::error::{AnimeError, AnimeResult};
use super::html::decode_body;
use super::schema::{ApiRequestConfig, KazumiRule};
use super::template::{self, value_to_string};

/// A single request never outlives this; the per-rule search budget (20 s) is
/// enforced one level up.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, PartialEq)]
pub enum RequestBody {
    None,
    Form(Vec<(String, String)>),
    Json(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedRequest {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub query: Vec<(String, String)>,
    pub body: RequestBody,
    /// Overrides the referer derived from `baseURL` (playback pages use the
    /// rule's `referer` field, search/chapter requests use `baseURL`).
    pub referer: Option<String>,
}

impl PreparedRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: "GET".to_owned(),
            url: url.into(),
            headers: BTreeMap::new(),
            query: Vec::new(),
            body: RequestBody::None,
            referer: None,
        }
    }

    pub fn post_form(url: impl Into<String>, form: Vec<(String, String)>) -> Self {
        Self {
            method: "POST".to_owned(),
            url: url.into(),
            headers: BTreeMap::new(),
            query: Vec::new(),
            body: RequestBody::Form(form),
            referer: None,
        }
    }
}

/// A fetched page plus what the server said about it.
#[derive(Debug, Clone)]
pub struct FetchedPage {
    /// Decoded text (charset handled by [`decode_body`]).
    pub text: String,
    pub content_type: String,
    pub status: u16,
    pub final_url: String,
}

/// Builds the referer a rule's own requests carry: `baseURL` when the rule has
/// one, else the directory of the URL being fetched.
pub fn rule_referer(rule: &KazumiRule, fallback_url: &str) -> Option<String> {
    let base = rule.base_url.trim();
    if !base.is_empty() {
        return Some(base.to_owned());
    }
    crate::http::base_url(fallback_url)
        .ok()
        .map(|url| url.to_string())
}

/// Headers the player must use for segments/playlists (`buildHttpHeaders`).
pub fn media_headers(rule: &KazumiRule, page_url: &str) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    headers.insert(
        "user-agent".to_owned(),
        rule.effective_user_agent().to_owned(),
    );
    let referer = rule.effective_referer();
    if !referer.is_empty() {
        headers.insert("referer".to_owned(), referer.to_owned());
    } else if let Some(derived) = rule_referer(rule, page_url) {
        headers.insert("referer".to_owned(), derived);
    }
    headers
}

/// Fetches an episode/detail page with the rule's UA and referer.
///
/// A rule that sets `referer` (the playback referer) gets it; otherwise the
/// request falls back to `baseURL` like every other rule request.
pub async fn fetch_page(rule: &KazumiRule, url: &str) -> AnimeResult<FetchedPage> {
    let mut request = PreparedRequest::get(url);
    let playback_referer = rule.effective_referer();
    if !playback_referer.is_empty() {
        request.referer = Some(playback_referer.to_owned());
    }
    execute(rule, &request).await
}

/// Executes `request` with the rule's headers.
pub async fn execute(rule: &KazumiRule, request: &PreparedRequest) -> AnimeResult<FetchedPage> {
    let parsed = Url::parse(request.url.trim()).map_err(|err| {
        AnimeError::bad_rule(format!("invalid URL: {}", request.url)).with_details(err.to_string())
    })?;
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(AnimeError::bad_rule(format!(
            "invalid URL (no host): {}",
            request.url
        )));
    }

    let client = crate::http::client().map_err(AnimeError::from_app)?;
    let mut builder = if request.method.eq_ignore_ascii_case("POST") {
        client.post(parsed.clone())
    } else {
        client.get(parsed.clone())
    };

    builder = builder.timeout(REQUEST_TIMEOUT);
    builder = builder.header(USER_AGENT, rule.effective_user_agent());
    let referer = request
        .referer
        .clone()
        .or_else(|| rule_referer(rule, &request.url));
    if let Some(referer) = referer {
        if let Ok(value) = HeaderValue::from_str(&referer) {
            builder = builder.header(REFERER, value);
        }
    }

    for (name, value) in &request.headers {
        let name = name.to_ascii_lowercase();
        if name == "user-agent" || name == "referer" || name == "content-length" || name == "host" {
            // Owned by the transport, not by the rule.
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            builder = builder.header(name, value);
        }
    }

    if !request.query.is_empty() {
        builder = builder.query(&request.query);
    }

    match &request.body {
        RequestBody::Form(fields) => {
            if !request
                .headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case("content-type"))
            {
                builder = builder.header(CONTENT_TYPE, "application/x-www-form-urlencoded");
            }
            builder = builder.form(fields);
        }
        RequestBody::Json(value) => {
            if !request
                .headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case("content-type"))
            {
                builder = builder.header(CONTENT_TYPE, "application/json");
            }
            builder = builder.json(value);
        }
        RequestBody::None => {}
    }

    let response = builder.send().await.map_err(map_request_error)?;
    let status = response.status();
    let final_url = response.url().to_string();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();

    let bytes = response.bytes().await.map_err(map_request_error)?;

    if !status.is_success() {
        let preview = decode_body(&bytes[..bytes.len().min(512)], Some(&content_type));
        return Err(
            AnimeError::http(format!("HTTP {} from {}", status.as_u16(), request.url))
                .with_details(preview.trim().to_owned()),
        );
    }

    Ok(FetchedPage {
        text: decode_body(&bytes, Some(&content_type)),
        content_type,
        status: status.as_u16(),
        final_url,
    })
}

fn map_request_error(err: reqwest::Error) -> AnimeError {
    if err.is_timeout() {
        return AnimeError::timeout("request timed out").with_details(err.to_string());
    }
    if err.is_body() || err.is_decode() {
        return AnimeError::parse("could not read response").with_details(err.to_string());
    }
    AnimeError::http("request failed").with_details(err.to_string())
}

/// Renders an `ApiRequestConfig` into a concrete request (Kazumi
/// `ApiRuleStrategy.prepareRequest`).
pub fn prepare_api_request(
    config: &ApiRequestConfig,
    variables: &Map<String, Value>,
) -> AnimeResult<PreparedRequest> {
    let method = config.method.trim().to_uppercase();
    if method != "GET" && method != "POST" {
        return Err(AnimeError::bad_rule(format!(
            "only GET/POST are supported, got {method}"
        )));
    }
    if config.url.trim().is_empty() {
        return Err(AnimeError::bad_rule("API request URL is required"));
    }

    let url = template::render(config.url.trim(), variables, true)?;
    let parsed = Url::parse(&url).map_err(|err| {
        AnimeError::bad_rule(format!("invalid API URL: {url}")).with_details(err.to_string())
    })?;
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(AnimeError::bad_rule(format!("invalid API URL: {url}")));
    }

    let headers = template::render_map(&config.headers, variables)?
        .into_iter()
        .map(|(name, value)| (name, value_to_string(&value)))
        .collect();

    let query = template::render_map(&config.query, variables)?
        .into_iter()
        .map(|(name, value)| (name, value_to_string(&value)))
        .collect();

    let body = if method == "POST" && config.body_type != "none" {
        match config.body.as_ref() {
            None => RequestBody::None,
            Some(value) => {
                let rendered = template::render_value(value, variables)?;
                if config.body_type == "form" {
                    RequestBody::Form(form_pairs(&rendered))
                } else {
                    RequestBody::Json(rendered)
                }
            }
        }
    } else {
        RequestBody::None
    };

    Ok(PreparedRequest {
        method,
        url,
        headers,
        query,
        body,
        referer: None,
    })
}

/// Flattens a rendered JSON object into form pairs (`key=value`).
pub fn form_pairs(value: &Value) -> Vec<(String, String)> {
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| (key.clone(), value_to_string(value)))
            .collect(),
        other => vec![("data".to_owned(), value_to_string(other))],
    }
}

/// Splits a rendered search URL into `(base, form pairs)` for `usePost` rules.
pub fn split_query(url: &str) -> (String, Vec<(String, String)>) {
    match url.split_once('?') {
        Some((base, query)) => (
            base.to_owned(),
            url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect(),
        ),
        None => (url.to_owned(), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule() -> KazumiRule {
        KazumiRule {
            name: "Demo".to_owned(),
            base_url: "https://h.example/".to_owned(),
            user_agent: String::new(),
            referer: "https://h.example/play/".to_owned(),
            ..KazumiRule::default()
        }
    }

    #[test]
    fn referer_comes_from_the_base_url() {
        assert_eq!(
            rule_referer(&rule(), "https://h.example/search?q=1").as_deref(),
            Some("https://h.example/")
        );
        let mut bare = rule();
        bare.base_url = String::new();
        assert_eq!(
            rule_referer(&bare, "https://h.example/a/b?q=1").as_deref(),
            Some("https://h.example/a/")
        );
    }

    #[test]
    fn media_headers_carry_ua_and_playback_referer() {
        let headers = media_headers(&rule(), "https://h.example/play/1");
        assert_eq!(headers["user-agent"], crate::http::BROWSER_USER_AGENT);
        assert_eq!(headers["referer"], "https://h.example/play/");

        let mut bare = rule();
        bare.referer = String::new();
        let headers = media_headers(&bare, "https://h.example/play/1");
        assert_eq!(headers["referer"], "https://h.example/");
    }

    #[test]
    fn api_request_renders_url_query_and_body() {
        let config = ApiRequestConfig {
            method: "POST".to_owned(),
            url: "https://h.example/api/@path".to_owned(),
            headers: Map::from_iter([("X-Base".to_owned(), json!("https://h.example"))]),
            query: Map::from_iter([("wd".to_owned(), json!("@keyword"))]),
            body_type: "form".to_owned(),
            body: Some(json!({"k": "@keyword", "page": 1})),
            ..ApiRequestConfig::default()
        };
        let mut variables = Map::new();
        variables.insert("keyword".to_owned(), json!("a b"));
        variables.insert("path".to_owned(), json!("search"));

        let request = prepare_api_request(&config, &variables).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://h.example/api/search");
        assert_eq!(request.query, vec![("wd".to_owned(), "a b".to_owned())]);
        assert_eq!(
            request.headers.get("X-Base").map(String::as_str),
            Some("https://h.example")
        );
        assert_eq!(
            request.body,
            RequestBody::Form(vec![
                ("k".to_owned(), "a b".to_owned()),
                ("page".to_owned(), "1".to_owned())
            ])
        );
    }

    #[test]
    fn api_request_rejects_bad_methods_and_urls() {
        let variables = Map::new();
        let mut config = ApiRequestConfig::default();
        assert!(prepare_api_request(&config, &variables).is_err());

        config.url = "https://h.example/api".to_owned();
        config.method = "PUT".to_owned();
        assert!(prepare_api_request(&config, &variables).is_err());

        config.method = "GET".to_owned();
        assert!(prepare_api_request(&config, &variables).is_ok());
    }

    #[test]
    fn splits_search_urls_for_post_rules() {
        let (base, pairs) = split_query("https://h.example/search?wd=%E8%8A%99&page=2&x=");
        assert_eq!(base, "https://h.example/search");
        assert_eq!(
            pairs,
            vec![
                ("wd".to_owned(), "芙".to_owned()),
                ("page".to_owned(), "2".to_owned()),
                ("x".to_owned(), String::new())
            ]
        );
        assert_eq!(split_query("https://h.example/search").1.len(), 0);
    }
}
