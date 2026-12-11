//! HLS playlist handling: detection, master-playlist variant selection,
//! duration reporting and URI absolutisation.
//!
//! Playlists are *parsed* with `m3u8-rs` (for detection, variant selection and
//! timing), but emitted by rewriting the original text line by line. Rewriting
//! preserves vendor tags and the implicit scope of `#EXT-X-KEY` / `#EXT-X-MAP`
//! tags verbatim, which matters for encrypted and fragmented streams.

use std::borrow::Cow;

use bytes::Bytes;
use m3u8_rs::Playlist;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::AppError;
use crate::http;

/// How many playlist documents to walk before giving up on a master -> media chain.
const MAX_PLAYLISTS: usize = 5;

const PLAYLIST_CONTENT_TYPES: [&str; 3] = [
    "application/vnd.apple.mpegurl",
    "application/x-mpegurl",
    "audio/mpegurl",
];

/// Path fragments that identify advert segments.
const AD_MARKERS: [&str; 10] = [
    "/ads/",
    "/ad/",
    "/ads.",
    "advertisement",
    "/commercial/",
    "/sponsor/",
    "_ad_",
    "-ad-",
    "pre-roll",
    "post-roll",
];

#[derive(Debug, Serialize, Deserialize)]
pub struct MediaInfo {
    pub url: String,
    pub content_type: String,
    pub is_m3u8: bool,
    pub processed_content: Option<String>,
    pub duration: Option<f64>,
}

/// What a playlist body turned out to be.
struct Analysis {
    /// Absolute URI of the variant to follow, when this is a master playlist.
    variant: Option<Url>,
    /// Total running time, when this is a media playlist.
    duration: Option<f64>,
}

/// True when the response looks like an HLS playlist.
pub fn is_playlist(content: &str, content_type: &str) -> bool {
    let content_type = content_type.to_ascii_lowercase();
    PLAYLIST_CONTENT_TYPES
        .iter()
        .any(|known| content_type.contains(known))
        || content.trim_start().starts_with("#EXTM3U")
}

/// Fetches `url`, reports whether it is a playlist and returns the rewritten
/// playlist body plus its total duration when it is one.
pub async fn fetch_and_process(url: &str, ad_filtering: bool) -> Result<MediaInfo, AppError> {
    let (content, content_type) = http::fetch_text(url, None).await?;

    if !is_playlist(&content, &content_type) {
        return Ok(MediaInfo {
            url: url.to_owned(),
            content_type,
            is_m3u8: false,
            processed_content: None,
            duration: None,
        });
    }

    let base = http::base_url(url)?;
    let (processed, duration) = resolve(base, content, ad_filtering).await?;

    Ok(MediaInfo {
        url: url.to_owned(),
        content_type: "application/vnd.apple.mpegurl;charset=utf-8".to_owned(),
        is_m3u8: true,
        processed_content: Some(processed),
        duration,
    })
}

/// Fetches `url` and returns a ready-to-play playlist body.
pub async fn fetch_content(url: &str, ad_filtering: bool) -> Result<String, AppError> {
    let (content, content_type) = http::fetch_text(url, None).await?;

    if !is_playlist(&content, &content_type) {
        return Err(AppError::NotPlaylist(content_type));
    }

    let base = http::base_url(url)?;
    resolve(base, content, ad_filtering)
        .await
        .map(|(content, _duration)| content)
}

/// Fetches a single media segment.
pub async fn fetch_segment(url: &str) -> Result<Bytes, AppError> {
    http::fetch_bytes(url, None)
        .await
        .map(|(data, _content_type)| data)
}

/// Follows master playlists until a media playlist is reached, then rewrites it.
async fn resolve(
    base: Url,
    content: String,
    ad_filtering: bool,
) -> Result<(String, Option<f64>), AppError> {
    let mut base = base;
    let mut content = content;

    for _ in 0..MAX_PLAYLISTS {
        let analysis = analyse(&base, &content);

        let Some(variant) = analysis.variant else {
            return Ok((rewrite(&base, &content, ad_filtering), analysis.duration));
        };

        let (next_content, next_type) =
            http::fetch_text(variant.as_str(), Some(variant.as_str())).await?;

        if !is_playlist(&next_content, &next_type) {
            return Ok((rewrite(&variant, &next_content, ad_filtering), None));
        }

        base = variant;
        content = next_content;
    }

    Err(AppError::RecursionLimit)
}

