//! Tauri command surface.
//!
//! Each command is a thin adapter: it validates the IPC payload, delegates to a
//! module that owns the behaviour, and converts the outcome into the serialised
//! shapes the webview expects.

use base64::prelude::{Engine as _, BASE64_STANDARD};
use bytes::Bytes;
use log::warn;
use std::collections::HashMap;
use std::time::Duration;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use tauri::WebviewWindow;
use tauri::{AppHandle, State};
use tokio::time::timeout;

use crate::api::{self, HttpRequestOptions, HttpResponse};
use crate::cache::{self, CacheStats, SpeedTestResult};
use crate::error::{AppError, HttpError};
use crate::http;
use crate::media::downloader::{self, DownloadItem, DownloadRequest};
use crate::media::m3u8::{self, MediaInfo};
use crate::media::preloader::PRELOADER;
use crate::network;
use crate::speedtest;
use crate::storage::{
    self, FavouriteItem, HistoryItem, PinnedFilter, PinsStorage, SpeedCacheStorage,
};

/// API responses are cached for two hours. The catalogues behind them (douban
/// charts, AppleCMS search indexes) change on the scale of hours, and a viewer
/// who opens the app in the evening should not pay for the same list twice —
/// ten minutes meant almost every launch re-fetched the discover page.
const API_CACHE_TTL_SECS: u64 = 7_200;
/// Assets have no lifetime at all: a zero TTL means "immortal", so a poster
/// stays cached until the disk tier fills up and the LRU prune evicts it — the
/// oldest last use goes first. Covers are the bulk of the bytes an app launch
/// would otherwise re-download, and a clock must never throw them away.
const IMMORTAL_CACHE_TTL_SECS: u64 = 0;
/// Upper bound for a response that is worth caching.
const MAX_CACHED_BODY_BYTES: usize = 5 * 1024 * 1024;
/// Hard ceiling on a whole command. The per-request deadline is the real limit;
/// this only exists so a request that ignores it (a stalled resolver, a timer
/// that never fires) still answers the webview instead of leaving the call
/// pending forever — which the UI can only show as an endless spinner.
const COMMAND_DEADLINE: Duration = Duration::from_secs(150);
/// Images are small and hot; never let one hold a card open for longer.
const ASSET_DEADLINE: Duration = Duration::from_secs(30);

/// Renders a backend error as the message commands report to the webview.
fn ipc_message(err: AppError) -> String {
    HttpError::from(err).into_message()
}

