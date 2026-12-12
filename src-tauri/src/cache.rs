//! Two-level HTTP cache: an in-memory weighted cache backed by `MessagePack`
//! files on disk.
//!
//! The memory tier is [`moka::sync::Cache`], a sharded concurrent cache with
//! O(1) admission/eviction, byte-weighted capacity limits and per-entry TTLs.
//!
//! Disk files are named after the `SHA-256` of the URL, which keeps names short
//! and filesystem-safe, and are written atomically.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::prelude::{Engine as _, BASE64_STANDARD};
use bytes::Bytes;
use log::{debug, info, warn};
use moka::policy::Expiry;
use moka::sync::Cache;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::AppError;

/// Byte budget for the in-memory tier.
const MEMORY_BUDGET_BYTES: u64 = 50 * 1024 * 1024;
/// Default lifetime of a speed-test result.
const SPEED_TTL: Duration = Duration::from_mins(30);
/// Extension of on-disk cache entries.
const DISK_EXTENSION: &str = "rmp";
/// Size cap for the on-disk tier.
const MAX_DISK_BYTES: u64 = 512 * 1024 * 1024;
/// What a prune pass trims the disk tier back to, so it does not run on every
/// insert once the cache is full.
const PRUNE_TARGET_BYTES: u64 = MAX_DISK_BYTES / 10 * 9;

static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Bytes this process believes the disk tier holds. An estimate used only to
/// decide when a prune is worth a directory scan; the scan is authoritative.
static DISK_BYTES: AtomicU64 = AtomicU64::new(0);
/// Whether the first (scan-everything) prune has run.
static PRUNED_ONCE: AtomicU64 = AtomicU64::new(0);
/// Serialises prune passes so two writers cannot trim the same files.
static PRUNE_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

/// A cached HTTP response. The same representation is used in memory and on
/// disk (as `MessagePack`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry {
    /// Key this entry was stored under. Persisted as well, so a disk file can be
    /// read back without decoding its name.
    url: String,
    content_type: String,
    cached_at: u64,
    ttl_secs: u64,
    data: Bytes,
}

impl CacheEntry {
    fn new(url: &str, data: Bytes, content_type: String, ttl_secs: u64, cached_at: u64) -> Self {
        Self {
            url: url.to_owned(),
            content_type,
            cached_at,
            ttl_secs,
            data,
        }
    }

    /// The body as a `data:` URL, which is how images reach the webview.
    pub fn data_url(&self) -> String {
        format!(
            "data:{};base64,{}",
            self.content_type,
            BASE64_STANDARD.encode(&self.data)
        )
    }

    /// The body as text, when it is valid UTF-8.
    pub fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.data).ok()
    }

    /// Lifetime left before the entry goes stale, if any.
    fn remaining_ttl(&self, now: u64) -> Option<u64> {
        let expires_at = self.cached_at.saturating_add(self.ttl_secs);
        (expires_at > now).then(|| expires_at - now)
    }

    /// Keeps only the lifetime that is left, or `None` once the entry is stale.
    fn refreshed(self, now: u64) -> Option<Self> {
        Some(Self {
            ttl_secs: self.remaining_ttl(now)?,
            ..self
        })
    }
}

/// Per-entry TTL: the lifetime travels with the value, so one cache can serve
/// callers that need different lifetimes.
struct EntryExpiry;

impl Expiry<String, Arc<CacheEntry>> for EntryExpiry {
    fn expire_after_create(
        &self,
        _key: &String,
        value: &Arc<CacheEntry>,
        _created_at: Instant,
    ) -> Option<Duration> {
        Some(Duration::from_secs(value.ttl_secs.max(1)))
    }

    fn expire_after_update(
        &self,
        _key: &String,
        value: &Arc<CacheEntry>,
        _updated_at: Instant,
        _current: Option<Duration>,
    ) -> Option<Duration> {
        Some(Duration::from_secs(value.ttl_secs.max(1)))
    }
}

static MEMORY: LazyLock<Cache<String, Arc<CacheEntry>>> = LazyLock::new(|| {
    Cache::builder()
        .weigher(|_key: &String, entry: &Arc<CacheEntry>| -> u32 {
            entry.data.len().clamp(1, u32::MAX as usize) as u32
        })
        .max_capacity(MEMORY_BUDGET_BYTES)
        .expire_after(EntryExpiry)
        .build()
});

