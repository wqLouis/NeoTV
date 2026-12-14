//! `NeoTV` backend: application wiring and the module tree.

mod api;
mod cache;
mod commands;
mod config;
mod error;
#[cfg(target_os = "linux")]
mod gst_check;
mod http;
#[cfg(target_os = "linux")]
mod linux_gpu;
pub mod media;
// Public so `tests/` and `examples/` can drive the same code the commands drive.
pub mod mods;
mod network;
mod speedtest;
mod storage;

use std::fs;

use log::{info, warn};
use tauri::Manager;
use tauri_plugin_log::{Target, TargetKind};

/// Directory under the app data dir that holds the on-disk HTTP cache.
const CACHE_DIR_NAME: &str = "cache";

/// Builds and runs the application.
///
/// # Panics
///
/// Panics if the webview or event loop cannot be started.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "linux")]
    linux_gpu::prepare();

    let builder = tauri::Builder::default()
        .plugin(logger())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init());

    // The Android probe's headless WebView. Registered only where it exists; on
    // desktop the sniffer opens a hidden window of its own instead.
    #[cfg(target_os = "android")]
    let builder = builder.plugin(mods::anime::probe_mobile::plugin());

    // The anime mod splices its own commands into this list; see
    // `mods::anime::commands::handler_commands!`.
    builder
        .invoke_handler(mods::anime::handler_commands!(
            commands::make_http_request,
            commands::fetch_url,
            commands::cache_clear,
            commands::cache_stats,
            commands::test_source_speed,
            commands::fetch_media_url,
            commands::fetch_hls_m3u8,
            commands::fetch_hls_segment,
            commands::estimate_hls_size,
            commands::preloader_set_workers,
            commands::preloader_stop,
            commands::preloader_stats,
            commands::preloader_set_max_cache_size,
            commands::history_get_all,
            commands::history_add,
            commands::history_remove,
            commands::history_clear,
            commands::favourites_get_all,
            commands::favourites_add,
            commands::favourites_remove,
            commands::favourites_clear,
            commands::pins_load,
            commands::pins_save,
            commands::speed_cache_load,
            commands::speed_cache_save,
            commands::speed_cache_clear_all,
            commands::get_network_id,
            #[cfg(target_os = "linux")]
            commands::get_gst_libav_status,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            commands::window_minimize,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            commands::window_maximize,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            commands::window_close,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            commands::window_is_maximized,
            commands::system_accent_color,
            commands::download_start,
            commands::download_list,
            commands::download_cancel,
            commands::download_resume,
            commands::download_remove,
            commands::download_directory,
            commands::download_set_directory,
        ))
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let cache_dir = app_data_dir.join(CACHE_DIR_NAME);

            if let Err(err) = fs::create_dir_all(&cache_dir) {
                warn!("Cannot create {}: {err}", cache_dir.display());
            }

            cache::init_cache_dir(cache_dir);
            tauri::async_runtime::spawn(cache::load_from_disk());

            app.manage(storage::Storage::new(app_data_dir.clone()));
            app.manage(storage::PinsStorage::new(app_data_dir.clone()));
            app.manage(storage::SpeedCacheStorage::new(app_data_dir));

            media::downloader::recover(app.handle().clone());

            if let Some(window) = app.get_webview_window("main") {
                info!("Window ready at {:?}", window.url());
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the NeoTV application");
}

/// Console logging while developing, plus a rotating file in the OS log dir.
fn logger() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_log::Builder::new()
        .targets([
            Target::new(TargetKind::Stdout),
            Target::new(TargetKind::LogDir { file_name: None }),
        ])
        .level(log_level())
        .build()
}

/// Debug builds keep everything; release builds log from `info` upwards.
fn log_level() -> log::LevelFilter {
    if cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    }
}