// ---------------------------------------------------------------------------
// Window controls
// ---------------------------------------------------------------------------

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub fn window_minimize(window: WebviewWindow) {
    let _ = window.minimize();
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub fn window_maximize(window: WebviewWindow) {
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
    } else {
        let _ = window.maximize();
    }
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub fn window_close(window: WebviewWindow) {
    let _ = window.close();
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[tauri::command]
pub fn window_is_maximized(window: WebviewWindow) -> bool {
    window.is_maximized().unwrap_or(false)
}

// ---------------------------------------------------------------------------
// HTTP proxying
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn make_http_request(options: HttpRequestOptions) -> Result<HttpResponse, HttpError> {
    let url = options.url.clone();
    /* The cache key is the URL, so only a bodiless `GET` may be served from it:
    anything else would have to be keyed on its payload too. */
    let cacheable = is_cacheable_request(&options);

    if cacheable {
        if let Some(cached) = cache::get(&url).await {
            if let Some(body) = cached.text() {
                return Ok(HttpResponse::cached(body.to_owned()));
            }
        }
    }

    let response = match timeout(COMMAND_DEADLINE, api::http_request(options)).await {
        Ok(Ok(response)) => response,
        Ok(Err(err)) => {
            warn!("HTTP request failed ({url}): {err}");
            return Err(HttpError::from(err));
        }
        Err(_) => {
            warn!("HTTP request exceeded {COMMAND_DEADLINE:?} ({url})");
            return Err(AppError::Timeout.into());
        }
    };

    let content_type = response
        .headers
        .get("content-type")
        .cloned()
        .unwrap_or_default();

    /* A cached answer is replayed as `200`, so only a `200` may be stored — and
    never a stream: media is fetched whole and would bloat both tiers. */
    let is_stream = content_type.starts_with("video/") || content_type.starts_with("audio/");
    if cacheable
        && response.status == 200
        && !is_stream
        && response.body.len() < MAX_CACHED_BODY_BYTES
    {
        let body = Bytes::from(response.body.clone());
        cache::set(&url, body, content_type, API_CACHE_TTL_SECS).await;
    }

    Ok(response)
}

/// Whether a request may be answered from — and stored in — the URL-keyed cache.
///
/// The caller may opt out (`cache: false`) when it validates the payload itself:
/// a refusal served as `200` would otherwise sit in both tiers for two hours.
fn is_cacheable_request(options: &HttpRequestOptions) -> bool {
    options.cache
        && options
            .method
            .as_deref()
            .is_none_or(|method| method.eq_ignore_ascii_case("GET"))
}

/// Fetches an image (or any asset) and returns it either as a `data:` URL or as
/// plain text.
#[tauri::command]
pub async fn fetch_url(url: String, referer: Option<String>) -> Result<String, String> {
    if let Some(cached) = cache::get(&url).await {
        return Ok(cached.data_url());
    }

    let (data, content_type) = timeout(ASSET_DEADLINE, http::fetch_bytes(&url, referer.as_deref()))
        .await
        .map_err(|_| "request timed out".to_owned())?
        .map_err(ipc_message)?;

    cache::set(
        &url,
        data.clone(),
        content_type.clone(),
        IMMORTAL_CACHE_TTL_SECS,
    )
    .await;

    if content_type.starts_with("image/") {
        Ok(data_url(&content_type, &data))
    } else {
        String::from_utf8(data.to_vec()).map_err(|err| format!("UTF-8 error: {err}"))
    }
}

fn data_url(content_type: &str, data: &[u8]) -> String {
    format!(
        "data:{content_type};base64,{}",
        BASE64_STANDARD.encode(data)
    )
}

// ---------------------------------------------------------------------------
// HLS
// ---------------------------------------------------------------------------

/// The caller's headers when there are any.
///
/// An empty map means the same thing as no map: the player always sends the
/// prop, so an unset one must not turn off the prefetcher.
fn custom_headers(headers: Option<HashMap<String, String>>) -> Option<HashMap<String, String>> {
    headers.filter(|headers| !headers.is_empty())
}

#[tauri::command]
pub async fn fetch_media_url(
    url: String,
    ad_filtering: Option<bool>,
    headers: Option<HashMap<String, String>>,
) -> Result<MediaInfo, String> {
    let ad_filtering = ad_filtering.unwrap_or(true);

    let info = match custom_headers(headers) {
        Some(headers) => {
            m3u8::fetch_and_process_with_headers(&url, ad_filtering, Some(&headers)).await
        }
        None => m3u8::fetch_and_process(&url, ad_filtering).await,
    };

    info.map_err(ipc_message)
}

#[tauri::command]
pub async fn fetch_hls_m3u8(
    url: String,
    ad_filtering: Option<bool>,
    headers: Option<HashMap<String, String>>,
) -> Result<String, String> {
    let headers = custom_headers(headers);
    let content =
        m3u8::fetch_content_with_headers(&url, ad_filtering.unwrap_or(true), headers.as_ref())
            .await
            .map_err(ipc_message)?;

    // The prefetcher's cache and workers are keyed by URL alone, so they cannot
    // carry a rule's headers: those streams are fetched on demand, uncached.
    if headers.is_none() {
        PRELOADER.start(&content, &url).await;
    }

    Ok(content)
}

#[tauri::command]
pub async fn fetch_hls_segment(
    url: String,
    headers: Option<HashMap<String, String>>,
) -> Result<Vec<u8>, String> {
    let data = match custom_headers(headers) {
        Some(headers) => m3u8::fetch_segment_with_headers(&url, Some(&headers)).await,
        None => PRELOADER.get_or_fetch(&url).await,
    }
    .map_err(ipc_message)?;

    Ok(data.to_vec())
}

/// Estimates the total byte size of an HLS playlist without downloading media.
///
/// Resolves a master playlist to its highest-bandwidth variant if needed, then
/// probes a representative middle segment via `HEAD` / 1-byte `Range` and scales
/// by the segment count. Falls back to `BANDWIDTH * duration / 8`, or a
/// conservative bitrate estimate from total `#EXTINF` duration.
#[tauri::command]
pub async fn estimate_hls_size(
    url: String,
    headers: Option<HashMap<String, String>>,
) -> Result<Option<u64>, String> {
    let headers = custom_headers(headers);
    let (mut text, _) = http::fetch_text_with_headers(&url, None, headers.as_ref())
        .await
        .map_err(ipc_message)?;
    let mut base = url::Url::parse(&url).map_err(|err| err.to_string())?;
    let mut master_bandwidth: Option<u64> = None;

    if text.contains("#EXT-X-STREAM-INF") {
        let mut best_bw: u64 = 0;
        let mut best_uri: Option<String> = None;
        let mut pending_bw: Option<u64> = None;

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                pending_bw = attrs
                    .split(',')
                    .find_map(|part| {
                        let part = part.trim();
                        part.strip_prefix("BANDWIDTH=")
                            .or_else(|| part.strip_prefix("AVERAGE-BANDWIDTH="))
                    })
                    .and_then(|val| val.trim().parse::<u64>().ok())
                    .or(Some(0));
            } else if !line.starts_with('#') {
                if let Some(bw) = pending_bw.take() {
                    if best_uri.is_none() || bw > best_bw {
                        best_bw = bw;
                        best_uri = Some(line.to_owned());
                    }
                }
            }
        }

        if let Some(uri) = best_uri {
            if best_bw > 0 {
                master_bandwidth = Some(best_bw);
            }
            if let Ok(resolved) = base.join(&uri) {
                if let Ok((sub_text, _)) =
                    http::fetch_text_with_headers(resolved.as_str(), None, headers.as_ref()).await
                {
                    text = sub_text;
                    base = resolved;
                }
            }
        }
    }

    let mut total_duration = 0.0_f64;
    let mut segments: Vec<String> = Vec::new();

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            if let Some(dur_str) = rest.split(',').next() {
                if let Ok(dur) = dur_str.trim().parse::<f64>() {
                    if dur.is_finite() && dur > 0.0 {
                        total_duration += dur;
                    }
                }
            }
        } else if !line.starts_with('#') {
            if let Ok(resolved) = base.join(line) {
                segments.push(resolved.into());
            }
        }
    }

    if !segments.is_empty() {
        let mid = &segments[segments.len() / 2];
        if let Some(seg_bytes) = http::probe_content_length(mid, None, headers.as_ref()).await {
            return Ok(Some(seg_bytes.saturating_mul(segments.len() as u64)));
        }
    }

    if let Some(bw) = master_bandwidth {
        if total_duration > 0.0 {
            return Ok(Some(((bw as f64 / 8.0) * total_duration) as u64));
        }
    }

    if total_duration > 0.0 {
        // Fallback: ~200 KB/s (~1.6 Mbps), typical for 720p/1080p HLS VOD.
        return Ok(Some((total_duration * 204_800.0) as u64));
    }

    Ok(None)
}

