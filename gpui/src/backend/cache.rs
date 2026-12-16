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

use base64::prelude::{BASE64_STANDARD, Engine as _};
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

    /// The raw response body, cloned cheaply through its refcounted buffer.
    pub fn bytes(&self) -> Bytes {
        self.data.clone()
    }

    /// The stored response `Content-Type`.
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    /// The body as text, when it is valid UTF-8.
    pub fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.data).ok()
    }

    /// Whether the entry never goes stale on its own.
    ///
    /// `ttl_secs == 0` is the sentinel for "no expiry": the entry may leave the
    /// cache only when the disk tier is full and the prune pass picks it, which
    /// is what assets (posters, covers) want — they are content-addressed, so a
    /// clock cannot make them wrong.
    fn is_immortal(&self) -> bool {
        self.ttl_secs == 0
    }

    /// Lifetime left before the entry goes stale. `0` means unlimited, so an
    /// immortal entry never reports a deadline; a `None` therefore means either
    /// "no deadline" or "already stale", which [`Self::is_fresh`] separates.
    fn remaining_ttl(&self, now: u64) -> Option<u64> {
        if self.is_immortal() {
            return None;
        }

        let expires_at = self.cached_at.saturating_add(self.ttl_secs);
        (expires_at > now).then(|| expires_at - now)
    }

    /// Whether the entry may still be served at `now`.
    fn is_fresh(&self, now: u64) -> bool {
        self.is_immortal() || self.remaining_ttl(now).is_some()
    }

    /// Keeps only the lifetime that is left, or `None` once the entry is stale.
    ///
    /// An immortal entry stays immortal whatever its `cached_at`: a zero TTL is
    /// a flag, not an age, so it must never be rewritten into a counted-down
    /// lifetime.
    fn refreshed(self, now: u64) -> Option<Self> {
        if !self.is_fresh(now) {
            return None;
        }

        if self.is_immortal() {
            return Some(self);
        }

        self.remaining_ttl(now)
            .map(|ttl_secs| Self { ttl_secs, ..self })
    }
}

/// Per-entry TTL: the lifetime travels with the value, so one cache can serve
/// callers that need different lifetimes.
struct EntryExpiry;

impl EntryExpiry {
    /// `None` tells moka "no expiry", which is how a zero TTL stays in memory
    /// until the byte budget evicts it.
    fn lifetime(value: &CacheEntry) -> Option<Duration> {
        (value.ttl_secs > 0).then(|| Duration::from_secs(value.ttl_secs))
    }
}

impl Expiry<String, Arc<CacheEntry>> for EntryExpiry {
    fn expire_after_create(
        &self,
        _key: &String,
        value: &Arc<CacheEntry>,
        _created_at: Instant,
    ) -> Option<Duration> {
        Self::lifetime(value)
    }

