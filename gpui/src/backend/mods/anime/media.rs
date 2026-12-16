//! Static media resolution.
//!
//! The cheap pass before the webview sniffer: one page fetch (plus recursion into
//! same-rule iframes, depth ≤ 3) looking for a directly playable `m3u8`/`mp4`.
//! Sources, in order:
//!
//! 1. `m3u8` / `mp4` URLs in markup or scripts;
//! 2. MacCMS `player_aaaa` JSON (url-encoded or base64 `url` field);
//! 3. `?url=` parameters (percent-encoded or base64 payloads);
//! 4. `<iframe src>` to recurse into (cloud-parse wrappers).
//!
//! Anything that needs JavaScript to produce the URL ends as
//! [`super::error::WEBVIEW_REQUIRED`], which the probe command turns into the
//! webview sniffer pass.

use std::collections::HashSet;

use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD, Engine as _};
use log::debug;
use regex::Regex;
use url::Url;

use super::error::{AnimeError, AnimeResult};
use super::net;
use super::schema::{KazumiRule, MediaResolution};
use super::urls::normalize_episode_url;

/// Iframe recursion limit.
const MAX_DEPTH: usize = 3;
/// Fetches per resolution attempt, so a page with a hundred ad iframes cannot
/// turn one click into a crawl.
const MAX_FETCHES: usize = 8;

/// Candidate URLs found in one page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticExtraction {
    /// Absolute, directly playable media URLs.
    pub media: Vec<String>,
    /// Absolute iframe URLs worth recursing into.
    pub iframes: Vec<String>,
}

fn absolute_media_regex() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r#"(?i)https?://[^\s"'<>\\]+?\.(?:m3u8|mp4)(?:\?[^\s"'<>\\]*)?"#)
            .expect("valid media regex")
    })
}

fn quoted_path_regex() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r#"(?i)["'(](/(?:[^"'()\s\\])+?\.(?:m3u8|mp4)(?:\?[^"'()\s\\]*)?)["')]"#)
            .expect("valid path regex")
    })
}

fn iframe_regex() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r#"(?is)<iframe[^>]*\bsrc\s*=\s*["']([^"']+)["']"#).expect("valid iframe regex")
    })
}

fn player_aaaa_regex() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?is)player_aaaa\s*=\s*(\{.*?\})\s*[,;<]").expect("valid player regex")
    })
}

fn url_param_regex() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?i)[?&]url=([A-Za-z0-9+/=_.\-%~]+)").expect("valid url param regex")
    })
}

/// Extracts candidates from `html`, resolving everything against `page_url`.
pub fn extract(html: &str, page_url: &str) -> StaticExtraction {
    // JS string literals escape slashes; normalise before scanning.
    let html = html.replace("\\/", "/");
    let base = Url::parse(page_url).ok();

    let mut extraction = StaticExtraction::default();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_media = |raw: &str, extraction: &mut StaticExtraction| {
        let Some(url) = resolve(&base, raw) else {
            return;
        };
        if !has_media_extension(&url) {
            return;
        }
        if seen.insert(url.clone()) {
            extraction.media.push(url);
        }
    };

    for found in absolute_media_regex().find_iter(&html) {
        push_media(found.as_str(), &mut extraction);
    }
    for capture in quoted_path_regex().captures_iter(&html) {
        if let Some(path) = capture.get(1) {
            push_media(path.as_str(), &mut extraction);
        }
    }

    // MacCMS player JSON.
    for capture in player_aaaa_regex().captures_iter(&html) {
        let Some(json) = capture.get(1) else { continue };
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(json.as_str()) {
            let encrypt = value
                .get("encrypt")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            if let Some(raw) = value.get("url").and_then(serde_json::Value::as_str) {
                for candidate in decode_payload(raw, encrypt == 1) {
                    push_media(&candidate, &mut extraction);
                }
            }
        }
    }

    // `?url=` parameters (cloud parse wrappers).
    for capture in url_param_regex().captures_iter(&html) {
        let Some(raw) = capture.get(1) else { continue };
        for candidate in decode_payload(raw.as_str(), false) {
            push_media(&candidate, &mut extraction);
        }
    }

    for capture in iframe_regex().captures_iter(&html) {
        let Some(raw) = capture.get(1) else { continue };
        let raw = raw.as_str().trim();
        if raw.is_empty() || raw.starts_with("about:") || raw.starts_with("javascript:") {
            continue;
        }
        if let Some(url) = resolve(&base, raw) {
            if seen.insert(url.clone()) {
                extraction.iframes.push(url);
            }
        }
    }
    // An iframe that is a media URL is media, not a page to recurse into.
    extraction.iframes.retain(|url| !has_media_extension(url));

    extraction
}