#[tauri::command]
pub fn preloader_set_workers(count: usize) {
    PRELOADER.set_worker_count(count);
}

#[tauri::command]
pub async fn preloader_stop() {
    PRELOADER.stop().await;
}

/// `(cached segments, cached bytes)`.
#[tauri::command]
pub fn preloader_stats() -> (usize, usize) {
    PRELOADER.stats()
}

#[tauri::command]
pub fn preloader_set_max_cache_size(bytes: u64) {
    PRELOADER.set_max_cache_size(bytes);
}

// ---------------------------------------------------------------------------
// Offline downloads
// ---------------------------------------------------------------------------

/// Starts downloading a playlist into the viewer's video folder.
#[tauri::command]
pub fn download_start(app: AppHandle, request: DownloadRequest) -> DownloadItem {
    downloader::start(app, request)
}

/// Every download: the ones running now, then the files already on disk.
#[tauri::command]
pub async fn download_list(app: AppHandle) -> Vec<DownloadItem> {
    downloader::list(&app).await
}

#[tauri::command]
pub fn download_cancel(id: String) -> Result<(), String> {
    downloader::cancel(&id)
}

#[tauri::command]
pub fn download_resume(app: AppHandle, id: String) -> Result<DownloadItem, String> {
    downloader::resume(app, &id)
}