    fn expire_after_update(
        &self,
        _key: &String,
        value: &Arc<CacheEntry>,
        _updated_at: Instant,
        _current: Option<Duration>,
    ) -> Option<Duration> {
        Self::lifetime(value)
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
    file_in(&cache_dir(), url)
}

/// [`file_for`] against an explicit directory, so tests stay off the real one.
fn file_in(dir: &Path, url: &str) -> PathBuf {
    let digest = Sha256::digest(url.as_bytes());
    dir.join(format!("{}.{DISK_EXTENSION}", hex::encode(digest)))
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

/// Stores a response in both tiers. `ttl_secs` is the entry's lifetime, and `0`
/// means it has none: such an entry is only ever evicted for space.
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
    read_from_disk_in(&cache_dir(), url).await
}

/// Disk lookup. A hit stamps the file's modification time with "now", because
/// the prune pass reads its eviction order from that stamp: what decides which
/// file goes first is the entry's last use, not the moment it was written.
async fn read_from_disk_in(dir: &Path, url: &str) -> Option<Arc<CacheEntry>> {
    let path = file_in(dir, url);
    let bytes = tokio::fs::read(&path).await.ok()?;

    let disk: CacheEntry = match rmp_serde::from_slice(&bytes) {
        Ok(entry) => entry,
        Err(err) => {
            warn!("Corrupt cache file {}: {err}", path.display());
            let _ = tokio::fs::remove_file(&path).await;
            return None;
        }
    };

    let Some(entry) = disk.refreshed(now_secs()) else {
        let _ = tokio::fs::remove_file(&path).await;
        return None;
    };

    touch(&path);
    Some(Arc::new(entry))
}

/// Records a use of `path` by moving its modification time to now. Failure is
/// harmless: the file keeps its old stamp and is pruned a little sooner.
fn touch(path: &Path) {
    let touched = std::fs::File::options()
        .write(true)
        .open(path)
        /* A read-only file cannot be opened for writing, but its stamp may still
        be settable through a read handle. */
        .or_else(|_| std::fs::File::open(path))
        .and_then(|file| file.set_modified(SystemTime::now()));

    if let Err(err) = touched {
        debug!("Cannot touch {}: {err}", path.display());
    }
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
/// process' counter, so only a scan can tell how much is really there. After
/// that a pass runs only while the estimate is over [`MAX_DISK_BYTES`].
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

/// Deletes entries, oldest last use first, until the disk tier fits its target.
///
/// Policy, in full:
///
/// * Eviction order is least-recently-*used* first. A disk hit moves the file's
///   modification time to now (see [`read_from_disk_in`]), so that stamp is the
///   entry's last use rather than the moment it was written.
/// * Deletion stops as soon as the total fits [`PRUNE_TARGET_BYTES`], not
///   [`MAX_DISK_BYTES`]: the headroom is what keeps the next inserts from
///   paying for another scan.
/// * TTL is not consulted here. A file whose lifetime is still live may be
///   evicted when space demands it, and one that has already expired is evicted
///   like any other — stale files do not pile up waiting for this pass, because
///   reads and [`load_from_disk`] reap them.
/// * Immortal entries (`ttl_secs == 0`, the assets) are only ever removed here,
///   under the same ordering as everything else: size pressure is the one thing
///   that can expire them.
async fn prune_disk() {
    let remaining = prune_disk_in(&cache_dir(), PRUNE_TARGET_BYTES).await;
    DISK_BYTES.store(remaining, Ordering::Relaxed);
}

/// [`prune_disk`] against an explicit directory and target, returning the bytes
/// left behind. Tests use it to stay off the real cache directory.
async fn prune_disk_in(dir: &Path, target: u64) -> u64 {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return 0;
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
        /* The stamp is the last use, not the write: a disk hit refreshes it. */
        let last_used = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |age| age.as_secs());
        files.push((last_used, size, path));
    }

    for path in plan_prune(&mut files, total, target) {
        let _ = tokio::fs::remove_file(&path).await;
        debug!("Pruned {}", path.display());
    }

    let (pruned_count, pruned_size) = disk_usage_in(dir).await;
    info!("Disk cache holds {pruned_count} entries ({pruned_size} bytes)");
    pruned_size as u64
}

/// Decides which files a prune pass deletes: the least recently used first,
/// until the total fits `target`. Returns the paths to remove.
fn plan_prune(files: &mut [(u64, u64, PathBuf)], total: u64, target: u64) -> Vec<PathBuf> {
    if total <= target {
        return Vec::new();
    }

    files.sort_by_key(|(last_used, _, _)| *last_used);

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
///
/// Files whose lifetime has run out are deleted here; entries with no lifetime
/// (assets) are kept however old they are. What survives is summed into
/// [`DISK_BYTES`], so the first insert does not start from a zero estimate.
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
    let mut loaded_bytes = 0u64;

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

        loaded_bytes += tokio::fs::metadata(&path)
            .await
            .map_or(0, |metadata| metadata.len());

        MEMORY.insert(entry.url.clone(), Arc::new(entry));
        loaded += 1;
    }

    /* A full scan is authoritative for what is left on disk. */
    DISK_BYTES.store(loaded_bytes, Ordering::Relaxed);
    info!("Restored {loaded} cache entries from disk ({removed} stale files removed)");
}

/// Reads one file back, keeping only the lifetime it has left. An entry with no
/// lifetime never goes stale, so a `cached_at` in the past cannot drop it.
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
    disk_usage_in(&cache_dir()).await
}