/// Resolves a media candidate without requiring it to be playable yet.
fn resolve(base: &Option<Url>, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Some(raw.to_owned());
    }
    if raw.starts_with("//") {
        let scheme = base.as_ref().map_or("https", Url::scheme);
        return Some(format!("{scheme}:{raw}"));
    }
    base.as_ref()
        .and_then(|base| base.join(raw).ok())
        .map(|url| url.to_string())
}

fn has_media_extension(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or_default();
    path.ends_with(".m3u8") || path.ends_with(".mp4")
}

/// Percent-decodes, and when `force_base64` (or the payload looks base64)
/// base64-decodes a `?url=`/`player_aaaa` value.
fn decode_payload(raw: &str, force_base64: bool) -> Vec<String> {
    let mut candidates = Vec::new();
    let percent = percent_decode(raw);
    let percent_changed = percent != raw;
    if percent_changed {
        candidates.push(percent.clone());
    }
    if force_base64 || looks_base64(raw) {
        if let Some(decoded) = base64_decode(raw) {
            candidates.push(decoded);
        }
        let percent = percent_decode(raw);
        if percent != raw {
            if let Some(decoded) = base64_decode(&percent) {
                candidates.push(decoded);
            }
        }
    }
    if candidates.is_empty() {
        candidates.push(percent);
    }
    candidates
}

fn looks_base64(raw: &str) -> bool {
    raw.len() >= 16
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'))
        && !raw.contains("http")
}