#[tauri::command]
pub async fn download_remove(app: AppHandle, id: String) -> Result<(), String> {
    downloader::remove(&app, &id).await
}

/// The folder downloads land in, so a UI can reveal it — and the default it
/// falls back to, so the settings row can offer that fallback only when it means
/// something.
#[tauri::command]
pub fn download_directory(app: AppHandle) -> downloader::DownloadFolder {
    downloader::folder(&app)
}

/// Picks the folder new downloads are written to. `None` restores the platform
/// default; the current folder is returned either way.
#[tauri::command]
pub fn download_set_directory(app: AppHandle, path: Option<String>) -> Result<String, String> {
    downloader::set_directory(&app, path.as_deref())
}

// ---------------------------------------------------------------------------
// Cache management
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn cache_clear() {
    cache::clear_all().await;
}

#[tauri::command]
pub async fn cache_stats() -> CacheStats {
    cache::stats().await
}

// ---------------------------------------------------------------------------
// Source speed tests
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn test_source_speed(source_id: String, custom_url: Option<String>) -> SpeedTestResult {
    speedtest::probe(source_id, custom_url).await
}

#[tauri::command]
pub fn speed_cache_load(
    network_id: String,
    storage: State<'_, SpeedCacheStorage>,
) -> Vec<SpeedTestResult> {
    let results = storage.load(&network_id);
    for result in &results {
        cache::speed_set(&result.source_id, result.clone());
    }
    results
}

#[tauri::command]
pub fn speed_cache_save(network_id: String, storage: State<'_, SpeedCacheStorage>) {
    storage.save(&network_id, &cache::speed_all());
}

#[tauri::command]
pub fn speed_cache_clear_all(storage: State<'_, SpeedCacheStorage>) {
    storage.clear_all();
    cache::speed_clear();
}

#[tauri::command]
pub fn pins_load(storage: State<'_, PinsStorage>) -> Vec<PinnedFilter> {
    storage.load()
}

#[tauri::command]
pub fn pins_save(items: Vec<PinnedFilter>, storage: State<'_, PinsStorage>) {
    storage.save(items);
}

#[tauri::command]
pub async fn get_network_id() -> String {
    network::id().await
}

// ---------------------------------------------------------------------------
// Platform appearance
// ---------------------------------------------------------------------------

/// Accent colour the operating system uses for selection, as `#rrggbb`.
///
/// Best effort: `None` when the platform exposes no such setting or the query
/// fails, in which case the app keeps its own amber accent.
#[tauri::command]
pub fn system_accent_color() -> Option<String> {
    platform_accent()
}

#[cfg(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "windows",
    target_os = "android",
    test
))]
fn to_hex(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(target_os = "macos")]
fn platform_accent() -> Option<String> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleHighlightColor"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.split_whitespace();
    let r: f32 = parts.next()?.parse().ok()?;
    let g: f32 = parts.next()?.parse().ok()?;
    let b: f32 = parts.next()?.parse().ok()?;
    Some(to_hex(
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
    ))
}

#[cfg(target_os = "linux")]
fn platform_accent() -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "accent-color"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&output.stdout)
        .trim()
        .trim_matches('\'')
        .to_lowercase();
    let rgb = match name.as_str() {
        "blue" => (0x35, 0x84, 0xe4),
        "teal" => (0x21, 0x90, 0xa4),
        "green" => (0x3a, 0x94, 0x4a),
        "yellow" => (0xc4, 0xa0, 0x00),
        "orange" => (0xe6, 0x61, 0x00),
        "red" => (0xe0, 0x1b, 0x24),
        "pink" => (0xd5, 0x61, 0x99),
        "purple" => (0x91, 0x41, 0xac),
        "slate" => (0x6f, 0x83, 0x96),
        _ => return None,
    };
    Some(to_hex(rgb.0, rgb.1, rgb.2))
}

