//! Tauri command surface.
//!
//! Each command is a thin adapter: it validates the IPC payload, delegates to a
//! module that owns the behaviour, and converts the outcome into the serialised
//! shapes the webview expects.

use base64::prelude::{Engine as _, BASE64_STANDARD};
use bytes::Bytes;
use tauri::{State, WebviewWindow};

use crate::api::{self, HttpRequestOptions, HttpResponse};
use crate::cache::{self, CacheStats, SpeedTestResult};
use crate::error::{AppError, HttpError};
use crate::http;
use crate::m3u8::{self, MediaInfo};
use crate::network;
use crate::preloader::PRELOADER;
use crate::speedtest;
use crate::storage::{self, FavouriteItem, HistoryItem, SpeedCacheStorage};

/// API responses are cheap to reproduce, so they are cached briefly.
const API_CACHE_TTL_SECS: u64 = 600;
/// Images and other static assets live longer.
const ASSET_CACHE_TTL_SECS: u64 = 3600;
/// Upper bound for a response that is worth caching.
const MAX_CACHED_BODY_BYTES: usize = 5 * 1024 * 1024;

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

    if let Some(cached) = cache::get(&url).await {
        if let Some(body) = cached.text() {
            return Ok(HttpResponse::cached(body.to_owned()));
        }
    }

    let response = api::http_request(options).await.map_err(HttpError::from)?;

    let content_type = response
        .headers
        .get("content-type")
        .cloned()
        .unwrap_or_default();

    let is_stream = content_type.starts_with("video/") || content_type.starts_with("audio/");
    if !is_stream && response.body.len() < MAX_CACHED_BODY_BYTES {
        let body = Bytes::from(response.body.clone());
        cache::set(&url, body, content_type, API_CACHE_TTL_SECS).await;
    }

    Ok(response)
}

/// Fetches an image (or any asset) and returns it either as a `data:` URL or as
/// plain text.
#[tauri::command]
pub async fn fetch_url(url: String, referer: Option<String>) -> Result<String, String> {
    if let Some(cached) = cache::get(&url).await {
        return Ok(data_url(&cached.content_type, &cached.data));
    }

    let (data, content_type) = http::fetch_bytes(&url, referer.as_deref())
        .await
        .map_err(ipc_message)?;

    cache::set(
        &url,
        data.clone(),
        content_type.clone(),
        ASSET_CACHE_TTL_SECS,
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

#[tauri::command]
pub async fn fetch_media_url(url: String, ad_filtering: Option<bool>) -> Result<MediaInfo, String> {
    m3u8::fetch_and_process(&url, ad_filtering.unwrap_or(true))
        .await
        .map_err(ipc_message)
}

#[tauri::command]
pub async fn fetch_hls_m3u8(url: String, ad_filtering: Option<bool>) -> Result<String, String> {
    let content = m3u8::fetch_content(&url, ad_filtering.unwrap_or(true))
        .await
        .map_err(ipc_message)?;

    PRELOADER.start(&content, &url).await;

    Ok(content)
}

#[tauri::command]
pub async fn fetch_hls_segment(url: String) -> Result<Vec<u8>, String> {
    PRELOADER
        .get_or_fetch(&url)
        .await
        .map(|data| data.to_vec())
        .map_err(ipc_message)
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
pub async fn get_network_id() -> String {
    network::id().await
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
