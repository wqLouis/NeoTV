//! Live smoke test for the offline downloader: start a real HLS episode,
//! watch progress for a few seconds, cancel, clean up, exit.
//!
//! ```sh
//! cargo run --example download_smoke
//! ```

use std::collections::BTreeMap;
use std::time::Duration;

use neotv_lib::media::downloader::{self, DownloadRequest, DownloadState};
use tauri::Manager;

const PLAYLIST: &str = "https://v.baofeng9.com/video/zangsongdefuliliandierji/3f96dc3b5e08/index.m3u8";

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
            }

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                println!("DIR {}", downloader::directory(&handle).display());
                let playlist = std::env::args()
                    .nth(1)
                    .unwrap_or_else(|| PLAYLIST.to_owned());
                let item = downloader::start(
                    handle.clone(),
                    DownloadRequest {
                        url: playlist,
                        title: "smoke-test".to_owned(),
                        source: Some("bfzy".to_owned()),
                        cover: None,
                        episode: Some("第01集".to_owned()),
                        headers: BTreeMap::new(),
                    },
                );
                println!("START {} {:?}", item.id, item.state);

                let mut cancelled = false;
                for _ in 0..120 {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let Some(current) = downloader::list(&handle)
                        .await
                        .into_iter()
                        .find(|entry| entry.id == item.id)
                    else {
                        println!("MISSING from list");
                        handle.exit(2);
                        return;
                    };

                    println!(
                        "STATE {:?} progress={:.1}% segments={}/{} size={}",
                        current.state,
                        current.progress * 100.0,
                        current.segments_done,
                        current.segments_total,
                        current.size
                    );

                    match current.state {
                        DownloadState::Completed => {
                            println!("DONE path={} size={}", current.path, current.size);
                            let _ = downloader::remove(&handle, &current.id).await;
                            handle.exit(0);
                            return;
                        }
                        DownloadState::Failed => {
                            println!("FAILED {}", current.error.unwrap_or_default());
                            let _ = downloader::remove(&handle, &current.id).await;
                            handle.exit(1);
                            return;
                        }
                        DownloadState::Downloading if !cancelled => {
                            cancelled = true;
                            println!("CANCEL after {:.1}%", current.progress * 100.0);
                            let _ = downloader::cancel(&current.id);
                        }
                        DownloadState::Cancelled => {
                            println!("CANCELLED ok");
                            let _ = downloader::remove(&handle, &current.id).await;
                            handle.exit(0);
                            return;
                        }
                        _ => {}
                    }
                }

                println!("TIMEOUT");
                let _ = downloader::cancel(&item.id);
                handle.exit(3);
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run the download smoke test");
}
