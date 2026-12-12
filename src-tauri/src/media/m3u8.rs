//! HLS playlist handling: detection, master-playlist variant selection,
//! duration reporting and URI absolutisation.
//!
//! Playlists are *parsed* with `m3u8-rs` (for detection, variant selection and
//! timing), but emitted by rewriting the original text line by line. Rewriting
//! preserves vendor tags and the implicit scope of `#EXT-X-KEY` / `#EXT-X-MAP`
//! tags verbatim, which matters for encrypted and fragmented streams.

use std::collections::{HashMap, HashSet};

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

/// Longest run, in seconds, still treated as a spliced advert block.
const MAX_AD_SPLICE_SECONDS: f64 = 120.0;

/// Shortest run, in segments, that can be a spliced advert block.
const MIN_AD_SPLICE_SEGMENTS: usize = 2;

/// Fewer segments than this and the playlist is left alone: there is not enough
/// of it to tell programme from adverts.
const MIN_AD_SPLICE_TOTAL: usize = 6;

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
    fetch_and_process_with_headers(url, ad_filtering, None).await
}

/// [`fetch_and_process`], sending `headers` with every request it makes (the
/// playlist and any master variants it walks through).
pub async fn fetch_and_process_with_headers(
    url: &str,
    ad_filtering: bool,
    headers: Option<&HashMap<String, String>>,
) -> Result<MediaInfo, AppError> {
    let (content, content_type) = http::fetch_text_with_headers(url, None, headers).await?;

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
    let (processed, duration) = resolve(base, content, ad_filtering, headers).await?;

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
    fetch_content_with_headers(url, ad_filtering, None).await
}

/// [`fetch_content`], sending `headers` with every request it makes.
pub async fn fetch_content_with_headers(
    url: &str,
    ad_filtering: bool,
    headers: Option<&HashMap<String, String>>,
) -> Result<String, AppError> {
    let (content, content_type) = http::fetch_text_with_headers(url, None, headers).await?;

    if !is_playlist(&content, &content_type) {
        return Err(AppError::NotPlaylist(content_type));
    }

    let base = http::base_url(url)?;
    resolve(base, content, ad_filtering, headers)
        .await
        .map(|(content, _duration)| content)
}

/// Fetches a single media segment.
pub async fn fetch_segment(url: &str) -> Result<Bytes, AppError> {
    fetch_segment_with_headers(url, None).await
}

/// [`fetch_segment`], sending `headers` with the request.
pub async fn fetch_segment_with_headers(
    url: &str,
    headers: Option<&HashMap<String, String>>,
) -> Result<Bytes, AppError> {
    http::fetch_bytes_with_headers(url, None, headers)
        .await
        .map(|(data, _content_type)| data)
}

/// Follows master playlists until a media playlist is reached, then rewrites it.
async fn resolve(
    base: Url,
    content: String,
    ad_filtering: bool,
    headers: Option<&HashMap<String, String>>,
) -> Result<(String, Option<f64>), AppError> {
    let mut base = base;
    let mut content = content;

    for _ in 0..MAX_PLAYLISTS {
        let Some(variant) = master_variant(&base, &content) else {
            // Report the running time of what will actually play, not of the
            // playlist before advert segments were dropped.
            let processed = rewrite(&base, &content, ad_filtering);
            let duration = media_duration(&processed);
            return Ok((processed, duration));
        };

        let (next_content, next_type) =
            http::fetch_text_with_headers(variant.as_str(), Some(variant.as_str()), headers)
                .await?;

        if !is_playlist(&next_content, &next_type) {
            return Ok((rewrite(&variant, &next_content, ad_filtering), None));
        }

        base = variant;
        content = next_content;
    }

    Err(AppError::RecursionLimit)
}

