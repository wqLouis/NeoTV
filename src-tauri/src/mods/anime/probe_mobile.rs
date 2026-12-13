//! The Android half of the webview sniffer: a host, not a sniffer.
//!
//! Rust owns the sniffer here exactly as it does for the desktop
//! `WebviewWindow` pass ([`super::probe`]): the injected scripts, the URL
//! policy, the ad blocklist and the 25 s budget all live in Rust. Android only
//! contributes the one thing Rust cannot reach — a headless `WebView` that has
//! to be built on the UI thread — through a Tauri mobile plugin with three
//! commands:
//!
//! * `start`     creates (once) or reuses the offscreen view, installs the
//!   scripts we hand it, and resolves as soon as the page is loading;
//! * `loadFrame` loads one URL as a document of its own: the second attempt for
//!   play pages that mount their player in a cross-origin iframe;
//! * `stop`      blanks the page and forgets the probe, keeping the view warm.
//!
//! Observations travel back on an `ipc::Channel`, the documented mobile
//! streaming path (`plugin::mobile::register_channel` on the Rust side,
//! `sendChannelData` on the Kotlin side): one JSON object per candidate, each
//! carrying the probe token, so a late request from a page we already stopped
//! is dropped instead of being attributed to the next episode.
//!
//! The host is deliberately policy-free; see [`super::probe::classify`] for what
//! a candidate has to be.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use log::{debug, warn};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};

use super::error::{AnimeError, AnimeResult};
use super::probe::{self, Candidate};
use super::schema::{KazumiRule, MediaResolution};

/// The plugin name the Kotlin class is registered under.
const PLUGIN_NAME: &str = "anime-probe";
/// Android registers the plugin by the app id and the class in its own package.
const APP_ID: &str = "com.neotv.app";
const PLUGIN_CLASS: &str = "AnimeProbePlugin";

/// The frame retry, at the halfway mark of the budget: a second document needs
/// time to run its own bootstrap and still report before the 25 s are gone.
const FRAME_DELAY: Duration = Duration::from_secs(10);

/// One observation from the host.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    #[serde(default)]
    token: String,
    /// `candidate` or `failed`.
    #[serde(default)]
    event: String,
    #[serde(default)]
    url: String,
    /// `request`, `playlist`, `video` or `frame`; see [`Candidate`].
    #[serde(default)]
    source: String,
    #[serde(default)]
    content_type: Option<String>,
    #[serde(default)]
    message: String,
}

impl Event {
    fn source(&self) -> Candidate {
        match self.source.as_str() {
            "playlist" => Candidate::Playlist,
            "video" => Candidate::Video,
            "frame" => Candidate::Frame,
            _ => Candidate::Request,
        }
    }
}

/// The outcome of one probe.
enum Outcome {
    Media { url: String, playlist: bool },
    Failed(String),
}

/// Where a probe is registered while it runs.
///
/// `PluginHandle` and `Channel` are both `Send + Sync`, so the whole host can be
/// managed by Tauri and used from any async task; the map is keyed by token so
/// two probes can never read each other's events.
pub struct ProbeHost {
    handle: PluginHandle<Wry>,
    channel: Channel<Value>,
    pending: Arc<Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<Event>>>>,
}

impl ProbeHost {
    fn new(handle: PluginHandle<Wry>) -> Self {
        let pending: Arc<Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<Event>>>> =
            Arc::default();
        let events = pending.clone();
        // One channel for the whole session, not one per probe: the mobile
        // channel registry never forgets an id, so a per-probe channel would
        // accumulate one live closure per episode for as long as the app runs.
        let channel = Channel::new(move |body: InvokeResponseBody| {
            let InvokeResponseBody::Json(json) = body else {
                return Ok(());
            };
            let Ok(event) = serde_json::from_str::<Event>(&json) else {
                debug!("anime: android probe sent an unreadable event: {json}");
                return Ok(());
            };
            let sender = events
                .lock()
                .ok()
                .and_then(|pending| pending.get(&event.token).cloned());
            match sender {
                // A probe that already finished, or a page we stopped: dropped
                // by token, which is what keeps a late request from resolving
                // the next episode.
                None => debug!(
                    "anime: android probe dropped a stale event for {}",
                    event.token
                ),
                Some(sender) => {
                    let _ = sender.send(event);
                }
            }
            Ok(())
        });
        Self {
            handle,
            channel,
            pending,
        }
    }
}

/// The Tauri plugin Android registers; on desktop it is inert.
pub fn plugin() -> TauriPlugin<Wry> {
    Builder::<Wry, ()>::new(PLUGIN_NAME)
        .setup(|app, api| {
            let handle = api
                .register_android_plugin(APP_ID, PLUGIN_CLASS)
                .map_err(|err| format!("cannot register the Android probe plugin: {err}"))?;
            app.manage(ProbeHost::new(handle));
            debug!("anime: android probe plugin registered");
            Ok(())
        })
        .build()
}

