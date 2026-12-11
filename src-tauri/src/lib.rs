//! `NeoTV` backend: application wiring and the module tree.

mod api;
mod cache;
mod commands;
mod config;
mod error;
#[cfg(target_os = "linux")]
mod gst_check;
mod http;
mod m3u8;
mod network;
mod preloader;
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
    prepare_linux_webview();

    tauri::Builder::default()
        .plugin(logger())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_os::init())
        .invoke_handler(tauri::generate_handler![
            commands::make_http_request,
            commands::fetch_url,
            commands::cache_clear,
            commands::cache_stats,
            commands::test_source_speed,
            commands::fetch_media_url,
            commands::fetch_hls_m3u8,
            commands::fetch_hls_segment,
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
            commands::system_accent_color
        ])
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

/// Works around the blank white window produced by WebKitGTK on NVIDIA
/// proprietary drivers, and enables HLS playback through GStreamer.
#[cfg(target_os = "linux")]
fn prepare_linux_webview() {
    /*
     * Auto-detect NVIDIA + session type, but let users override on the command
     * line when frames stall: `--disable-dmabuf-renderer` forces the shared
     * memory path, `--disable-nv-explicit-sync` is the Wayland counterpart.
     * Both are sessions where backdrop-filter becomes very expensive, which is
     * what the UI's lean paint profile compensates for.
     */
    let args: Vec<String> = std::env::args().collect();
    let force_dmabuf = args.iter().any(|arg| arg == "--disable-dmabuf-renderer");
    let force_nv_sync = args.iter().any(|arg| arg == "--disable-nv-explicit-sync");
    let keep_dmabuf = args.iter().any(|arg| arg == "--keep-dmabuf");

    if keep_dmabuf {
        /*
         * Opt out of the automatic workaround: the NVIDIA GPU keeps the DMABUF
         * path (hardware frames, no copy). On Hyprland this can hit the missing
         * acquire-point protocol error, so it is an explicit choice.
         */
        info!("DMABUF renderer kept (--keep-dmabuf); no NVIDIA workaround applied");
    } else {
        webkit2gtk_nvidia_quirk::apply_workaround_with_options(
            webkit2gtk_nvidia_quirk::ApplyWorkaroundOptions::default()
                .force_disable_dmabuf(force_dmabuf)
                .force_disable_nv_explicit_sync(force_nv_sync),
        );
    }

    info!(
        "GPU workaround applied: {:?} (dmabuf renderer disabled: {:?}, NVIDIA explicit sync disabled: {:?})",
        webkit2gtk_nvidia_quirk::needs_workaround(),
        std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").ok(),
        std::env::var("__NV_DISABLE_EXPLICIT_SYNC").ok()
    );

    // SAFETY: called before any other thread reads the environment.
    unsafe {
        std::env::set_var("WEBKIT_GST_ENABLE_HLS_SUPPORT", "1");
    }
}