/// Inspects a playlist body: picks the variant to follow, or its duration.
fn analyse(base: &Url, content: &str) -> Analysis {
    let is_master = content.contains("#EXT-X-STREAM-INF") || content.contains("#EXT-X-MEDIA:");

    if is_master {
        if let Some(variant) = master_variant(base, content) {
            return Analysis {
                variant: Some(variant),
                duration: None,
            };
        }
    }

    Analysis {
        variant: None,
        duration: media_duration(content),
    }
}

/// Highest-bandwidth variant, via `m3u8-rs` when it can parse the playlist.
fn master_variant(base: &Url, content: &str) -> Option<Url> {
    if let Ok((_, Playlist::MasterPlaylist(master))) = m3u8_rs::parse_playlist(content.as_bytes()) {
        let best = master
            .variants
            .iter()
            .filter(|variant| !variant.is_i_frame && !variant.uri.trim().is_empty())
            .max_by_key(|variant| variant.bandwidth)
            .and_then(|variant| http::resolve(base, &variant.uri).ok());

        if best.is_some() {
            return best;
        }
    }

    // Malformed masters (e.g. no BANDWIDTH attribute) still carry usable URIs.
    content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#') && line.contains(".m3u8"))
        .and_then(|uri| http::resolve(base, uri).ok())
}

/// Total running time of a media playlist, via `m3u8-rs` when it can parse it.
fn media_duration(content: &str) -> Option<f64> {
    if let Ok((_, Playlist::MediaPlaylist(media))) = m3u8_rs::parse_playlist(content.as_bytes()) {
        if let Some(duration) = sum_durations(media.segments.iter().map(|segment| segment.duration))
        {
            return Some(duration);
        }
    }

    sum_durations(
        content
            .lines()
            .filter_map(|line| line.trim().strip_prefix("#EXTINF:"))
            .filter_map(|rest| rest.split(',').next())
            .filter_map(|seconds| seconds.trim().parse::<f32>().ok()),
    )
}

fn sum_durations(durations: impl Iterator<Item = f32>) -> Option<f64> {
    let total: f64 = durations.map(f64::from).sum();
    (total > 0.0).then_some(total)
}

/// Makes every URI in a media playlist absolute and drops advert sections.
fn rewrite(base: &Url, content: &str, ad_filtering: bool) -> String {
    let mut out = String::with_capacity(content.len() + 128);
    let mut in_ad_break = false;

    for line in content.lines() {
        let line = line.trim();

        if ad_filtering {
            if line.starts_with("#EXT-X-CUE-OUT") {
                in_ad_break = true;
                continue;
            }
            if line.starts_with("#EXT-X-CUE-IN") {
                in_ad_break = false;
                continue;
            }
            if in_ad_break || is_ad_uri(line) {
                continue;
            }
        }

        let rewritten = if line.starts_with("#EXT-X-KEY") || line.starts_with("#EXT-X-MAP") {
            Cow::Owned(rewrite_uri_attribute(base, line))
        } else if line.starts_with('#') || line.is_empty() {
            Cow::Borrowed(line)
        } else {
            Cow::Owned(http::resolve_str(base, line))
        };

        push_line(&mut out, &rewritten);
    }

    out
}

fn push_line(out: &mut String, line: &str) {
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(line);
}