/// Highest-bandwidth variant of a master playlist, via `m3u8-rs` when it can
/// parse the playlist. Media playlists have no variant, whatever their segment
/// names look like.
fn master_variant(base: &Url, content: &str) -> Option<Url> {
    let is_master = content.contains("#EXT-X-STREAM-INF") || content.contains("#EXT-X-MEDIA:");

    if !is_master {
        return None;
    }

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
///
/// Adverts reach these playlists in two shapes: blocks announced by SCTE-35 /
/// cue tags, and — far more often with the sources the app talks to — a short
/// run of segments spliced in from another directory (usually another encode
/// id, sometimes another host). Both are removed here, together with the tags
/// that describe them, because a leftover `#EXT-X-KEY` or `#EXTINF` would
/// mis-describe the segment that follows.
fn rewrite(base: &Url, content: &str, ad_filtering: bool) -> String {
    let lines: Vec<&str> = content.lines().map(str::trim).collect();
    let ad_segments = if ad_filtering {
        ad_segments(base, &lines)
    } else {
        HashSet::new()
    };

    let mut out = String::with_capacity(content.len() + 128);
    // Tags seen since the last segment: `#EXTINF`, `#EXT-X-KEY`, … They are
    // flushed with the segment they describe, so dropping a segment drops
    // them too.
    let mut pending: Vec<&str> = Vec::new();
    let mut in_ad_break = false;
    /* An advert run ended just before the segment being written. */
    let mut dropped_run = false;
    let mut last_kept_dir: Option<String> = None;
    let mut index = 0usize;

    for &line in &lines {
        if ad_filtering {
            if line.starts_with("#EXT-X-CUE-OUT") {
                in_ad_break = true;
                pending.clear();
                continue;
            }
            if line.starts_with("#EXT-X-CUE-IN") {
                in_ad_break = false;
                dropped_run = true;
                pending.clear();
                continue;
            }
            if in_ad_break
                || line.starts_with("#EXT-X-SCTE35")
                || line.starts_with("#EXT-OATCLS-SCTE35")
            {
                dropped_run = true;
                continue;
            }
        }

        if line.starts_with('#') || line.is_empty() {
            pending.push(line);
            continue;
        }

        let segment = index;
        index += 1;
        let resolved = http::resolve_str(base, line);
        let dir = segment_dir(&resolved);

        if ad_filtering && (ad_segments.contains(&segment) || is_ad_uri(line)) {
            pending.clear();
            dropped_run = true;
            continue;
        }

        // The splice is gone, so a discontinuity that only marked its end now
        // separates two segments of the same encode: drop it.
        let same_again = dropped_run && last_kept_dir.as_deref() == Some(dir);

        for tag in pending.drain(..) {
            if same_again && tag.starts_with("#EXT-X-DISCONTINUITY") {
                continue;
            }
            push_tag(&mut out, base, tag);
        }

        push_line(&mut out, &resolved);
        last_kept_dir = Some(dir.to_owned());
        dropped_run = false;
    }

    for tag in pending.drain(..) {
        push_tag(&mut out, base, tag);
    }

    out
}

fn push_tag(out: &mut String, base: &Url, tag: &str) {
    if tag.starts_with("#EXT-X-KEY") || tag.starts_with("#EXT-X-MAP") {
        let rewritten = rewrite_uri_attribute(base, tag);
        push_line(out, &rewritten);
    } else {
        push_line(out, tag);
    }
}

/// Directory part of a segment URI, with query and fragment stripped.
fn segment_dir(uri: &str) -> &str {
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    path.rfind('/').map_or("", |slash| &path[..slash])
}

/// Indexes of the segments that belong to spliced advert runs.
///
/// A playlist normally draws every segment from one directory. An advert break
/// is a short run — seconds to a minute — that comes from somewhere else:
/// another video id, an older encode, sometimes another host. Runs are kept
/// only when they are short and a minority of the playlist, so playlists that
/// genuinely alternate between two encodes are left untouched.
fn ad_segments(base: &Url, lines: &[&str]) -> HashSet<usize> {
    struct Group<'a> {
        dir: &'a str,
        count: usize,
        duration: f64,
    }

    let mut segments: Vec<(String, f64)> = Vec::with_capacity(lines.len() / 2);
    let mut duration = 0.0f64;

    for &line in lines {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            duration = rest
                .split(',')
                .next()
                .and_then(|seconds| seconds.trim().parse::<f64>().ok())
                .unwrap_or(0.0);
        } else if !line.is_empty() && !line.starts_with('#') {
            // Resolve first: a playlist may name some segments relatively and
            // others absolutely, and the same directory must not look like two.
            let resolved = http::resolve_str(base, line);
            segments.push((segment_dir(&resolved).to_owned(), duration));
            duration = 0.0;
        }
    }

    let mut groups: Vec<Group> = Vec::new();
    for (dir, seconds) in &segments {
        match groups.iter_mut().find(|group| group.dir == dir) {
            Some(group) => {
                group.count += 1;
                group.duration += *seconds;
            }
            None => groups.push(Group {
                dir,
                count: 1,
                duration: *seconds,
            }),
        }
    }

    let Some(main) = groups.iter().max_by_key(|group| group.count) else {
        return HashSet::new();
    };

    if segments.len() < MIN_AD_SPLICE_TOTAL || main.count < 3 || main.count * 2 < segments.len() {
        return HashSet::new();
    }

    // Walk the segments in order so that each advert splice is measured on its
    // own: one playlist can carry a dozen of them, far more than a single
    // directory budget would allow.
    let mut adverts = HashSet::new();
    let mut start = 0usize;

    while start < segments.len() {
        let dir = &segments[start].0;
        let mut end = start;
        let mut run_duration = 0.0f64;

        while end < segments.len() && &segments[end].0 == dir {
            run_duration += segments[end].1;
            end += 1;
        }

        if dir != main.dir
            && end - start >= MIN_AD_SPLICE_SEGMENTS
            && run_duration <= MAX_AD_SPLICE_SECONDS
        {
            adverts.extend(start..end);
        }

        start = end;
    }

    adverts
}

