//! The invisible webview media sniffer.
//!
//! Most Kazumi rules need JavaScript to reach the playlist: the play page embeds
//! a cloud-parse iframe and the `m3u8` only exists after that page runs its own
//! player bootstrap. The probe therefore:
//!
//! 1. runs the cheap static pass first ([`super::media::resolve_static`]);
//! 2. creates an invisible, undecorated, non-focusable `WebviewWindow` labelled
//!    `anime-probe-<token>` at the episode URL;
//! 3. injects a sniffer into every frame that hooks `fetch`,
//!    `XMLHttpRequest.open`, `HTMLMediaElement.src` and polls resource timing /
//!    `video`/`source` elements for `.m3u8`/`.mp4`;
//! 4. waits for the sniffer to emit `anime-probe-<token>` with the media URL,
//!    or for the timeout, and always closes the window.
//!
//! On mobile the window is provided by the app's own Android host
//! ([`super::probe_mobile`]): the same scripts, the same URL policy and the same
//! budget, executed in a headless `WebView` the Kotlin side owns.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use log::debug;

use super::error::{AnimeError, AnimeResult};
use super::media;
use super::schema::{KazumiRule, MediaResolution};
use super::urls::normalize_episode_url;

/// How long a probe waits for the page to request media.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(25);

/// One token per probe, unique to the process.
pub fn new_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}{count:04x}")
}

/// The event the sniffer emits; the token keeps concurrent probes apart.
pub fn report_event(token: &str) -> String {
    format!("anime-probe-{token}")
}

/// Extracts `(url, media)` from an event payload (`{"url":"...","media":true}`).
///
/// `media` is false for the diagnostics stream (every request the page made);
/// only the first media URL resolves the probe.
pub fn parse_report(payload: &str) -> Option<(String, bool)> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let url = value.get("url")?.as_str()?.trim();
    if url.is_empty() {
        None
    } else {
        let media = value
            .get("media")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        Some((url.to_owned(), media))
    }
}

/// Static pass, then a webview sniffer.
///
/// The native GPUI build has no embedded webview, so rules whose playlist only
/// exists after page JavaScript report [`AnimeError::webview_required`] through
/// the player's recovery UI, exactly as the desktop build did when a probe
/// could not run.
pub async fn resolve(rule: &KazumiRule, episode_url: &str) -> AnimeResult<MediaResolution> {
    match media::resolve_static(rule, episode_url).await {
        Ok(resolution) => return Ok(resolution),
        Err(err) if err.code == super::error::WEBVIEW_REQUIRED => {
            debug!(
                "anime: static pass found nothing for {episode_url}, probing unavailable in native build"
            );
        }
        Err(err) => return Err(err),
    }

    Err(AnimeError::webview_required(
        "this rule needs an embedded browser to sniff its playback stream",
    ))
}

#[allow(dead_code)]
fn _kept_url_policy(rule: &KazumiRule, episode_url: &str) -> String {
    normalize_episode_url(&rule.base_url, episode_url)
}
