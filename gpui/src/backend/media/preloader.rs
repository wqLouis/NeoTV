//! Segment prefetcher.
//!
//! A bounded pool of tokio workers walks the segment list of the playlist that
//! is currently playing and fills a byte-bounded [`moka`] cache. Because the
//! cache handles eviction and concurrency itself, workers need no locks and
//! cannot deadlock; a segment evicted ahead of the play head is simply fetched
//! on demand by [`Preloader::get_or_fetch`].

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use arc_swap::ArcSwap;
use backon::{ExponentialBuilder, Retryable};
use bytes::Bytes;
use log::{debug, info, warn};
use moka::sync::Cache;
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinSet;

use crate::error::AppError;
use crate::http;
use crate::media::m3u8;

const DEFAULT_WORKERS: usize = 6;
const DEFAULT_MAX_CACHE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_RETRIES: usize = 3;
const RETRY_BASE_DELAY: Duration = Duration::from_millis(100);

type SegmentCache = Cache<String, Bytes>;
type WorkerSet = AsyncMutex<JoinSet<()>>;

/// Process-wide prefetcher instance.
pub static PRELOADER: LazyLock<Preloader> = LazyLock::new(Preloader::default);

pub struct Preloader {
    cache: ArcSwap<SegmentCache>,
    running: Arc<AtomicBool>,
    workers: WorkerSet,
    worker_count: AtomicUsize,
    max_cache_bytes: AtomicU64,
}

impl Default for Preloader {
    fn default() -> Self {
        Self {
            cache: ArcSwap::from(build_cache(DEFAULT_MAX_CACHE_BYTES)),
            running: Arc::new(AtomicBool::new(false)),
            workers: WorkerSet::default(),
            worker_count: AtomicUsize::new(DEFAULT_WORKERS),
            max_cache_bytes: AtomicU64::new(DEFAULT_MAX_CACHE_BYTES),
        }
    }
}

impl Preloader {
    pub fn set_worker_count(&self, count: usize) {
        self.worker_count.store(count.max(1), Ordering::Relaxed);
    }

    /// Sets the byte budget used by the next playback session.
    ///
    /// The segment cache is rebuilt per playlist, so a new budget takes effect
    /// when playback starts.
    pub fn set_max_cache_size(&self, bytes: u64) {
        self.max_cache_bytes.store(bytes, Ordering::Relaxed);
    }

    /// Starts prefetching the segments of `content`, resolved against `base_url`.
    pub async fn start(&self, content: &str, base_url: &str) {
        self.stop().await;

        let Some(urls) = segment_urls(content, base_url).filter(|urls| !urls.is_empty()) else {
            return;
        };

        let cache = build_cache(self.max_cache_bytes.load(Ordering::Relaxed));
        self.cache.store(Arc::clone(&cache));
        self.running.store(true, Ordering::Relaxed);

        let worker_count = self.worker_count.load(Ordering::Relaxed).max(1);
        let queue = Arc::new(SegmentQueue::new(urls));
        let mut workers = self.workers.lock().await;

        for worker_id in 0..worker_count {
            workers.spawn(
                Worker {
                    id: worker_id,
                    cache: Arc::clone(&cache),
                    queue: Arc::clone(&queue),
                    running: Arc::clone(&self.running),
                }
                .run(),
            );
        }

        info!(
            "Prefetching {} segments with {worker_count} workers",
            queue.len()
        );
    }

    /// Signals the workers to stop and waits for them to be cancelled.
    pub async fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
        self.workers.lock().await.shutdown().await;
    }

    /// Returns a cached segment, if it has already been prefetched.
    pub fn get_segment(&self, url: &str) -> Option<Bytes> {
        self.cache.load().get(url)
    }

    /// Returns a cached segment, fetching it directly on a cache miss.
    pub async fn get_or_fetch(&self, url: &str) -> Result<Bytes, AppError> {
        match self.get_segment(url) {
            Some(data) => Ok(data),
            None => m3u8::fetch_segment(url).await,
        }
    }

    /// `(cached segments, cached bytes)`.
    pub fn stats(&self) -> (usize, usize) {
        let cache = self.cache.load();
        cache.run_pending_tasks();
        (cache.entry_count() as usize, cache.weighted_size() as usize)
    }
}

