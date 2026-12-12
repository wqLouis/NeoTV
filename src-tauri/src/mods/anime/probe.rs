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
//! On mobile there is no such window, so the probe degrades to
//! [`super::error::UNSUPPORTED`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use log::debug;
#[cfg(desktop)]
use log::warn;
#[cfg(desktop)]
use url::Url;

use super::error::{AnimeError, AnimeResult};
use super::schema::{KazumiRule, MediaResolution};
#[cfg(desktop)]
use super::urls::normalize_episode_url;
use super::media;
#[cfg(desktop)]
use super::net;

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

/// Static pass, then (desktop only) the webview sniffer.
pub async fn resolve(
    app: &tauri::AppHandle,
    rule: &KazumiRule,
    episode_url: &str,
) -> AnimeResult<MediaResolution> {
    match media::resolve_static(rule, episode_url).await {
        Ok(resolution) => return Ok(resolution),
        Err(err) if err.code == super::error::WEBVIEW_REQUIRED => {
            debug!("anime: static pass found nothing for {episode_url}, probing");
        }
        Err(err) => return Err(err),
    }

    webview_pass(app, rule, episode_url).await
}

#[cfg(mobile)]
async fn webview_pass(
    _app: &tauri::AppHandle,
    _rule: &KazumiRule,
    _episode_url: &str,
) -> AnimeResult<MediaResolution> {
    Err(AnimeError::unsupported(
        "media probing needs a desktop webview; this build cannot sniff playback URLs",
    ))
}

#[cfg(desktop)]
async fn webview_pass(
    app: &tauri::AppHandle,
    rule: &KazumiRule,
    episode_url: &str,
) -> AnimeResult<MediaResolution> {
    use tauri::{Listener, WebviewUrl, WebviewWindowBuilder};

    let page_url = normalize_episode_url(&rule.base_url, episode_url);
    if page_url.is_empty() {
        return Err(AnimeError::bad_rule("episode URL is required"));
    }
    let parsed = Url::parse(&page_url).map_err(|err| {
        AnimeError::bad_rule(format!("invalid episode URL: {page_url}"))
            .with_details(err.to_string())
    })?;

    let token = new_token();
    let event_name = report_event(&token);
    // Off by default. Some WebKitGTK builds throttle timers and resource
    // loading of a hidden webview, so `NEOTV_ANIME_PROBE_VISIBLE=1` is the
    // support switch that keeps the (small) probe window on screen.
    let visible = std::env::var_os("NEOTV_ANIME_PROBE_VISIBLE").is_some();
    // Events instead of an app command: remote pages may emit, but a custom
    // command would make Tauri require an app ACL manifest for every command in
    // the app (breaking local invokes). `core:default` already allows emits.
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let listener = app.listen(event_name.clone(), move |event| {
        if let Some((url, media)) = parse_report(event.payload()) {
            if media {
                debug!("anime: probe reported {url}");
                let _ = sender.send(url);
            } else {
                debug!("anime: probe saw {url}");
            }
        }
    });
    let label = format!("anime-probe-{token}");
    let headers = net::media_headers(rule, &page_url);

    let window = WebviewWindowBuilder::new(app, label.clone(), WebviewUrl::External(parsed))
        .title("anime probe")
        // Cloud-parse players branch on the UA; a bare WebKitGTK UA is treated
        // as an unsupported browser and never boots its player.
        .user_agent(rule.effective_user_agent())
        .visible(visible)
        .decorations(false)
        .skip_taskbar(true)
        .focused(false)
        .resizable(false)
        .shadow(false)
        .inner_size(480.0, 270.0)
        .initialization_script_for_all_frames(sniffer_script(&token))
        .on_page_load(|_window, payload| {
            debug!("anime: probe page {:?} {}", payload.event(), payload.url());
        })
        .build()
        .map_err(|err| {
            app.unlisten(listener);
            AnimeError::unsupported("cannot open the probe webview").with_details(err.to_string())
        })?;

    debug!("anime: probing {page_url} in {label} (visible={visible})");

    let outcome = tokio::time::timeout(PROBE_TIMEOUT, receiver.recv()).await;

    // Always close the window and forget the listener, whatever happened.
    if let Err(err) = window.close() {
        warn!("anime: cannot close probe window {label}: {err}");
    }
    app.unlisten(listener);

    match outcome {
        Ok(Some(url)) => Ok(MediaResolution::new(url, "webview", headers, &page_url)),
        _ => Err(AnimeError::timeout(format!(
            "no media request observed within {}s on {page_url}",
            PROBE_TIMEOUT.as_secs()
        ))),
    }
}

/// The sniffer injected into every frame of the probe window.
pub fn sniffer_script(token: &str) -> String {
    SNIFFER.replace("__ANIME_EVENT__", &report_event(token))
}