/// Seconds since the Unix epoch, or `0` if the clock is before it.
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Points the disk tier at `dir`. Called once from Tauri's setup hook.
pub fn init_cache_dir(dir: PathBuf) {
    let _ = CACHE_DIR.set(dir);
}

fn cache_dir() -> PathBuf {
    CACHE_DIR.get().cloned().unwrap_or_else(|| {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("neotv_cache")
    })
}

/// File name for a URL: the SHA-256 digest keeps names short and safe.
fn file_for(url: &str) -> PathBuf {
    let digest = Sha256::digest(url.as_bytes());
    cache_dir().join(format!("{}.{DISK_EXTENSION}", hex::encode(digest)))
}

// ---------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub total: u64,
    pub hit_rate: f64,
    pub mem_count: usize,
    pub mem_size: usize,
    pub disk_count: usize,
    pub disk_size: usize,
}

pub fn reset_stats() {
    HITS.store(0, Ordering::Relaxed);
    MISSES.store(0, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// Lookup / insertion
// ---------------------------------------------------------------------------

/// Returns the cached response for `url`, falling back to the disk tier.
pub async fn get(url: &str) -> Option<Arc<CacheEntry>> {
    if let Some(entry) = MEMORY.get(url) {
        HITS.fetch_add(1, Ordering::Relaxed);
        return Some(entry);
    }

    let Some(entry) = read_from_disk(url).await else {
        MISSES.fetch_add(1, Ordering::Relaxed);
        return None;
    };

    MEMORY.insert(url.to_owned(), entry.clone());
    HITS.fetch_add(1, Ordering::Relaxed);
    Some(entry)
}

/// Stores a response in both tiers. `ttl_secs` is the entry's lifetime.
pub async fn set(url: &str, data: Bytes, content_type: String, ttl_secs: u64) {
    debug!(
        "Caching {url} ({} bytes, ttl {ttl_secs}s, {content_type})",
        data.len()
    );

    let entry = Arc::new(CacheEntry::new(
        url,
        data,
        content_type,
        ttl_secs,
        now_secs(),
    ));

    MEMORY.insert(url.to_owned(), entry.clone());

    match write_to_disk(&entry).await {
        Ok(()) => {
            DISK_BYTES.fetch_add(entry.data.len() as u64, Ordering::Relaxed);
            prune_if_needed().await;
        }
        Err(err) => warn!("Cannot persist {url}: {err}"),
    }
}

async fn read_from_disk(url: &str) -> Option<Arc<CacheEntry>> {
    let path = file_for(url);
    let bytes = tokio::fs::read(&path).await.ok()?;

    let disk: CacheEntry = match rmp_serde::from_slice(&bytes) {
        Ok(entry) => entry,
        Err(err) => {
            warn!("Corrupt cache file {}: {err}", path.display());
            let _ = tokio::fs::remove_file(&path).await;
            return None;
        }
    };

    if let Some(entry) = disk.refreshed(now_secs()) {
        return Some(Arc::new(entry));
    }

    let _ = tokio::fs::remove_file(&path).await;
    None
}

async fn write_to_disk(entry: &CacheEntry) -> Result<(), AppError> {
    let dir = cache_dir();
    tokio::fs::create_dir_all(&dir).await?;

    let payload = rmp_serde::to_vec(entry)?;

    let path = file_for(&entry.url);
    // Write-then-rename: readers never observe a partial file.
    let tmp = path.with_extension(format!("{DISK_EXTENSION}.tmp"));
    tokio::fs::write(&tmp, &payload).await?;
    tokio::fs::rename(&tmp, &path).await?;
    Ok(())
}

/// Trims the disk tier when the byte cap is reached.
///
/// The first call always scans: the files left by an earlier run are not in this
/// process' counter, so only a scan can tell how much is really there.
async fn prune_if_needed() {
    let guess = DISK_BYTES.load(Ordering::Relaxed);
    let first = PRUNED_ONCE.load(Ordering::Relaxed) == 0;

    if !first && guess <= MAX_DISK_BYTES {
        return;
    }

    let _guard = PRUNE_LOCK.lock().await;

    /* Another writer may have pruned while this one waited. */
    if PRUNED_ONCE.swap(1, Ordering::Relaxed) != 0
        && DISK_BYTES.load(Ordering::Relaxed) <= MAX_DISK_BYTES
    {
        return;
    }

    prune_disk().await;
}

/// Deletes the oldest entries until the disk tier fits its target.
///
/// Age comes from the file's modification time, which is its write time; stale
/// entries are dropped lazily when they are read or when the app starts, so this
/// pass only has to answer "which files may go".
async fn prune_disk() {
    let dir = cache_dir();
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        DISK_BYTES.store(0, Ordering::Relaxed);
        return;
    };

    let mut files: Vec<(u64, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;

    while let Ok(Some(item)) = entries.next_entry().await {
        let path = item.path();
        let Ok(metadata) = item.metadata().await else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }

        let size = metadata.len();
        /* A write that died before its rename leaves a `.tmp` behind. */
        let is_entry = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(DISK_EXTENSION));
        if !is_entry {
            let _ = tokio::fs::remove_file(&path).await;
            continue;
        }

        total += size;
        let written_at = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |age| age.as_secs());
        files.push((written_at, size, path));
    }

    for path in plan_prune(&mut files, total, PRUNE_TARGET_BYTES) {
        let _ = tokio::fs::remove_file(&path).await;
        debug!("Pruned {}", path.display());
    }

    let (pruned_count, pruned_size) = disk_usage().await;
    info!("Disk cache holds {pruned_count} entries ({pruned_size} bytes)");
    DISK_BYTES.store(pruned_size as u64, Ordering::Relaxed);
}

