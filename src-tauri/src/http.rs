//! HTTP plumbing.
//!
//! A single pooled [`reqwest::Client`] is shared by the whole process, so TLS
//! sessions and connections are reused across requests. URL arithmetic is
//! delegated to the `url` crate.

use std::sync::LazyLock;
use std::time::Duration;

use bytes::Bytes;
use log::debug;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE, REFERER, USER_AGENT};
use reqwest::Response;
use url::Url;

use crate::error::AppError;

/// Sent when fetching pages and playlists, since several hosts only answer
/// full responses to a browser-looking client.
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 \
                                     (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
/// Sent when fetching assets and media, where the app identifies itself.
pub const APP_USER_AGENT: &str = "NeoTV/1.0";

const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";

/// Process-wide HTTP client: connection pooling, keep-alive and compression.
/// No global timeout is set; each request carries its own deadline.
static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .pool_max_idle_per_host(16)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(60))
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(10))
        .build()
        .expect("failed to build the shared HTTP client")
});

pub fn client() -> &'static reqwest::Client {
    &CLIENT
}

/// Fetches `url` as text, returning `(body, content_type)`.
pub async fn fetch_text(url: &str, referer: Option<&str>) -> Result<(String, String), AppError> {
    let response = get(url, referer, BROWSER_USER_AGENT).await?;
    let content_type = content_type_of(&response);
    Ok((response.text().await?, content_type))
}

/// Fetches `url` as raw bytes, returning `(body, content_type)`.
///
/// The body stays in a reference-counted [`Bytes`] buffer all the way to the
/// caches, so media segments are copied only once, at the IPC boundary.
pub async fn fetch_bytes(url: &str, referer: Option<&str>) -> Result<(Bytes, String), AppError> {
    let response = get(url, referer, APP_USER_AGENT).await?;
    let content_type = content_type_of(&response);
    Ok((response.bytes().await?, content_type))
}

/// Sends a `GET` request and turns non-success statuses into [`AppError`].
async fn get(
    url: &str,
    referer: Option<&str>,
    user_agent: &'static str,
) -> Result<Response, AppError> {
    debug!("GET {url}");

    let response = client()
        .get(url)
        .headers(request_headers(url, referer, user_agent))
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
fn request_headers(url: &str, referer: Option<&str>, user_agent: &'static str) -> HeaderMap {
    let mut headers = HeaderMap::with_capacity(3);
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

    #[test]
    fn keeps_multi_level_relative_paths() {
        let base = base_url("https://example.com/a/b/index.m3u8").unwrap();
        assert_eq!(
            resolve(&base, "../c/seg1.ts").unwrap().as_str(),
            "https://example.com/a/c/seg1.ts"
        );
    }
}
