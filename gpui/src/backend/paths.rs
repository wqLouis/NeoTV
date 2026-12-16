//! Process-wide application paths.
//!
//! The Tauri build obtained these from `AppHandle::path()`. The native build
//! resolves them once at startup and exposes the same directory roles.

use std::path::PathBuf;
use std::sync::OnceLock;

static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Platform data directory, e.g. `~/.local/share/neotv` on Linux.
pub fn default_app_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("neotv")
}

pub fn init_app_data(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = APP_DATA_DIR.set(dir);
}

pub fn app_data_dir() -> PathBuf {
    APP_DATA_DIR
        .get()
        .cloned()
        .unwrap_or_else(default_app_data_dir)
}

/// Configuration lives beside the data, matching the Tauri layout closely
/// enough that existing user files keep being found.
pub fn app_config_dir() -> PathBuf {
    app_data_dir()
}

pub fn video_dir() -> Option<PathBuf> {
    dirs::video_dir()
}