/// Decides which files a prune pass deletes: the oldest first, until the total
/// fits `target`. Returns the paths to remove.
fn plan_prune(files: &mut [(u64, u64, PathBuf)], total: u64, target: u64) -> Vec<PathBuf> {
    if total <= target {
        return Vec::new();
    }

    files.sort_by_key(|(written_at, _, _)| *written_at);

    let mut remaining = total;
    let mut doomed = Vec::new();

    for (_, size, path) in files.iter() {
        if remaining <= target {
            break;
        }
        remaining = remaining.saturating_sub(*size);
        doomed.push(path.clone());
    }

    doomed
}

/// Warms the memory tier from disk. Called once at startup.
pub async fn load_from_disk() {
    let dir = cache_dir();
    if !dir.exists() {
        return;
    }

    let mut entries = match tokio::fs::read_dir(&dir).await {
        Ok(entries) => entries,
        Err(err) => {
            warn!("Cannot read {}: {err}", dir.display());
            return;
        }
    };

    let now = now_secs();
    let (mut loaded, mut removed) = (0usize, 0usize);

    while let Ok(Some(item)) = entries.next_entry().await {
        let path = item.path();
        let is_current_format = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(DISK_EXTENSION));
        if !is_current_format {
            // Anything that is not a cache entry is dropped.
            if tokio::fs::remove_file(&path).await.is_ok() {
                removed += 1;
            }
            continue;
        }

        let Some(entry) = load_entry(&path, now).await else {
            let _ = tokio::fs::remove_file(&path).await;
            removed += 1;
            continue;
        };

        MEMORY.insert(entry.url.clone(), Arc::new(entry));
        loaded += 1;
    }

    info!("Restored {loaded} cache entries from disk ({removed} stale files removed)");
}

async fn load_entry(path: &Path, now: u64) -> Option<CacheEntry> {
    let bytes = tokio::fs::read(path).await.ok()?;
    let disk: CacheEntry = rmp_serde::from_slice(&bytes).ok()?;
    disk.refreshed(now)
}

// ---------------------------------------------------------------------------
// Maintenance
// ---------------------------------------------------------------------------

pub async fn clear() {
    MEMORY.invalidate_all();
    MEMORY.run_pending_tasks();
    reset_stats();

    let dir = cache_dir();
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return;
    };

    while let Ok(Some(item)) = entries.next_entry().await {
        let _ = tokio::fs::remove_file(item.path()).await;
    }
}

pub async fn stats() -> CacheStats {
    let hits = HITS.load(Ordering::Relaxed);
    let misses = MISSES.load(Ordering::Relaxed);
    let total = hits + misses;

    MEMORY.run_pending_tasks();

    let (disk_count, disk_size) = disk_usage().await;

    CacheStats {
        hits,
        misses,
        total,
        hit_rate: if total == 0 {
            0.0
        } else {
            hits as f64 / total as f64
        },
        mem_count: MEMORY.entry_count() as usize,
        mem_size: MEMORY.weighted_size() as usize,
        disk_count,
        disk_size,
    }
}

