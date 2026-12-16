//! HTTP plumbing.
//!
//! A single pooled [`reqwest::Client`] is shared by the whole process, so TLS
//! sessions and connections are reused across requests. URL arithmetic is
//! delegated to the `url` crate.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use bytes::Bytes;
use log::debug;
use reqwest::Response;
use reqwest::header::{
    ACCEPT, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, REFERER, USER_AGENT,
};
use url::Url;

use crate::error::AppError;

/// Sent when fetching pages and playlists, since several hosts only answer
/// full responses to a browser-looking client.
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 \
                                     (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
/// Sent when fetching assets and media, where the app identifies itself.
pub const APP_USER_AGENT: &str = "NeoTV/1.0";

const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";

/// Request headers a playback rule may set on its own media traffic.
///
/// A rule is untrusted input, so only the headers hosts use to gate hotlinks
/// are forwarded; anything else (cookies, auth, forwarding headers) is
/// dropped. Names are matched case-insensitively.
const FORWARDED_HEADERS: [&str; 3] = ["user-agent", "referer", "origin"];

/// Process-wide HTTP client: connection pooling, keep-alive and compression.
/// No global timeout is set; each request carries its own deadline.
///
/// Built once, and the failure is remembered: a panicking initialiser used to
/// take the command down before it could answer, which the webview can only
/// ever observe as an IPC call that never resolves.
static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

/// The shared client, or the reason it could not be built.
pub fn client() -> Result<&'static reqwest::Client, AppError> {
    CLIENT
        .get_or_init(|| client_builder().build().map_err(|err| err.to_string()))
        .as_ref()
        .map_err(|err| AppError::Client(err.clone()))
}

fn client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder()
        .pool_max_idle_per_host(16)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(60))
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(10));

    #[cfg(target_os = "android")]
    let builder = with_bundled_roots(builder);

    builder
}

/// Android verifies certificates with a bundled root store instead of
/// `rustls-platform-verifier`.
///
/// `reqwest`'s `rustls` feature verifies through the platform verifier, which on
/// Android needs a Java helper and an explicit `init_with_env` that neither Tauri
/// nor this app performs. Its first use panics ("Expect rustls-platform-verifier
/// to be initialized") — and a panic inside a command never answers the webview,
/// so every request would sit in the UI loading forever. Verifying against
/// Mozilla's roots happens entirely in Rust, with no JNI and no Gradle artifact.
#[cfg(target_os = "android")]
fn with_bundled_roots(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .filter_map(|cert| reqwest::Certificate::from_der(cert.as_ref()).ok());

    builder.tls_certs_only(roots)
}

/// Fetches `url` as text, returning `(body, content_type)`.
///
/// `custom` carries the caller's own request headers; only the allowlisted
/// ones are forwarded (see [`forwarded_headers`]).
pub async fn fetch_text_with_headers(
    url: &str,
    referer: Option<&str>,
    custom: Option<&HashMap<String, String>>,
) -> Result<(String, String), AppError> {
    let response = get(url, referer, BROWSER_USER_AGENT, custom).await?;
    let content_type = content_type_of(&response);
    Ok((response.text().await?, content_type))
}

/// Fetches `url` as raw bytes, returning `(body, content_type)`.
///
/// The body stays in a reference-counted [`Bytes`] buffer all the way to the
/// caches, so media segments are copied only once, at the IPC boundary.
pub async fn fetch_bytes(url: &str, referer: Option<&str>) -> Result<(Bytes, String), AppError> {
    fetch_bytes_with_headers(url, referer, None).await
}

/// [`fetch_bytes`], with the caller's own (allowlisted) request headers.
pub async fn fetch_bytes_with_headers(
    url: &str,
    referer: Option<&str>,
    custom: Option<&HashMap<String, String>>,
) -> Result<(Bytes, String), AppError> {
    let response = get(url, referer, APP_USER_AGENT, custom).await?;
    let content_type = content_type_of(&response);
    Ok((response.bytes().await?, content_type))
}