/// A media playlist flattened into the work an offline download has to do.
#[derive(Debug, Default)]
pub struct DownloadPlan {
    /// `#EXT-X-MAP` initialisation segment, when the stream is fragmented MP4.
    pub init: Option<String>,
    pub segments: Vec<PlanSegment>,
    /// True when the playlist slices segments with `#EXT-X-BYTERANGE`, which a
    /// download would have to fetch as byte ranges rather than whole files.
    pub fragmented_ranges: bool,
}

impl DownloadPlan {
    /// Total running time of the segments in the plan.
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(|segment| segment.duration).sum()
    }
}

/// One segment of a download plan, with whatever it takes to decrypt it.
#[derive(Debug)]
pub struct PlanSegment {
    pub uri: String,
    pub duration: f64,
    pub key: Option<SegmentKey>,
}

/// The `#EXT-X-KEY` that covers a segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentKey {
    /// Absolute URI of the key document.
    pub uri: String,
    /// The IV to use; the segment sequence number when the tag carries none.
    pub iv: [u8; 16],
}

/// Flattens an already rewritten (absolute, ad-filtered) media playlist.
pub fn download_plan(content: &str) -> DownloadPlan {
    let mut plan = DownloadPlan::default();
    let mut duration = 0.0f64;
    let mut key: Option<(&str, Option<[u8; 16]>)> = None;
    let mut sequence = 0u64;

    for line in content.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            duration = rest
                .split(',')
                .next()
                .and_then(|seconds| seconds.trim().parse::<f64>().ok())
                .unwrap_or(0.0);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = rest.trim().parse().unwrap_or(0);
        } else if line.starts_with("#EXT-X-KEY:") {
            let method = attribute(line, "METHOD").unwrap_or("NONE");
            key = match (
                method.eq_ignore_ascii_case("AES-128"),
                attribute(line, "URI"),
            ) {
                (true, Some(uri)) => Some((uri, attribute(line, "IV").and_then(parse_iv))),
                _ => None,
            };
        } else if line.starts_with("#EXT-X-MAP:") {
            if let Some(uri) = attribute(line, "URI") {
                plan.init = Some(uri.to_owned());
            }
        } else if line.starts_with("#EXT-X-BYTERANGE:") {
            plan.fragmented_ranges = true;
        } else if !line.is_empty() && !line.starts_with('#') {
            let iv = key.map(|(_, iv)| {
                iv.unwrap_or_else(|| sequence_iv(sequence + plan.segments.len() as u64))
            });
            plan.segments.push(PlanSegment {
                uri: line.to_owned(),
                duration,
                key: key.map(|(uri, _)| SegmentKey {
                    uri: uri.to_owned(),
                    iv: iv.unwrap_or_default(),
                }),
            });
            duration = 0.0;
        }
    }

    plan
}