async fn disk_usage() -> (usize, usize) {
    let Ok(mut entries) = tokio::fs::read_dir(cache_dir()).await else {
        return (0, 0);
    };

    let mut count = 0;
    let mut size = 0;

    while let Ok(Some(item)) = entries.next_entry().await {
        if let Ok(metadata) = item.metadata().await {
            if metadata.is_file() {
                count += 1;
                size += metadata.len() as usize;
            }
        }
    }

    (count, size)
}

// ---------------------------------------------------------------------------
// Source speed-test results
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedTestResult {
    pub source_id: String,
    pub source_name: String,
    pub latency_ms: u64,
    pub download_speed_kbps: f64,
    pub status: String,
    pub error: Option<String>,
    pub network_id: String,
}

static SPEED: LazyLock<Cache<String, SpeedTestResult>> =
    LazyLock::new(|| Cache::builder().time_to_live(SPEED_TTL).build());

pub fn speed_get(key: &str) -> Option<SpeedTestResult> {
    SPEED.get(key)
}

pub fn speed_set(key: &str, result: SpeedTestResult) {
    SPEED.insert(key.to_owned(), result);
}

pub fn speed_all() -> Vec<SpeedTestResult> {
    SPEED.iter().map(|(_key, result)| result).collect()
}

pub fn speed_clear() {
    SPEED.invalidate_all();
    SPEED.run_pending_tasks();
}

pub async fn clear_all() {
    clear().await;
    speed_clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(written_at: u64, size: u64, name: &str) -> (u64, u64, PathBuf) {
        (
            written_at,
            size,
            PathBuf::from(format!("/cache/{name}.{DISK_EXTENSION}")),
        )
    }

    #[test]
    fn a_cache_under_its_cap_is_left_alone() {
        let mut files = vec![file(10, 400, "a"), file(20, 400, "b")];
        assert!(plan_prune(&mut files, 800, 1000).is_empty());
    }

    #[test]
    fn pruning_takes_the_oldest_files_first_until_it_fits() {
        let mut files = vec![
            file(30, 400, "newest"),
            file(10, 400, "oldest"),
            file(20, 400, "middle"),
        ];

        let doomed = plan_prune(&mut files, 1200, 500);

        assert_eq!(
            doomed,
            vec![
                PathBuf::from(format!("/cache/oldest.{DISK_EXTENSION}")),
                PathBuf::from(format!("/cache/middle.{DISK_EXTENSION}")),
            ]
        );
    }

    #[test]
    fn pruning_stops_as_soon_as_the_target_is_met() {
        let mut files = vec![file(10, 100, "a"), file(20, 900, "b")];

        /* Dropping the oldest 100 bytes leaves 900, which is still over 800. */
        let doomed = plan_prune(&mut files, 1000, 800);
        assert_eq!(doomed.len(), 2);
    }

    #[test]
    fn sha256_file_names_are_stable_and_short() {
        let long_url = format!("https://example.com/{}.m3u8", "a".repeat(600));
        let path = file_for(&long_url);
        let name = path.file_name().unwrap().to_str().unwrap();

        assert_eq!(name.len(), 64 + 1 + DISK_EXTENSION.len());
        assert_eq!(file_for(&long_url), path);
        assert_ne!(file_for("https://example.com/other.m3u8"), path);
    }

    fn entry(url: &str) -> CacheEntry {
        CacheEntry::new(
            url,
            Bytes::from_static(b"x"),
            "text/plain".to_owned(),
            50,
            100,
        )
    }

    #[test]
    fn reloaded_entries_keep_only_the_remaining_ttl() {
        let fresh = entry("https://example.com/a").refreshed(110).unwrap();
        assert_eq!(fresh.ttl_secs, 40);
        assert_eq!(fresh.cached_at, 100);

        assert!(entry("https://example.com/b").refreshed(150).is_none());
        assert!(entry("https://example.com/c").refreshed(400).is_none());
    }

    #[test]
    fn entries_round_trip_through_message_pack() {
        let original = entry("https://example.com/round-trip");
        let encoded = rmp_serde::to_vec(&original).unwrap();
        let decoded: CacheEntry = rmp_serde::from_slice(&encoded).unwrap();

        assert_eq!(decoded.url, original.url);
        assert_eq!(decoded.data, original.data);
        assert_eq!(decoded.ttl_secs, original.ttl_secs);
    }
}
