//! End-to-end check for the anime mod's invisible-webview media probe.
//!
//! `anime_cli probe` cannot exercise the sniffer because an example is not a
//! Tauri application. This harness is: it boots the real app context, installs
//! the AGE rule from the test fixtures, runs the probe, prints the resolution
//! and exits.
//!
//! ```sh
//! cargo run --example anime_probe_live -- https://www.agedm.io/play/20260029/1/1
//! ```
//!
//! The rule store is restored afterwards (the AGE rule is removed when this run
//! installed it).

use std::sync::atomic::{AtomicBool, Ordering};

use neotv_lib::mods::anime::probe;
use neotv_lib::mods::anime::schema::KazumiRule;
use neotv_lib::mods::anime::store;
use tauri::Manager;
use tauri_plugin_log::{Target, TargetKind};

/// Whether this run added the AGE rule (and should therefore remove it again).
static ADDED_RULE: AtomicBool = AtomicBool::new(false);

const DEFAULT_EPISODE: &str = "https://www.agedm.io/play/20260029/1/1";

fn main() {
    let episode = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_EPISODE.to_owned());

    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([Target::new(TargetKind::Stdout)])
                .level(log::LevelFilter::Debug)
                .build(),
        )
        .setup(move |app| {
            // The config declares the app window; this run only needs the
            // invisible probe, so keep it out of the way.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
            }

            let store = store::store(app.handle())?;
            if store.rule("age").is_none() {
                let rule: KazumiRule =
                    serde_json::from_str(include_str!("../tests/fixtures/anime/AGE.json"))?;
                store.save_rule(rule, None)?;
                ADDED_RULE.store(true, Ordering::SeqCst);
            }
            let rule = store.rule("age").expect("AGE rule installed").rule;

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                // Let the event loop finish setup before building a window.
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;

                println!("PROBE_START {episode}");
                let outcome = probe::resolve(&handle, &rule, &episode).await;

                if ADDED_RULE.swap(false, Ordering::SeqCst) {
                    if let Ok(store) = store::store(&handle) {
                        let _ = store.delete_rule("age");
                    }
                }

                match outcome {
                    Ok(resolution) => {
                        println!("PROBE_RESULT ok=true");
                        println!("{}", serde_json::to_string_pretty(&resolution).unwrap());
                        handle.exit(0);
                    }
                    Err(error) => {
                        println!("PROBE_RESULT ok=false");
                        println!("{error:?}");
                        handle.exit(1);
                    }
                }
            });

            // Hard stop so a wedged webview does not hang a terminal.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(75)).await;
                eprintln!("PROBE_RESULT ok=false\nerror: harness timeout");
                handle.exit(2);
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run the probe harness");
}