/// Rewrites the `URI="..."` attribute of a tag, leaving every other attribute
/// untouched (URIs may legitimately contain commas).
fn rewrite_uri_attribute(base: &Url, line: &str) -> String {
    let Some(attribute) = line.find("URI=\"") else {
        return line.to_owned();
    };
    let value_start = attribute + "URI=\"".len();
    let Some(value_len) = line[value_start..].find('"') else {
        return line.to_owned();
    };
    let value_end = value_start + value_len;

    let resolved = http::resolve_str(base, &line[value_start..value_end]);

    let mut out = String::with_capacity(line.len() + resolved.len());
    out.push_str(&line[..value_start]);
    out.push_str(&resolved);
    out.push_str(&line[value_end..]);
    out
}

fn is_ad_uri(line: &str) -> bool {
    !line.starts_with('#')
        && AD_MARKERS
            .iter()
            .any(|marker| contains_ignore_ascii_case(line, marker))
}

/// Allocation-free substring search for ASCII needles.
fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let haystack = haystack.as_bytes();
    let needle = needle.as_bytes();

    haystack.len() >= needle.len()
        && haystack
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEDIA: &str = "#EXTM3U\n\
#EXT-X-VERSION:3\n\
#EXT-X-TARGETDURATION:10\n\
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x1\n\
#EXTINF:9.9,one\n\
seg1.ts\n\
#EXT-X-MAP:URI=\"init.mp4\"\n\
#EXTINF:9.9,two\n\
sub/seg2.ts\n\
#EXT-X-ENDLIST";

    fn base() -> Url {
        http::base_url("https://cdn.example.com/vod/index.m3u8").unwrap()
    }

    #[test]
    fn detects_playlists_by_body_or_content_type() {
        assert!(is_playlist("#EXTM3U\n#EXTINF:1,", "text/plain"));
        assert!(is_playlist("", "application/vnd.apple.mpegurl"));
        assert!(!is_playlist("{\"code\":200}", "application/json"));
    }

    #[test]
    fn rewrites_uris_and_keeps_tags() {
        let out = rewrite(&base(), MEDIA, false);

        assert!(out.contains("https://cdn.example.com/vod/seg1.ts"));
        assert!(out.contains("https://cdn.example.com/vod/sub/seg2.ts"));
        assert!(out.contains("URI=\"https://cdn.example.com/vod/key.bin\""));
        assert!(out.contains("URI=\"https://cdn.example.com/vod/init.mp4\""));
        assert!(out.contains("#EXT-X-VERSION:3"));
        assert!(out.contains("IV=0x1"));
    }

    #[test]
    fn strips_advert_breaks_and_advert_segments() {
        let playlist = "#EXTM3U\n\
#EXTINF:5,\n\
main1.ts\n\
#EXT-X-CUE-OUT:DURATION=10\n\
#EXTINF:5,\n\
ad1.ts\n\
#EXTINF:5,\n\
ad2.ts\n\
#EXT-X-CUE-IN\n\
#EXTINF:5,\n\
main2.ts\n\
#EXTINF:5,\n\
https://ads.example.com/promo/third.ts";

        let out = rewrite(&base(), playlist, true);

        assert!(out.contains("main1.ts"));
        assert!(out.contains("main2.ts"));
        assert!(!out.contains("ad1.ts"));
        assert!(!out.contains("ad2.ts"));
        assert!(!out.contains("promo"));
        assert!(!out.contains("CUE-"));
    }

    #[test]
    fn keeps_advert_segments_when_filtering_is_off() {
        let playlist = "#EXTM3U\n#EXTINF:5,\nhttps://ads.example.com/x.ts";
        let out = rewrite(&base(), playlist, false);
        assert!(out.contains("https://ads.example.com/x.ts"));
    }

    #[test]
    fn sums_extinf_durations() {
        let total = analyse(&base(), MEDIA).duration.unwrap();
        assert!((total - 19.8).abs() < 0.01, "unexpected duration: {total}");
        assert_eq!(analyse(&base(), "#EXTM3U\n#EXT-X-ENDLIST").duration, None);
    }

    #[test]
    fn picks_the_highest_bandwidth_variant() {
        let master = "#EXTM3U\n\
#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=1280x720\n\
high/index.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1920x1080\n\
full/index.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=200000,RESOLUTION=640x360\n\
low/index.m3u8";

        assert_eq!(
            analyse(&base(), master).variant.unwrap().as_str(),
            "https://cdn.example.com/vod/full/index.m3u8"
        );
    }

    #[test]
    fn falls_back_to_a_lenient_variant_without_bandwidth() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:RESOLUTION=1280x720\nhigh/index.m3u8";
        assert_eq!(
            analyse(&base(), master).variant.unwrap().as_str(),
            "https://cdn.example.com/vod/high/index.m3u8"
        );
    }

    #[test]
    fn media_playlists_have_no_variant() {
        assert!(analyse(&base(), MEDIA).variant.is_none());
    }

    #[test]
    fn uri_attributes_may_contain_commas() {
        let line = "#EXT-X-KEY:METHOD=AES-128,URI=\"keys/a,b.key\",IV=0x2";
        assert_eq!(
            rewrite_uri_attribute(&base(), line),
            "#EXT-X-KEY:METHOD=AES-128,URI=\"https://cdn.example.com/vod/keys/a,b.key\",IV=0x2"
        );
    }

    #[test]
    fn ascii_needle_search_is_case_insensitive() {
        assert!(contains_ignore_ascii_case(
            "HTTPS://ADS.EXAMPLE/X.TS",
            "/ads."
        ));
        assert!(!contains_ignore_ascii_case("https://example/x.ts", "/ads."));
    }

    /// Serves `routes` on a throwaway local port for the duration of a test.
    async fn spawn_server(routes: &'static [(&'static str, &'static str, &'static str)]) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut request = [0u8; 1024];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or("/");
                    let (content_type, body) = routes
                        .iter()
                        .find(|(route, _, _)| *route == path)
                        .map_or(("text/plain", "#EXTM3U\n"), |(_, content_type, body)| {
                            (*content_type, *body)
                        });

                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });

        format!("http://{addr}")
    }

    const PLAYLIST_TYPE: &str = "application/vnd.apple.mpegurl";

    const MASTER: &str = "#EXTM3U\n\
#EXT-X-STREAM-INF:BANDWIDTH=200000,RESOLUTION=640x360\n\
low/index.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=1920x1080\n\
high/index.m3u8";

    const HIGH_MEDIA: &str = "#EXTM3U\n\
#EXT-X-TARGETDURATION:10\n\
#EXTINF:9.9,\n\
seg1.ts\n\
#EXTINF:9.9,\n\
seg2.ts\n\
#EXT-X-ENDLIST";

    #[tokio::test]
    async fn resolves_a_master_playlist_end_to_end() {
        let base = spawn_server(&[
            ("/master.m3u8", PLAYLIST_TYPE, MASTER),
            ("/high/index.m3u8", PLAYLIST_TYPE, HIGH_MEDIA),
        ])
        .await;

        let info = fetch_and_process(&format!("{base}/master.m3u8"), true)
            .await
            .unwrap();

        assert!(info.is_m3u8);
        let processed = info.processed_content.unwrap();
        assert!(processed.contains(&format!("{base}/high/seg1.ts")));
        assert!(processed.contains(&format!("{base}/high/seg2.ts")));

        let duration = info.duration.unwrap();
        assert!(
            (duration - 19.8).abs() < 0.01,
            "unexpected duration {duration}"
        );
    }

    #[tokio::test]
    async fn rejects_non_playlist_responses() {
        let base = spawn_server(&[("/api.json", "application/json", "{\"code\":200}")]).await;
        let result = fetch_content(&format!("{base}/api.json"), true).await;

        assert!(matches!(result, Err(AppError::NotPlaylist(_))));
    }

    /// Opt-in check against a public HLS stream: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "requires network access"]
    async fn fetches_a_live_playlist() {
        let info = fetch_and_process("https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8", false)
            .await
            .unwrap();

        assert!(info.is_m3u8);
        let processed = info.processed_content.unwrap();
        assert!(processed.starts_with("#EXTM3U"));
        assert!(processed.contains("http"));
        assert!(processed.contains("#EXTINF"));
    }
}
