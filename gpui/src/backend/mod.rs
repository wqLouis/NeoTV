//! Native backend ported from the Tauri build.
//!
//! The same modules own HTTP, caching, persistence, speed testing, HLS
//! processing, offline downloads and the Kazumi-compatible anime mod. Only the
//! Tauri command adapters are gone: the GPUI application calls these modules
//! directly, and [`paths`] replaces the `AppHandle` path lookups.

pub mod api;
pub mod cache;
pub mod config;
pub mod error;
pub mod http;
pub mod media;
pub mod mods;
pub mod network;
pub mod paths;
pub mod speedtest;
pub mod storage;

use std::path::PathBuf;
use std::sync::OnceLock;

/// The process-wide Tokio runtime for HTTP, HLS and download tasks. GPUI has
/// its own foreground/background executors; backend futures are polled from
/// GPUI while this runtime's context is entered so reqwest, timers and Task
/// spawning all resolve against one reactor.
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("neotv-backend")
            .build()
            .expect("failed to create backend Tokio runtime")
    })
}

/// Spawn a detached task on the backend runtime.
pub fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime().spawn(future)
}

/// Run a future on the backend runtime when the caller is not already inside
/// it (for example a GPUI background task doing one backend operation).
pub async fn run<F>(future: F) -> F::Output
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    let handle = runtime().handle().clone();
    handle.spawn(future).await.expect("backend task panicked")
}

/// Initialise the process-wide data directory and load the disk cache.
pub fn init(app_data_dir: PathBuf) {
    let cache_dir = app_data_dir.join("cache");
    if let Err(err) = std::fs::create_dir_all(&cache_dir) {
        log::warn!("Cannot create {}: {err}", cache_dir.display());
    }
    paths::init_app_data(app_data_dir);
    cache::init_cache_dir(cache_dir);
    spawn(cache::load_from_disk());
}