/// Probes a resource's byte length without downloading its body.
///
/// Tries `HEAD` first; when a CDN omits `Content-Length` on `HEAD`, falls back
/// to a single-byte `Range: bytes=0-0` request and reads the total from
/// `Content-Range: bytes 0-0/<total>`.
pub async fn probe_content_length(
    url: &str,
    referer: Option<&str>,
    custom: Option<&HashMap<String, String>>,
) -> Option<u64> {
    let cli = client().ok()?;
    let hdrs = request_headers(url, referer, APP_USER_AGENT, custom);

    if let Ok(resp) = cli.head(url).headers(hdrs.clone()).send().await {
        if resp.status().is_success() {
            if let Some(len) = resp
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&n| n > 0)
            {
                return Some(len);
            }
        }
    }

    let mut range_hdrs = hdrs;
    range_hdrs.insert(
        reqwest::header::RANGE,
        HeaderValue::from_static("bytes=0-0"),
    );
    if let Ok(resp) = cli.get(url).headers(range_hdrs).send().await {
        if resp.status().is_success() {
            if let Some(total) = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.rsplit('/').next())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&n| n > 0)
            {
                return Some(total);
            }
        }
    }

    None
}

/// Sends a `GET` request and turns non-success statuses into [`AppError`].
async fn get(
    url: &str,
    referer: Option<&str>,
    user_agent: &'static str,
    custom: Option<&HashMap<String, String>>,
) -> Result<Response, AppError> {
    debug!("GET {url}");

    let response = client()?
        .get(url)
        .headers(request_headers(url, referer, user_agent, custom))
        .send()
        .await?
        .error_for_status()
        .map_err(|err| match err.status() {
            Some(status) => AppError::HttpStatus(status.as_u16()),
            None => AppError::Http(err),
        })?;

    Ok(response)
}

/// Builds the request headers, defaulting the referer to the URL's directory
/// (many image and media hosts reject hotlinks with an empty referer).
///
/// `custom` is filtered by [`forwarded_headers`] and then wins over the
/// defaults, so a rule's UA and referer replace ours rather than being sent
/// alongside them.
fn request_headers(
    url: &str,
    referer: Option<&str>,
    user_agent: &'static str,
    custom: Option<&HashMap<String, String>>,
) -> HeaderMap {
    let forwarded = forwarded_headers(custom);
    let mut headers = HeaderMap::with_capacity(3 + forwarded.len());
    headers.insert(USER_AGENT, HeaderValue::from_static(user_agent));
    headers.insert(ACCEPT, HeaderValue::from_static("*/*"));

    let referer = referer
        .map(str::to_owned)
        .or_else(|| base_url(url).ok().map(|base| base.to_string()));

    if let Some(value) = referer
        .as_deref()
        .and_then(|referer| HeaderValue::from_str(referer).ok())
    {
        headers.insert(REFERER, value);
    }

    for (name, value) in &forwarded {
        headers.insert(name.clone(), value.clone());
    }

    headers
}

/// The allowlisted subset of `custom`, in its canonical lowercase spelling.
///
/// Values that are not legal header values are dropped rather than failing the
/// whole request: a rule with one bad header should still be able to play.
fn forwarded_headers(custom: Option<&HashMap<String, String>>) -> HeaderMap {
    let Some(custom) = custom else {
        return HeaderMap::new();
    };

    let mut headers = HeaderMap::with_capacity(custom.len().min(FORWARDED_HEADERS.len()));
    for (name, value) in custom {
        let name = name.to_ascii_lowercase();
        if !FORWARDED_HEADERS.contains(&name.as_str()) {
            continue;
        }

        let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) else {
            continue;
        };

        headers.insert(name, value);
    }

    headers
}

/// The response's `content-type`, defaulted for servers that omit it.
fn content_type_of(response: &Response) -> String {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or(DEFAULT_CONTENT_TYPE)
        .to_owned()
}

/// Returns the directory part of `raw`, with query and fragment stripped.
///
/// `https://host/a/b/index.m3u8?x=1` becomes `https://host/a/b/`.
pub fn base_url(raw: &str) -> Result<Url, AppError> {
    let mut url = Url::parse(raw)?;
    url.set_query(None);
    url.set_fragment(None);

    let segments: Vec<&str> = url
        .path_segments()
        .map(Iterator::collect)
        .unwrap_or_default();
    let dir = segments[..segments.len().saturating_sub(1)].join("/");

    if dir.is_empty() {
        url.set_path("/");
    } else {
        url.set_path(&format!("/{dir}/"));
    }

    Ok(url)
}

/// Resolves `reference` (absolute, root-relative or path-relative) against `base`.
pub fn resolve(base: &Url, reference: &str) -> Result<Url, AppError> {
    Ok(base.join(reference)?)
}