#[cfg(target_os = "windows")]
fn platform_accent() -> Option<String> {
    use std::process::Command;

    let output = Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
            "/v",
            "AccentColorMenu",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let raw = text.split("REG_DWORD").nth(1)?.trim().to_owned();
    let value = u32::from_str_radix(raw.trim_start_matches("0x"), 16).ok()?;
    // Stored as ABGR.
    let (a, b, g, r) = (
        (value >> 24) & 0xff,
        (value >> 16) & 0xff,
        (value >> 8) & 0xff,
        value & 0xff,
    );
    if a == 0 {
        return None;
    }
    Some(to_hex(r as u8, g as u8, b as u8))
}

/// `#rrggbb` from an Android `ARGB` colour, or `None` when it carries no alpha
/// (the value is unset).
#[cfg(any(target_os = "android", test))]
fn argb_to_hex(argb: u32) -> Option<String> {
    let (a, r, g, b) = (
        (argb >> 24) & 0xff,
        (argb >> 16) & 0xff,
        (argb >> 8) & 0xff,
        argb & 0xff,
    );
    if a == 0 {
        return None;
    }
    Some(to_hex(r as u8, g as u8, b as u8))
}

/// Android 12 (API 31) replaced the accent with the Material You palette, which
/// is a framework resource rather than a setting: `android.R.color.system_accent1_500`.
///
/// Read through the JVM instead of `android.R` (a Rust build has no generated
/// resource ids): `Resources.getSystem()` needs no activity context, so the call
/// is safe from the IPC worker thread, and every failure — no target, no JVM,
/// pre-12 device, OEM without the palette, a pending Java exception — falls back
/// to `None`. The whole read is caught: a panic inside a command would leave the
/// webview awaiting an answer that never comes.
#[cfg(target_os = "android")]
fn platform_accent() -> Option<String> {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    use jni::{jni_sig, jni_str, JValue, JValueOwned, JavaVM};

    catch_unwind(AssertUnwindSafe(|| {
        let context = ndk_context::android_context();
        // Safety: the runtime installed this handle before any command ran.
        let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };

        let argb = vm
            .attach_current_thread(|env| -> Result<Option<u32>, jni::errors::Error> {
                let resources_class = env.find_class(jni_str!("android/content/res/Resources"))?;
                let resources = match env.call_static_method(
                    &resources_class,
                    jni_str!("getSystem"),
                    jni_sig!("()Landroid/content/res/Resources;"),
                    &[],
                )? {
                    JValueOwned::Object(resources) => resources,
                    _ => return Ok(None),
                };

                let name = env.new_string("system_accent1_500")?;
                let kind = env.new_string("color")?;
                let package = env.new_string("android")?;
                let id = env
                    .call_method(
                        &resources,
                        jni_str!("getIdentifier"),
                        jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I"),
                        &[
                            JValue::Object(&name),
                            JValue::Object(&kind),
                            JValue::Object(&package),
                        ],
                    )?
                    .i()?;
                if id == 0 {
                    // Pre-12 framework resource set.
                    return Ok(None);
                }

                let argb = env
                    .call_method(
                        &resources,
                        jni_str!("getColor"),
                        jni_sig!("(I)I"),
                        &[JValue::Int(id)],
                    )?
                    .i()?;

                Ok(Some(argb as u32))
            })
            .ok()
            .flatten()?;

        argb_to_hex(argb)
    }))
    .ok()
    .flatten()
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "windows",
    target_os = "android"
)))]
fn platform_accent() -> Option<String> {
    // iOS exposes no accent colour an app can read.
    None
}

// ---------------------------------------------------------------------------
// History
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn history_get_all(state: State<'_, storage::Storage>) -> Vec<HistoryItem> {
    state.history_get_all()
}

#[tauri::command]
pub fn history_add(item: HistoryItem, state: State<'_, storage::Storage>) {
    state.history_add(item);
}

#[tauri::command]
pub fn history_remove(
    id: String,
    source: String,
    episode: Option<String>,
    state: State<'_, storage::Storage>,
) {
    state.history_remove(&id, &source, episode.as_deref());
}

#[tauri::command]
pub fn history_clear(state: State<'_, storage::Storage>) {
    state.history_clear();
}

// ---------------------------------------------------------------------------
// Favourites
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn favourites_get_all(state: State<'_, storage::Storage>) -> Vec<FavouriteItem> {
    state.favourites_get_all()
}

