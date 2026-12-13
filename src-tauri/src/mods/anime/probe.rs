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
#[cfg(desktop)]
use log::warn;
#[cfg(desktop)]
use url::Url;

use super::error::{AnimeError, AnimeResult};
use super::media;
use super::net;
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

/// The mobile pass: the same policy, run by the Android host.
///
/// The host is deliberately dumb — it creates the offscreen `WebView`, splices
/// the scripts in at document start and forwards what it sees. Which candidate
/// is the episode is decided here, by [`classify`], and so is the 25 s budget.
#[cfg(target_os = "android")]
async fn webview_pass(
    app: &tauri::AppHandle,
    rule: &KazumiRule,
    episode_url: &str,
) -> AnimeResult<MediaResolution> {
    let page_url = normalize_episode_url(&rule.base_url, episode_url);
    if page_url.is_empty() {
        return Err(AnimeError::bad_rule("episode URL is required"));
    }
    let headers = net::media_headers(rule, &page_url);
    super::probe_mobile::probe(app, rule, &page_url, headers).await
}

#[cfg(all(mobile, not(target_os = "android")))]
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
            // The sniffer already filtered, but the same policy runs here too:
            // both platforms must accept exactly the same URLs.
            if media && classify(Candidate::Request, &url, None) {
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

/// Where a candidate URL came from.
///
/// The distinction matters because only the injected scripts can see a body: a
/// playlist assembled in JavaScript, or one served without an extension, is
/// recognisable from `#EXTM3U` alone, while a request has to be judged on its
/// URL before anything has come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Candidate {
    /// A request the page made (the interception fast path).
    Request,
    /// A body the injected sniffer read and found to start with `#EXTM3U`.
    Playlist,
    /// A `video`/`source` element's `src`.
    Video,
    /// An embedded frame: never a stream by itself, only a place to look.
    Frame,
}

/// Ad hosts that must never resolve a probe (the same list Kazumi's Android
/// sniffer keeps).
pub const BLOCKED_HOSTS: &[&str] = &[
    "googleads",
    "googlesyndication.com",
    "adtrafficquality",
    "prestrain.html",
];

/// Response types that name a playlist without an extension.
const MEDIA_CONTENT_TYPES: &[&str] = &[
    "application/vnd.apple.mpegurl",
    "application/x-mpegurl",
    "video/mp4",
    "application/octet-stream",
];

/// What a `video`/`source` element must not be pointing at.
const NON_MEDIA_SUFFIXES: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".gif", ".webp", ".svg", ".css", ".js", ".html", ".htm", ".json",
    ".ico", ".woff", ".woff2", ".ttf",
];

/// Whether `url` is worth handing to the player, given where it was seen.
///
/// Both platforms go through this: the desktop sniffer's report and every
/// candidate the Android host forwards. `content_type` is the response's type
/// when the probe fetched the body itself (a rewritten document, a frame
/// retry); a plain intercepted request has nothing but its URL.
pub fn classify(source: Candidate, url: &str, content_type: Option<&str>) -> bool {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    // Only transport URLs can be played afterwards; `blob:` is the page's own
    // MediaSource buffer and cannot be fetched again outside it.
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    if BLOCKED_HOSTS.iter().any(|host| lower.contains(host)) {
        return false;
    }
    let path = lower.split(['?', '#']).next().unwrap_or(lower.as_str());
    // The shapes that are a stream whatever the response says.
    if path.ends_with(".m3u8") || path.ends_with(".mp4") {
        return true;
    }
    // Players that route the stream through a query parameter.
    if lower.contains("format=m3u8") || lower.contains("type=m3u8") {
        return true;
    }
    match source {
        // The script only reports a body it read and found to start with
        // `#EXTM3U`; the URL itself need not look like anything.
        Candidate::Playlist => true,
        // A media element's `src` is the stream, minus the obvious non-video.
        Candidate::Video => !NON_MEDIA_SUFFIXES
            .iter()
            .any(|suffix| path.ends_with(suffix)),
        // Without a body, only a type we already know can name a playlist, and
        // only for a URL that reads like one — an arbitrary octet-stream body
        // must never be taken for a stream.
        Candidate::Request => {
            let mime = content_type
                .unwrap_or_default()
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            MEDIA_CONTENT_TYPES.contains(&mime.as_str())
                && (path.contains(".m3u8") || path.contains(".mp4"))
        }
        Candidate::Frame => true,
    }
}

/// What the Android host is told to inject, per probe.
///
/// Two scripts, both of Kazumi's Android sniffer: the blob parser finds a
/// playlist whose URL was assembled in JavaScript or served without an
/// extension (the body starts with `#EXTM3U`), and the video-tag parser finds a
/// `video`/`source` element pointed straight at a file. They run at document
/// start — the host splices them into the HTML it fetches — because a page's
/// own player bootstrap has usually requested its playlist before
/// `onPageFinished` could inject anything.
pub fn android_scripts(token: &str) -> Vec<String> {
    // The placeholder becomes a quoted JavaScript string literal.
    let token = format!("\"{token}\"");
    vec![format!("{HEADER}{BLOB_PARSER}{VIDEO_PARSER}{NUDGE}")
        .replace("__ANIME_PROBE_TOKEN__", &token)]
}