/// Runs one probe and returns what the page asked for.
pub async fn probe(
    app: &AppHandle,
    rule: &KazumiRule,
    page_url: &str,
    headers: BTreeMap<String, String>,
) -> AnimeResult<MediaResolution> {
    let Some(host) = app.try_state::<ProbeHost>() else {
        return Err(AnimeError::unsupported(
            "the Android probe plugin is not loaded in this build",
        ));
    };
    // Clone out of the managed state so nothing is borrowed across an await.
    let handle = host.handle.clone();
    let channel = host.channel.clone();
    let pending = host.pending.clone();

    let token = probe::new_token();
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    if let Ok(mut map) = pending.lock() {
        map.insert(token.clone(), sender);
    }

    let start = json!({
        "token": token,
        "url": page_url,
        "userAgent": rule.effective_user_agent(),
        "referer": rule.effective_referer(),
        "scripts": probe::android_scripts(&token),
        "timeoutMs": probe::PROBE_TIMEOUT.as_millis() as u64,
        "channel": channel,
    });
    if let Err(err) = handle
        .run_mobile_plugin_async::<Value>("start", start)
        .await
    {
        forget(&pending, &token);
        return Err(
            AnimeError::unsupported("cannot start the Android webview probe")
                .with_details(err.to_string()),
        );
    }

    debug!("anime: probing {page_url} in the Android webview (token {token})");

    let mut seen: u64 = 0;
    let mut frames: Vec<String> = Vec::new();
    let mut frame_attempted = false;
    let frame_at = tokio::time::Instant::now() + FRAME_DELAY;
    let mut outcome: Option<Outcome> = None;

    let within_budget = tokio::time::timeout(probe::PROBE_TIMEOUT, async {
        loop {
            if outcome.is_some() {
                return;
            }
            let frame_sleep = if frame_attempted {
                // A far future: the arm stays present but can never fire.
                tokio::time::sleep(Duration::from_secs(86_400))
            } else {
                tokio::time::sleep_until(frame_at)
            };
            tokio::pin!(frame_sleep);

            tokio::select! {
                event = receiver.recv() => {
                    let Some(event) = event else {
                        outcome = Some(Outcome::Failed("解析进程意外结束".to_owned()));
                        return;
                    };
                    if event.event == "failed" {
                        outcome = Some(Outcome::Failed(event.message));
                        return;
                    }
                    if event.source() == Candidate::Frame {
                        // Not a stream: the second attempt Rust may spend later.
                        if frames.len() < MAX_FRAMES && !frames.contains(&event.url) {
                            debug!("anime: probe saw frame {}", event.url);
                            frames.push(event.url);
                        }
                        continue;
                    }
                    seen += 1;
                    if probe::classify(event.source(), &event.url, event.content_type.as_deref()) {
                        debug!("anime: android probe reported {}", event.url);
                        outcome = Some(Outcome::Media {
                            playlist: event.source() == Candidate::Playlist,
                            url: event.url,
                        });
                        return;
                    }
                }
                _ = &mut frame_sleep, if !frame_attempted => {
                    frame_attempted = true;
                    if let Some(frame) = frames.first().cloned() {
                        debug!("anime: probe retrying inside frame {frame}");
                        load_frame(&handle, &token, &frame).await;
                    } else {
                        debug!("anime: no frame reported at {}s", FRAME_DELAY.as_secs());
                    }
                }
            }
        }
    })
    .await;

    // Stop before the outcome is read, and whatever the outcome is: the view is
    // blanked and the token forgotten, so nothing can report into the next probe.
    stop(&handle, &token).await;
    forget(&pending, &token);

    if within_budget.is_err() {
        debug!(
            "anime: probe timed out after {seen} requests and {} frames",
            frames.len()
        );
    }
    let counts = format!("已查看 {seen} 个请求 / {} 个内嵌页面", frames.len());

    match outcome {
        Some(Outcome::Media { url, playlist }) => {
            let mut resolution = MediaResolution::new(url, "webview", headers, page_url);
            // A `#EXTM3U` body names an HLS playlist even when its URL has no
            // extension, and the player has to know which one it is.
            if playlist {
                resolution.kind = "hls".to_owned();
            }
            Ok(resolution)
        }
        Some(Outcome::Failed(message)) => Err(AnimeError::unsupported(message)),
        None => Err(AnimeError::timeout(format!(
            "未在 {} 秒内看到视频流（{counts}）",
            probe::PROBE_TIMEOUT.as_secs()
        ))),
    }
}

/// Frames worth trying; a page with more than this is an ad farm.
const MAX_FRAMES: usize = 4;

fn forget(
    pending: &Arc<Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<Event>>>>,
    token: &str,
) {
    if let Ok(mut map) = pending.lock() {
        map.remove(token);
    }
}

async fn load_frame(handle: &PluginHandle<Wry>, token: &str, url: &str) {
    let payload = json!({ "token": token, "url": url });
    if let Err(err) = handle
        .run_mobile_plugin_async::<Value>("loadFrame", payload)
        .await
    {
        warn!("anime: cannot load probe frame {url}: {err}");
    }
}

/// Blanks the probe page and forgets the token; the view itself stays warm.
async fn stop(handle: &PluginHandle<Wry>, token: &str) {
    let payload = json!({ "token": token });
    if let Err(err) = handle
        .run_mobile_plugin_async::<Value>("stop", payload)
        .await
    {
        warn!("anime: cannot stop the Android probe: {err}");
    }
}