#[tauri::command]
pub fn favourites_add(item: FavouriteItem, state: State<'_, storage::Storage>) {
    state.favourites_add(item);
}

#[tauri::command]
pub fn favourites_remove(
    id: String,
    source: String,
    episode: Option<String>,
    state: State<'_, storage::Storage>,
) {
    state.favourites_remove(&id, &source, episode.as_deref());
}

#[tauri::command]
pub fn favourites_clear(state: State<'_, storage::Storage>) {
    state.favourites_clear();
}

// ---------------------------------------------------------------------------
// Linux playback support
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn get_gst_libav_status() -> crate::gst_check::GstLibavInfo {
    crate::gst_check::status().await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serves one media playlist plus the segment it names, for the prefetcher.
    async fn spawn_playlist_server() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        const PLAYLIST: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n\
                                #EXTINF:4,\nseg1.ts\n#EXT-X-ENDLIST";

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut request = [0u8; 2048];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or("/");

                    let (content_type, body): (&str, &[u8]) = if path == "/index.m3u8" {
                        ("application/vnd.apple.mpegurl", PLAYLIST.as_bytes())
                    } else {
                        ("video/mp2t", &[0u8; 188])
                    };

                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                });
            }
        });

        format!("http://{addr}")
    }

    #[tokio::test]
    async fn playlist_headers_decide_whether_the_prefetcher_runs() {
        let base = spawn_playlist_server().await;
        let playlist = format!("{base}/index.m3u8");
        let segment = format!("{base}/seg1.ts");

        PRELOADER.stop().await;

        /* With headers the playlist is still fetched, but its segments are not
        prefetched: the prefetcher cannot send the rule's UA and referer. */
        let headers = HashMap::from([
            ("user-agent".to_owned(), "KazumiRule/9.0".to_owned()),
            (
                "referer".to_owned(),
                "https://rule.example/play/1".to_owned(),
            ),
        ]);
        let content = fetch_hls_m3u8(playlist.clone(), Some(false), Some(headers))
            .await
            .unwrap();
        assert!(content.contains("seg1.ts"));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(
            PRELOADER.get_segment(&segment).is_none(),
            "a header-bound playlist was prefetched"
        );

        /* Without them, the prefetcher runs exactly as it did before. */
        let content = fetch_hls_m3u8(playlist, Some(false), None).await.unwrap();
        assert!(content.contains("seg1.ts"));

        for _ in 0..100 {
            if PRELOADER.get_segment(&segment).is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            PRELOADER.get_segment(&segment).is_some(),
            "the prefetcher did not start for a headerless playlist"
        );

        PRELOADER.stop().await;
    }

    #[test]
    fn argb_colours_lose_their_alpha() {
        assert_eq!(argb_to_hex(0xff1a73e8).as_deref(), Some("#1a73e8"));
        assert_eq!(argb_to_hex(0xffffffff).as_deref(), Some("#ffffff"));
    }

    #[test]
    fn an_unset_colour_is_ignored() {
        // `getColor` on a missing resource answers 0, which must not become black.
        assert_eq!(argb_to_hex(0), None);
        assert_eq!(argb_to_hex(0x00ff0000), None);
    }

    fn request(method: Option<&str>) -> HttpRequestOptions {
        HttpRequestOptions {
            url: "https://api.example/vod".to_owned(),
            method: method.map(str::to_owned),
            headers: None,
            body: None,
            timeout_secs: None,
            cache: true,
        }
    }

    #[test]
    fn only_bodiless_gets_may_use_the_url_keyed_cache() {
        assert!(is_cacheable_request(&request(None)));
        assert!(is_cacheable_request(&request(Some("GET"))));
        assert!(is_cacheable_request(&request(Some("get"))));

        for method in ["POST", "PUT", "PATCH", "DELETE", "HEAD"] {
            assert!(
                !is_cacheable_request(&request(Some(method))),
                "{method} must not be cached under its URL"
            );
        }
    }

    #[test]
    fn a_caller_that_validates_the_payload_can_refuse_the_cache() {
        let mut options = request(Some("GET"));
        options.cache = false;

        assert!(!is_cacheable_request(&options));
    }
}