/// The prelude every script shares: the bridge handle, the token, and a guard
/// that keeps a second injection (page start, a re-used document) from hooking
/// `fetch` twice.
const HEADER: &str = r#"
(function () {
  var TOKEN = "__ANIME_PROBE_TOKEN__";
  if (window.__neotvProbeToken === TOKEN) return;
  window.__neotvProbeToken = TOKEN;
  var bridge = window.NeoTVProbe;
  function log(message) {
    try { if (bridge && bridge.log) bridge.log(String(message)); } catch (err) {}
  }
  function report(url, trusted) {
    if (!url) return;
    try {
      var absolute = new URL(String(url), location.href).href;
      if (/^(about|data|blob):/i.test(absolute)) return;
      if (bridge && bridge.report) bridge.report(TOKEN, absolute, !!trusted);
    } catch (err) {}
  }
  log('sniffer loaded: ' + location.href);
"#;

/// Kazumi's blob parser: a playlist built in JavaScript never becomes a request
/// worth intercepting, but its body is unmistakable.
const BLOB_PARSER: &str = r#"
  var fetchMethods = new WeakMap();
  var originalFetch = window.fetch;
  if (originalFetch) {
    window.fetch = function (input, init) {
      var method = String((init && init.method) || (input && input.method) || 'GET').toUpperCase();
      return originalFetch.apply(window, arguments).then(function (response) {
        fetchMethods.set(response, method);
        return response;
      });
    };
  }
  var originalText = window.Response.prototype.text;
  window.Response.prototype.text = function () {
    var response = this;
    return new Promise(function (resolve, reject) {
      originalText.call(response).then(function (text) {
        resolve(text);
        try {
          if (text.trim().startsWith('#EXTM3U')) {
            log('playlist body via fetch ' + (fetchMethods.get(response) || 'GET'));
            report(response.url, true);
          }
        } catch (err) {}
      }).catch(reject);
    });
  };
  var originalOpen = window.XMLHttpRequest.prototype.open;
  window.XMLHttpRequest.prototype.open = function () {
    var request = this;
    var args = arguments;
    request.addEventListener('load', function () {
      try {
        var text = request.responseText;
        if (text && text.trim().startsWith('#EXTM3U')) {
          log('playlist body via xhr');
          report(request.responseURL || args[1], true);
        }
      } catch (err) {}
    });
    return originalOpen.apply(request, args);
  };
"#;

/// Kazumi's video-tag parser: a `video` element pointed straight at a file.
const VIDEO_PARSER: &str = r#"
  var observer = null;
  function hit(url) {
    if (!url || url.indexOf('blob:') === 0 || url.indexOf('googleads') >= 0) return false;
    report(url, false);
    if (observer) {
      try { observer.disconnect(); } catch (err) {}
      observer = null;
    }
    return true;
  }
  function processNode(node) {
    try {
      if (!node || node.nodeType !== 1) return;
      if (node.tagName === 'SOURCE') {
        hit(node.getAttribute('src'));
        return;
      }
      var sources = node.querySelectorAll ? node.querySelectorAll('source[src]') : [];
      for (var i = 0; i < sources.length; i++) {
        if (hit(sources[i].getAttribute('src'))) return;
      }
      if (node.getAttribute) hit(node.getAttribute('src'));
    } catch (err) {}
  }
  function scan(root) {
    try {
      if (!root || !root.querySelectorAll) return;
      var videos = root.querySelectorAll('video');
      for (var i = 0; i < videos.length; i++) processNode(videos[i]);
    } catch (err) {}
  }
  function start() {
    try {
      if (observer || !document.body) return;
      scan(document);
      observer = new MutationObserver(function (records) {
        for (var i = 0; i < records.length; i++) {
          var added = records[i].addedNodes || [];
          for (var j = 0; j < added.length; j++) processNode(added[j]);
        }
      });
      observer.observe(document.body, { childList: true, subtree: true });
      log('video tag parser watching ' + location.href);
    } catch (err) {}
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start, { once: true });
  } else {
    start();
  }
"#;

/// Some players only start their bootstrap from a click or a `play()`.
const NUDGE: &str = r#"
  function nudge() {
    try {
      var media = document.querySelectorAll('video, audio');
      for (var i = 0; i < media.length; i++) {
        try {
          media[i].muted = true;
          var played = media[i].play();
          if (played && played.catch) played.catch(function () {});
        } catch (err) {}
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
})();
"#;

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
    #[test]
    fn classifies_streams_by_shape_and_source() {
        use Candidate::{Frame, Playlist, Request, Video};
        assert!(classify(Request, "https://h/a.m3u8", None));
        assert!(classify(Request, "https://h/a.mp4?token=1#t=2", None));
        assert!(classify(Request, "https://h/play?format=m3u8", None));
        // An extension-less playlist is only trusted when the script read the body.
        assert!(!classify(Request, "https://h/api/play?id=1", None));
        assert!(classify(Playlist, "https://h/api/play?id=1", None));
        // A type alone never rescues an unrelated URL.
        assert!(!classify(
            Request,
            "https://h/api/play?id=1",
            Some("application/octet-stream")
        ));
        assert!(classify(
            Request,
            "https://h/live/index.m3u8/play",
            Some("application/vnd.apple.mpegurl")
        ));
        // Ad hosts and non-transport URLs never resolve a probe.
        assert!(!classify(Request, "https://googleads.example/a.m3u8", None));
        assert!(!classify(Playlist, "blob:https://h/1234", None));
        // Elements and frames are their own sources.
        assert!(classify(Video, "https://h/media/stream", None));
        assert!(!classify(Video, "https://h/poster.jpg", None));
        assert!(classify(Frame, "https://h/iframe/1", None));
    }

    #[test]
    fn android_scripts_carry_the_token_and_both_parsers() {
        let scripts = android_scripts("abc123");
        assert_eq!(scripts.len(), 1);
        let script = &scripts[0];
        assert!(script.contains("\"abc123\""), "token missing");
        assert!(!script.contains("__ANIME_PROBE_TOKEN__"));
        for needle in [
            "#EXTM3U",
            "MutationObserver",
            "NeoTVProbe",
            "XMLHttpRequest",
            "fetch",
        ] {
            assert!(script.contains(needle), "missing {needle}");
        }
    }
}