const SNIFFER: &str = r#"
(function () {
  var EVENT = "__ANIME_EVENT__";
  var reported = false;
  var isTop = window === window.top;
  var sawCount = 0;
  try { window.__animeSniffer = 1; } catch (err) {}

  function isMedia(value) {
    try {
      var path = String(value).split('#')[0].split('?')[0].toLowerCase();
      return /\.m3u8$/.test(path) || /\.mp4$/.test(path);
    } catch (err) { return false; }
  }

  function absolute(value) {
    try { return new URL(String(value), location.href).href; }
    catch (err) { return String(value); }
  }

  // Tauri injects its IPC bootstrap into the main frame only, so a sniffer in
  // a cross-origin iframe cannot emit. It relays the URL to the top frame,
  // which owns the event.
  function deliver(url, media) {
    if (!isTop) {
      try { window.top.postMessage({ __animeProbe: 1, url: url, media: media }, '*'); } catch (err) {}
      return;
    }
    var invokeFn = window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke;
    if (invokeFn) {
      try {
        invokeFn('plugin:event|emit', {
          event: EVENT,
          payload: { url: url, media: media }
        });
      } catch (err) {}
    }
  }

  if (isTop) {
    try {
      window.addEventListener('message', function (event) {
        var data = event && event.data;
        if (data && data.__animeProbe && data.url) accept(data.url, !!data.media);
      }, false);
    } catch (err) {}
  }

  function accept(url, media) {
    if (!url) return;
    if (!media) { deliver(url, false); return; }
    if (reported) return;
    reported = true;
    deliver(url, true);
  }

  function report(value) {
    if (!value) return;
    var url = absolute(value);
    // The app's own IPC transport is a fetch too; never let it feed back.
    if (/^(ipc|asset|tauri|about|data|blob):/i.test(url)) return;
    if (!isMedia(url)) {
      // Diagnostics only: a few non-media requests prove the page is alive and
      // never resolve a probe. Capped so an image-heavy page cannot flood IPC.
      if (sawCount++ < 8) accept(url, false);
      return;
    }
    accept(url, true);
  }

  try {
    var originalFetch = window.fetch;
    if (originalFetch) {
      window.fetch = function (input) {
        try { report(input && input.url ? input.url : input); } catch (err) {}
        return originalFetch.apply(this, arguments);
      };
    }
  } catch (err) {}

  try {
    var originalOpen = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (method, url) {
      try { report(url); } catch (err) {}
      return originalOpen.apply(this, arguments);
    };
  } catch (err) {}

  try {
    var mediaDescriptor = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'src');
    if (mediaDescriptor && mediaDescriptor.set) {
      Object.defineProperty(HTMLMediaElement.prototype, 'src', {
        configurable: true,
        get: mediaDescriptor.get,
        set: function (value) { try { report(value); } catch (err) {} return mediaDescriptor.set.call(this, value); }
      });
    }
  } catch (err) {}

  try {
    var sourceDescriptor = Object.getOwnPropertyDescriptor(HTMLSourceElement.prototype, 'src');
    if (sourceDescriptor && sourceDescriptor.set) {
      Object.defineProperty(HTMLSourceElement.prototype, 'src', {
        configurable: true,
        get: sourceDescriptor.get,
        set: function (value) { try { report(value); } catch (err) {} return sourceDescriptor.set.call(this, value); }
      });
    }
  } catch (err) {}

  try {
    document.addEventListener('loadstart', function (event) {
      var target = event.target;
      if (target && (target.currentSrc || target.src)) report(target.currentSrc || target.src);
    }, true);
  } catch (err) {}

  // Heartbeat: proves the sniffer was injected and IPC reaches the app even
  // when the page itself makes no media request.
  if (isTop) deliver('sniffer-ready', false);

  // Some players only start their bootstrap from a click or from play().
  // Nudging is harmless in an invisible probe and makes those rules work.
  function nudge() {
    try {
      var media = document.querySelectorAll('video, audio');
      for (var i = 0; i < media.length; i++) {
        try { media[i].muted = true; var played = media[i].play(); if (played && played.catch) played.catch(function () {}); } catch (err) {}
      }
      var targets = document.querySelectorAll('.artplayer, .art-video-player, [class*="player"]');
      for (var j = 0; j < targets.length; j++) {
        try { targets[j].click(); } catch (err) {}
      }
      var center = document.elementFromPoint(window.innerWidth / 2, window.innerHeight / 2);
      if (center) center.click();
    } catch (err) {}
  }
  setTimeout(nudge, 2500);
  setTimeout(nudge, 6000);
  setTimeout(nudge, 12000);

  setInterval(function () {
    try {
      if (window.performance && performance.getEntriesByType) {
        var entries = performance.getEntriesByType('resource');
        for (var i = 0; i < entries.length; i++) report(entries[i].name);
      }
      var nodes = document.querySelectorAll('video, source');
      for (var j = 0; j < nodes.length; j++) report(nodes[j].currentSrc || nodes[j].src);
    } catch (err) {}
  }, 500);
})();
"#;

#[cfg(test)]
mod tests {
    use super::super::schema::is_hls;
    use super::*;

    #[test]
    fn tokens_are_unique_and_prefixed() {
        let first = new_token();
        let second = new_token();
        assert_ne!(first, second);
        assert!(first.len() >= 8);
    }

    #[test]
    fn reports_parse_the_event_payload() {
        assert_eq!(
            parse_report(r#"{"url":"https://cdn.example/a.m3u8","media":true}"#),
            Some(("https://cdn.example/a.m3u8".to_owned(), true))
        );
        assert_eq!(
            parse_report(r#"{"url":"https://cdn.example/api","media":false}"#),
            Some(("https://cdn.example/api".to_owned(), false))
        );
        assert_eq!(parse_report(r#"{"url":"  "}"#), None);
        assert_eq!(parse_report("not json"), None);
    }

    #[test]
    fn sniffer_script_embeds_the_event_and_hooks() {
        let script = sniffer_script("abc123");
        assert!(script.contains("anime-probe-abc123"));
        assert!(!script.contains("__ANIME_EVENT__"));
        for needle in [
            "plugin:event|emit",
            "XMLHttpRequest",
            "fetch",
            "m3u8",
            "mp4",
        ] {
            assert!(script.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn classifies() {
        assert!(is_hls("https://h/a.m3u8"));
        assert!(!is_hls("https://h/a.mp4"));
    }
}