fn build_cache(max_bytes: u64) -> Arc<SegmentCache> {
    Arc::new(
        Cache::builder()
            .weigher(|_url: &String, data: &Bytes| -> u32 {
                data.len().clamp(1, u32::MAX as usize) as u32
            })
            .max_capacity(max_bytes)
            .build(),
    )
}

/// Resolves the segment URIs of a media playlist.
fn segment_urls(content: &str, base_url: &str) -> Option<Vec<String>> {
    let base = http::base_url(base_url).ok()?;

    Some(
        content
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| http::resolve_str(&base, line))
            .collect(),
    )
}

/// The segment list plus a shared cursor, so workers claim segments by index
/// without coordinating with each other.
struct SegmentQueue {
    urls: Vec<String>,
    next: AtomicUsize,
}

impl SegmentQueue {
    fn new(urls: Vec<String>) -> Self {
        Self {
            urls,
            next: AtomicUsize::new(0),
        }
    }

    fn len(&self) -> usize {
        self.urls.len()
    }

    /// Claims the next segment, or `None` once the list is exhausted.
    fn next(&self) -> Option<&String> {
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        self.urls.get(index)
    }
}

/// One prefetching worker.
struct Worker {
    id: usize,
    cache: Arc<SegmentCache>,
    queue: Arc<SegmentQueue>,
    running: Arc<AtomicBool>,
}

impl Worker {
    async fn run(self) {
        while self.running.load(Ordering::Relaxed) {
            let Some(url) = self.queue.next() else {
                break;
            };

            if self.cache.contains_key(url.as_str()) {
                continue;
            }

            if let Some(data) = fetch_with_retry(url).await {
                self.cache.insert(url.clone(), data);
            }
        }

        debug!("Worker {} stopped", self.id);
    }
}

/// Fetches one segment, retrying transient failures with exponential backoff.
async fn fetch_with_retry(url: &str) -> Option<Bytes> {
    (|| async { m3u8::fetch_segment(url).await })
        .retry(
            ExponentialBuilder::default()
                .with_min_delay(RETRY_BASE_DELAY)
                .with_max_times(MAX_RETRIES),
        )
        .notify(|err: &AppError, delay: Duration| {
            warn!("Retrying {url} in {delay:?}: {err}");
        })
        .await
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_and_resolves_segment_urls() {
        let playlist = "#EXTM3U\n#EXTINF:5,\nseg1.ts\n#EXTINF:5,\nsub/seg2.ts\n#EXT-X-ENDLIST";
        let urls = segment_urls(playlist, "https://cdn.example.com/vod/index.m3u8").unwrap();

        assert_eq!(
            urls,
            vec![
                "https://cdn.example.com/vod/seg1.ts".to_owned(),
                "https://cdn.example.com/vod/sub/seg2.ts".to_owned(),
            ]
        );
    }

    #[test]
    fn rejects_unparsable_base_urls() {
        assert!(segment_urls("#EXTM3U\nseg1.ts", "not a url").is_none());
    }

    #[test]
    fn queue_hands_out_each_segment_once() {
        let queue = SegmentQueue::new(vec!["a".into(), "b".into()]);

        assert_eq!(queue.len(), 2);
        assert_eq!(queue.next().map(String::as_str), Some("a"));
        assert_eq!(queue.next().map(String::as_str), Some("b"));
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn cache_respects_byte_budget() {
        let cache = build_cache(1024);
        cache.insert("a".to_owned(), Bytes::from(vec![0u8; 700]));
        cache.insert("b".to_owned(), Bytes::from(vec![0u8; 700]));
        cache.run_pending_tasks();

        assert!(
            cache.weighted_size() <= 1024,
            "cache grew past its budget: {}",
            cache.weighted_size()
        );
    }
}