fn base64_decode(raw: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches('=');
    let decoded = BASE64_STANDARD
        .decode(trimmed)
        .or_else(|_| BASE64_URL_SAFE_NO_PAD.decode(trimmed))
        .ok()?;
    String::from_utf8(decoded).ok()
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolves playback for an episode: a direct media URL passes straight
/// through, otherwise the page (and its iframes) are scanned.
pub async fn resolve_static(rule: &KazumiRule, episode_url: &str) -> AnimeResult<MediaResolution> {
    let page_url = normalize_episode_url(&rule.base_url, episode_url);
    if page_url.is_empty() {
        return Err(AnimeError::bad_rule("episode URL is required"));
    }
    let headers = net::media_headers(rule, &page_url);

    // Some rules hand out the playlist itself as the "episode URL".
    if has_media_extension(&page_url) {
        return Ok(MediaResolution::new(
            page_url.clone(),
            "static",
            headers,
            &page_url,
        ));
    }

    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: Vec<(String, usize)> = vec![(page_url.clone(), 0)];
    let mut fetches = 0;

    while let Some((url, depth)) = queue.pop() {
        if !visited.insert(url.clone()) {
            continue;
        }
        if fetches >= MAX_FETCHES {
            break;
        }
        fetches += 1;

        let page = match net::fetch_page(rule, &url).await {
            Ok(page) => page,
            Err(err) if depth == 0 => return Err(err),
            Err(err) => {
                debug!("anime: iframe {url} failed: {err}");
                continue;
            }
        };

        let extraction = extract(&page.text, &page.final_url);
        if let Some(found) = extraction.media.first() {
            return Ok(MediaResolution::new(
                found.clone(),
                "static",
                headers,
                &page_url,
            ));
        }

        if depth < MAX_DEPTH {
            for iframe in extraction.iframes.into_iter().take(MAX_FETCHES) {
                queue.push((iframe, depth + 1));
            }
        }
    }

    Err(AnimeError::webview_required(format!(
        "no static playlist found on {page_url}; a webview sniffer is required"
    ))
    .with_details(if fetches > 1 {
        format!("scanned {fetches} page(s) including iframes")
    } else {
        "scanned 1 page".to_owned()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn fixture(name: &str) -> String {
        let path = format!("{}/tests/fixtures/anime/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path}: {err}"))
    }

    #[test]
    fn finds_a_direct_playlist_in_a_script() {
        let html = fixture("media_direct.html");
        let extraction = extract(&html, "https://www.agedm.io/play/20260029/1/1");
        assert_eq!(extraction.media.len(), 1);
        assert_eq!(
            extraction.media[0],
            "https://cdn.example.com/hls/20260029/1/index.m3u8?token=abc"
        );
        assert!(extraction.iframes.is_empty());
    }

    #[test]
    fn reads_maccms_player_aaaa_json() {
        let html = fixture("media_player_aaaa.html");
        let extraction = extract(&html, "https://www.example.com/vodplay/1-1-1.html");
        assert_eq!(
            extraction.media,
            vec!["https://cdn.example.com/maccms/index.m3u8"]
        );
    }

    #[test]
    fn reads_base64_player_urls() {
        let html = fixture("media_player_aaaa_base64.html");
        let extraction = extract(&html, "https://www.example.com/vodplay/2-1-1.html");
        assert_eq!(
            extraction.media,
            vec!["https://cdn.example.com/base64/index.m3u8"]
        );
    }

    #[test]
    fn collects_iframes_and_relative_media() {
        let html = fixture("media_iframe.html");
        let extraction = extract(&html, "https://www.agedm.io/play/20260029/1/1");
        assert_eq!(
            extraction.iframes,
            vec!["https://yyds.wuzhoupai.com:8443/?url=age_659bW8gW"]
        );
        // The relative `mp4` in the poster fallback resolves against the page.
        assert!(
            extraction
                .media
                .iter()
                .all(|url| url.starts_with("https://www.agedm.io/"))
        );
    }

    #[test]
    fn cloud_parse_pages_yield_no_static_media() {
        let html = fixture("media_cloud_parse.html");
        let extraction = extract(&html, "https://yyds.wuzhoupai.com:8443/?url=age_x");
        assert!(extraction.media.is_empty());
    }

    #[test]
    fn resolves_url_encoded_and_base64_url_parameters() {
        let html = r#"<html><body>
            <iframe src="https://parse.example/?url=https%3A%2F%2Fcdn.example%2Fa%2Findex.m3u8"></iframe>
            <iframe src="https://parse.example/?url=aHR0cHM6Ly9jZG4uZXhhbXBsZS9iL2luZGV4Lm1wNA=="></iframe>
        </body></html>"#;
        let extraction = extract(html, "https://parse.example/");
        assert_eq!(
            extraction.media,
            vec![
                "https://cdn.example/a/index.m3u8",
                "https://cdn.example/b/index.mp4"
            ]
        );
    }

    #[test]
    fn payload_decoding_helpers() {
        assert_eq!(percent_decode("a%2Fb+c"), "a/b c");
        assert_eq!(
            base64_decode("aHR0cHM6Ly9laA==").as_deref(),
            Some("https://eh")
        );
        assert!(looks_base64("aHR0cHM6Ly9jZG4uZXhhbXBsZS9iL2luZGV4Lm1wNA=="));
        assert!(!looks_base64("https://cdn.example/m.m3u8"));
    }

    #[test]
    fn classifies_hls_and_native() {
        let hls = MediaResolution::new(
            "https://h/a.m3u8?x=1".to_owned(),
            "static",
            BTreeMap::new(),
            "https://h/page",
        );
        assert_eq!(hls.kind, "hls");
        let native = MediaResolution::new(
            "https://h/a.mp4".to_owned(),
            "static",
            BTreeMap::new(),
            "https://h/page",
        );
        assert_eq!(native.kind, "native");
    }

    #[tokio::test]
    async fn direct_media_episode_urls_short_circuit() {
        let rule = KazumiRule {
            name: "Demo".to_owned(),
            base_url: "https://h.example/".to_owned(),
            ..KazumiRule::default()
        };
        let resolution = resolve_static(&rule, "https://cdn.example/a.m3u8")
            .await
            .unwrap();
        assert_eq!(resolution.strategy, "static");
        assert_eq!(resolution.kind, "hls");
        assert_eq!(resolution.url, "https://cdn.example/a.m3u8");
        assert_eq!(resolution.page_url, "https://cdn.example/a.m3u8");
    }
}