/// [`resolve`], but falling back to `reference` itself when it cannot be joined.
pub fn resolve_str(base: &Url, reference: &str) -> String {
    resolve(base, reference).map_or_else(|_| reference.to_owned(), |url| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::ORIGIN;

    #[test]
    fn base_url_drops_file_name() {
        assert_eq!(
            base_url("https://example.com/a/b/index.m3u8?token=1")
                .unwrap()
                .as_str(),
            "https://example.com/a/b/"
        );
    }

    #[test]
    fn base_url_of_root_file_is_root() {
        assert_eq!(
            base_url("https://example.com/index.m3u8").unwrap().as_str(),
            "https://example.com/"
        );
    }

    #[test]
    fn resolves_relative_and_absolute_references() {
        let base = base_url("https://example.com/a/b/index.m3u8").unwrap();
        assert_eq!(
            resolve(&base, "seg1.ts").unwrap().as_str(),
            "https://example.com/a/b/seg1.ts"
        );
        assert_eq!(
            resolve(&base, "/other/seg2.ts").unwrap().as_str(),
            "https://example.com/other/seg2.ts"
        );
        assert_eq!(
            resolve(&base, "https://cdn.example.org/seg3.ts")
                .unwrap()
                .as_str(),
            "https://cdn.example.org/seg3.ts"
        );
    }

    fn custom(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn forwards_only_the_allowlisted_headers() {
        let custom = custom(&[
            ("User-Agent", "RuleUA/1.0"),
            ("Referer", "https://rule.example/play"),
            ("Origin", "https://rule.example"),
            ("Cookie", "session=secret"),
            ("Authorization", "Bearer token"),
            ("X-Forwarded-For", "203.0.113.7"),
            ("Host", "evil.example"),
        ]);

        let headers = forwarded_headers(Some(&custom));

        assert_eq!(headers.len(), 3, "{headers:?}");
        assert_eq!(headers[USER_AGENT], "RuleUA/1.0");
        assert_eq!(headers[REFERER], "https://rule.example/play");
        assert_eq!(headers[ORIGIN], "https://rule.example");
        assert!(!headers.contains_key("cookie"));
        assert!(!headers.contains_key("authorization"));
        assert!(!headers.contains_key("x-forwarded-for"));
        assert!(!headers.contains_key("host"));
    }

    #[test]
    fn header_names_match_case_insensitively() {
        let headers = forwarded_headers(Some(&custom(&[
            ("uSeR-aGeNt", "RuleUA/2.0"),
            ("REFERER", "https://rule.example/"),
        ])));

        assert_eq!(headers[USER_AGENT], "RuleUA/2.0");
        assert_eq!(headers[REFERER], "https://rule.example/");
    }

    #[test]
    fn custom_ua_and_referer_win_over_the_defaults() {
        let headers = request_headers(
            "https://cdn.example.com/vod/index.m3u8",
            None,
            BROWSER_USER_AGENT,
            Some(&custom(&[
                ("user-agent", "RuleUA/3.0"),
                ("referer", "https://rule.example/play/1"),
            ])),
        );

        assert_eq!(headers[USER_AGENT], "RuleUA/3.0");
        assert_eq!(headers[REFERER], "https://rule.example/play/1");
        assert_eq!(headers.get_all(USER_AGENT).iter().count(), 1);
        assert_eq!(headers.get_all(REFERER).iter().count(), 1);
    }

    #[test]
    fn no_custom_headers_keeps_the_derived_defaults() {
        let headers = request_headers(
            "https://cdn.example.com/vod/index.m3u8",
            None,
            BROWSER_USER_AGENT,
            None,
        );

        assert_eq!(headers[USER_AGENT], BROWSER_USER_AGENT);
        assert_eq!(headers[REFERER], "https://cdn.example.com/vod/");
        assert_eq!(headers[ACCEPT], "*/*");
    }

    #[test]
    fn illegal_header_values_are_dropped_not_fatal() {
        let headers = forwarded_headers(Some(&custom(&[
            ("user-agent", "broken\nvalue"),
            ("referer", "https://rule.example/"),
        ])));

        assert!(!headers.contains_key(USER_AGENT));
        assert_eq!(headers[REFERER], "https://rule.example/");
    }

    #[test]
    fn keeps_multi_level_relative_paths() {
        let base = base_url("https://example.com/a/b/index.m3u8").unwrap();
        assert_eq!(
            resolve(&base, "../c/seg1.ts").unwrap().as_str(),
            "https://example.com/a/c/seg1.ts"
        );
    }
}

/// Percent-encode a query component the way JavaScript's `encodeURIComponent`
/// does (RFC 3986 unreserved characters stay literal, spaces become `%20`).
pub fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let ch = byte as char;
        if ch.is_ascii_alphanumeric()
            || matches!(ch, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(ch);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