async fn disk_usage_in(dir: &Path) -> (usize, usize) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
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

    use tempfile::tempdir;

    /// A prune candidate: last-use stamp, size, path.
    fn file(last_used: u64, size: u64, name: &str) -> (u64, u64, PathBuf) {
        (
            last_used,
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
    fn pruning_takes_the_least_recently_used_files_first_until_it_fits() {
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
        entry_with_ttl(url, 50, 100)
    }

    /// An entry with an explicit lifetime: `0` is the "never expires" sentinel.
    fn entry_with_ttl(url: &str, ttl_secs: u64, cached_at: u64) -> CacheEntry {
        CacheEntry::new(
            url,
            Bytes::from_static(b"x"),
            "text/plain".to_owned(),
            ttl_secs,
            cached_at,
        )
    }

    fn set_modified(path: &Path, secs: u64) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    fn modified_secs(path: &Path) -> u64 {
        std::fs::metadata(path)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    #[test]
    fn refreshing_keeps_a_zero_ttl_at_zero() {
        let immortal = entry_with_ttl("https://example.com/poster.jpg", 0, 100)
            .refreshed(1_000_000)
            .unwrap();

        assert_eq!(immortal.ttl_secs, 0);
        assert_eq!(immortal.cached_at, 100);
        /* `None` here means "no deadline", not "stale" — `is_fresh` separates
        the two, and an immortal entry is fresh at any later time. */
        assert_eq!(immortal.remaining_ttl(u64::MAX), None);
        assert!(immortal.is_fresh(u64::MAX));
    }

    #[tokio::test]
    async fn an_entry_with_no_lifetime_survives_a_reload_however_old() {
        let dir = tempdir().unwrap();
        let url = "https://example.com/poster.jpg";
        let path = file_in(dir.path(), url);

        /* Cached ten years ago, with no lifetime. */
        let immortal = entry_with_ttl(url, 0, 100);
        std::fs::write(&path, rmp_serde::to_vec(&immortal).unwrap()).unwrap();

        let now = 100 + 10 * 365 * 86_400;
        let reloaded = load_entry(&path, now).await.unwrap();
        assert_eq!(reloaded.ttl_secs, 0);
        assert_eq!(reloaded.cached_at, 100);
        assert_eq!(reloaded.data, immortal.data);

        /* The disk tier serves it and leaves the file in place. */
        let hit = read_from_disk_in(dir.path(), url).await.unwrap();
        assert_eq!(hit.data, immortal.data);
        assert!(path.exists());

        /* The same file with a lifetime would have been reaped and deleted. */
        let expiring = entry_with_ttl(url, 60, 100);
        std::fs::write(&path, rmp_serde::to_vec(&expiring).unwrap()).unwrap();
        assert!(load_entry(&path, now).await.is_none());
    }

    #[tokio::test]
    async fn a_disk_hit_moves_an_entry_to_the_back_of_the_prune_queue() {
        let dir = tempdir().unwrap();
        let urls = [
            "https://example.com/a",
            "https://example.com/b",
            "https://example.com/c",
        ];

        /* Three same-sized entries, written one after the other. `a` is the
        least recently used file on disk before the hit below. */
        for (url, stamp) in urls.iter().zip([1_000u64, 2_000, 3_000]) {
            let path = file_in(dir.path(), url);
            let bytes = rmp_serde::to_vec(&entry_with_ttl(url, 0, 100)).unwrap();
            std::fs::write(&path, bytes).unwrap();
            set_modified(&path, stamp);
        }

        let (_, total) = disk_usage_in(dir.path()).await;
        assert_eq!(total as u64 % 3, 0, "the three files must be equal-sized");

        /* Reading `a` from disk is a use, so it must no longer be first out. */
        let old = file_in(dir.path(), urls[0]);
        assert_eq!(modified_secs(&old), 1_000);
        read_from_disk_in(dir.path(), urls[0]).await.unwrap();
        assert!(modified_secs(&old) > 3_000);

        /* A target that is met by dropping exactly one file. */
        let target = total as u64 / 3 * 2;
        let remaining = prune_disk_in(dir.path(), target).await;

        assert!(old.exists(), "the used entry must survive the prune");
        assert!(!file_in(dir.path(), urls[1]).exists());
        assert!(file_in(dir.path(), urls[2]).exists());
        assert!(remaining <= target);
    }

    #[tokio::test]
    async fn pruning_an_over_budget_directory_drops_the_oldest_use_first() {
        let dir = tempdir().unwrap();
        let urls = [
            "https://example.com/old",
            "https://example.com/middle",
            "https://example.com/new",
        ];

        /* 400 bytes each, stamped oldest to newest. */
        for (url, stamp) in urls.iter().zip([1_000u64, 2_000, 3_000]) {
            let path = file_in(dir.path(), url);
            std::fs::write(&path, vec![b'x'; 400]).unwrap();
            set_modified(&path, stamp);
        }

        let remaining = prune_disk_in(dir.path(), 500).await;

        /* 1200 bytes total: old and middle go, 400 bytes are left. */
        assert_eq!(remaining, 400);
        assert!(!file_in(dir.path(), urls[0]).exists());
        assert!(!file_in(dir.path(), urls[1]).exists());
        assert!(file_in(dir.path(), urls[2]).exists());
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