/// Value of a hex/plain attribute in a tag line, e.g. `URI="…"` or `IV=0x…`.
fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let start = line.find(&format!("{name}="))? + name.len() + 1;
    let rest = &line[start..];

    if let Some(quoted) = rest.strip_prefix('"') {
        return quoted.find('"').map(|end| &quoted[..end]);
    }

    let end = rest.find(',').unwrap_or(rest.len());
    Some(rest[..end].trim())
}

/// A 128-bit IV written as `0x…`, left-padded with zeroes.
fn parse_iv(value: &str) -> Option<[u8; 16]> {
    let hex = value
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if hex.is_empty() || hex.len() > 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }

    let mut iv = [0u8; 16];
    let padded = format!("{hex:0>32}");
    for (index, byte) in iv.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&padded[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(iv)
}

/// The default IV: the segment sequence number, big-endian.
fn sequence_iv(sequence: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..].copy_from_slice(&sequence.to_be_bytes());
    iv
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

    /// The shape the sources actually serve: a short run spliced in from the
    /// directory of a different video id, fenced by discontinuities and its own
    /// key tag.
    const SPLICED: &str = "#EXTM3U\n\
#EXT-X-VERSION:3\n\
#EXT-X-TARGETDURATION:4\n\
#EXT-X-PLAYLIST-TYPE:VOD\n\
#EXTINF:2,\n\
/20260805/mainid/2065kb/hls/a1.ts\n\
#EXTINF:2,\n\
/20260805/mainid/2065kb/hls/a2.ts\n\
#EXTINF:2,\n\
/20260805/mainid/2065kb/hls/a3.ts\n\
#EXT-X-DISCONTINUITY\n\
#EXT-X-KEY:METHOD=NONE\n\
#EXTINF:3,\n\
/20261119/adid/10137kb/hls/x1.ts\n\
#EXTINF:3,\n\
/20261119/adid/10137kb/hls/x2.ts\n\
#EXTINF:3,\n\
/20261119/adid/10137kb/hls/x3.ts\n\
#EXTINF:3,\n\
/20261119/adid/10137kb/hls/x4.ts\n\
#EXT-X-DISCONTINUITY\n\
#EXTINF:2,\n\
/20260805/mainid/2065kb/hls/a4.ts\n\
#EXTINF:2,\n\
/20260805/mainid/2065kb/hls/a5.ts\n\
#EXTINF:2,\n\
/20260805/mainid/2065kb/hls/a6.ts\n\
#EXT-X-ENDLIST";

    #[test]
    fn drops_splices_from_another_directory() {
        let out = rewrite(&base(), SPLICED, true);

        assert!(out.contains("/20260805/mainid/2065kb/hls/a1.ts"));
        assert!(out.contains("/20260805/mainid/2065kb/hls/a6.ts"));
        assert!(!out.contains("adid"), "advert segments survived:\n{out}");
        /* The key of the splice must not be left to describe the programme. */
        assert!(!out.contains("METHOD=NONE"), "splice key survived:\n{out}");
        /* Both fence discontinuities go with the splice. */
        assert!(
            !out.contains("#EXT-X-DISCONTINUITY"),
            "stray discontinuity:\n{out}"
        );
        /* Every remaining segment still carries its own duration. */
        assert_eq!(out.matches("#EXTINF:").count(), 6);
    }

    #[test]
    fn keeps_splices_when_filtering_is_off() {
        let out = rewrite(&base(), SPLICED, false);
        assert!(out.contains("/20261119/adid/10137kb/hls/x1.ts"));
        assert!(out.contains("METHOD=NONE"));
    }

    #[test]
    fn does_not_break_a_playlist_on_two_directories() {
        /* Two genuinely different encodes, each a substantial part of the
        playlist: nothing may be dropped. */
        let mut playlist = String::from("#EXTM3U\n");
        for index in 0..10 {
            playlist.push_str(&format!("#EXTINF:10,\n/part-a/{index}.ts\n"));
            playlist.push_str(&format!("#EXTINF:10,\n/part-b/{index}.ts\n"));
        }

        let out = rewrite(&base(), &playlist, true);
        assert_eq!(out.matches(".ts").count(), 20);
    }

    #[test]
    fn does_not_touch_a_one_segment_per_directory_playlist() {
        let mut playlist = String::from("#EXTM3U\n");
        for index in 0..8 {
            playlist.push_str(&format!("#EXTINF:2,\n/seg-{index}/only.ts\n"));
        }

        let out = rewrite(&base(), &playlist, true);
        assert_eq!(out.matches(".ts").count(), 8);
    }

    #[test]
    fn relative_and_absolute_names_of_one_directory_are_not_a_splice() {
        let playlist = "#EXTM3U\n\
#EXTINF:2,\n\
https://cdn.example.com/vod/enc/hls/a1.ts\n\
#EXTINF:2,\n\
/vod/enc/hls/a2.ts\n\
#EXTINF:2,\n\
https://cdn.example.com/vod/enc/hls/a3.ts\n\
#EXTINF:2,\n\
/vod/enc/hls/a4.ts\n\
#EXTINF:2,\n\
https://cdn.example.com/vod/enc/hls/a5.ts\n\
#EXTINF:2,\n\
/vod/enc/hls/a6.ts\n\
#EXT-X-ENDLIST";

        let out = rewrite(&base(), playlist, true);
        assert_eq!(out.matches(".ts").count(), 6, "{out}");
    }

    #[test]
    fn a_download_plan_carries_segments_initialisation_and_keys() {
        let playlist = "#EXTM3U\n\
#EXT-X-MEDIA-SEQUENCE:7\n\
#EXT-X-MAP:URI=\"init.mp4\"\n\
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x0102030405060708090a0b0c0d0e0f10\n\
#EXTINF:4,\n\
seg1.m4s\n\
#EXTINF:4,\n\
seg2.m4s\n\
#EXT-X-KEY:METHOD=NONE\n\
#EXTINF:4,\n\
seg3.m4s\n";

        let plan = download_plan(playlist);

        assert_eq!(plan.init.as_deref(), Some("init.mp4"));
        assert_eq!(plan.segments.len(), 3);
        assert!((plan.duration() - 12.0).abs() < 0.01);

        let key = plan.segments[0]
            .key
            .as_ref()
            .expect("first segment is sealed");
        assert_eq!(key.uri, "key.bin");
        assert_eq!(
            key.iv,
            *b"\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f\x10"
        );
        assert!(
            plan.segments[2].key.is_none(),
            "METHOD=NONE ends the key's scope"
        );
    }

    #[test]
    fn a_key_without_an_iv_uses_the_sequence_number() {
        let playlist = "#EXTM3U\n\
#EXT-X-MEDIA-SEQUENCE:5\n\
#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n\
#EXTINF:2,\n\
a.ts\n\
#EXTINF:2,\n\
b.ts\n";

        let plan = download_plan(playlist);

        assert_eq!(plan.segments[0].key.as_ref().unwrap().iv[15], 5);
        assert_eq!(plan.segments[1].key.as_ref().unwrap().iv[15], 6);
    }

    #[test]
    fn byte_range_playlists_are_flagged_for_the_downloader() {
        let plan = download_plan("#EXTM3U\n#EXT-X-BYTERANGE:100@0\n#EXTINF:2,\na.ts\n");
        assert!(plan.fragmented_ranges);
        assert_eq!(plan.segments.len(), 1);
    }

    #[test]
    fn detects_segment_directories() {
        assert_eq!(segment_dir("/a/b/c.ts"), "/a/b");
        assert_eq!(segment_dir("c.ts"), "");
        assert_eq!(segment_dir("https://h/a/c.ts?sign=1#t"), "https://h/a");
    }

    #[test]
    fn sums_extinf_durations() {
        let total = media_duration(MEDIA).unwrap();
        assert!((total - 19.8).abs() < 0.01, "unexpected duration: {total}");
        assert_eq!(media_duration("#EXTM3U\n#EXT-X-ENDLIST"), None);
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
            master_variant(&base(), master).unwrap().as_str(),
            "https://cdn.example.com/vod/full/index.m3u8"
        );
    }

    #[test]
    fn falls_back_to_a_lenient_variant_without_bandwidth() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:RESOLUTION=1280x720\nhigh/index.m3u8";
        assert_eq!(
            master_variant(&base(), master).unwrap().as_str(),
            "https://cdn.example.com/vod/high/index.m3u8"
        );
    }

    #[test]
    fn media_playlists_have_no_variant() {
        assert!(master_variant(&base(), MEDIA).is_none());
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
    async fn filtered_playlist_reports_the_shorter_duration() {
        let base = spawn_server(&[("/index.m3u8", PLAYLIST_TYPE, SPLICED)]).await;

        let info = fetch_and_process(&format!("{base}/index.m3u8"), true)
            .await
            .unwrap();

        let processed = info.processed_content.unwrap();
        assert!(!processed.contains("adid"));
        assert_eq!(processed.matches("#EXTINF:").count(), 6);

        /* 6 programme segments of 2s each; the 24s splice is gone. */
        let duration = info.duration.unwrap();
        assert!(
            (duration - 12.0).abs() < 0.01,
            "unexpected duration {duration}"
        );
    }

    /// Serves `routes` like [`spawn_server`], and reports each request line
    /// plus its headers as the request arrives.
    async fn spawn_recording_server(
        routes: &'static [(&'static str, &'static str, &'static str)],
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let sender = sender.clone();
                tokio::spawn(async move {
                    let mut request = [0u8; 2048];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or("/");
                    let (content_type, body) = routes
                        .iter()
                        .find(|(route, _, _)| *route == path)
                        .map_or(("text/plain", "#EXTM3U\n"), |(_, content_type, body)| {
                            (*content_type, *body)
                        });

                    let _ = sender.send(request);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });

        (format!("http://{addr}"), receiver)
    }

    #[tokio::test]
    async fn rule_headers_reach_the_playlist_request() {
        let (base, mut requests) =
            spawn_recording_server(&[("/index.m3u8", PLAYLIST_TYPE, HIGH_MEDIA)]).await;

        let headers = HashMap::from([
            ("User-Agent".to_owned(), "KazumiRule/9.0".to_owned()),
            (
                "Referer".to_owned(),
                "https://rule.example/play/1".to_owned(),
            ),
            ("Cookie".to_owned(), "session=secret".to_owned()),
        ]);

        let content =
            fetch_content_with_headers(&format!("{base}/index.m3u8"), false, Some(&headers))
                .await
                .unwrap();
        assert!(content.contains("seg1.ts"));

        let request = requests.recv().await.unwrap().to_ascii_lowercase();
        assert!(
            request.contains("user-agent: kazumirule/9.0"),
            "custom UA was not sent: {request}"
        );
        assert!(
            request.contains("referer: https://rule.example/play/1"),
            "custom referer was not sent: {request}"
        );
        assert!(
            !request.contains("cookie: session=secret"),
            "a non-allowlisted header was forwarded: {request}"
        );
    }

    #[tokio::test]
    async fn walking_a_master_playlist_keeps_the_rule_headers() {
        let (base, mut requests) = spawn_recording_server(&[
            ("/master.m3u8", PLAYLIST_TYPE, MASTER),
            ("/high/index.m3u8", PLAYLIST_TYPE, HIGH_MEDIA),
        ])
        .await;

        let headers = HashMap::from([("user-agent".to_owned(), "KazumiRule/10.0".to_owned())]);
        let content =
            fetch_content_with_headers(&format!("{base}/master.m3u8"), true, Some(&headers))
                .await
                .unwrap();
        assert!(content.contains(&format!("{base}/high/seg1.ts")));

        for _ in 0..2 {
            let request = requests.recv().await.unwrap().to_ascii_lowercase();
            assert!(
                request.contains("user-agent: kazumirule/10.0"),
                "a playlist request lost the rule UA: {request}"
            );
        }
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
