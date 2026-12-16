//! Persistent user data: watch history, favourites and per-network speed-test
//! caches.
//!
//! State lives behind `parking_lot::RwLock` guards (no poisoning, no allocation
//! on the read path) and is written with write-then-rename so an interrupted
//! write cannot truncate a user's data.

use std::fs;
use std::path::{Path, PathBuf};

use log::{info, warn};
use parking_lot::RwLock;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::cache::SpeedTestResult;

/// Maximum number of history entries kept on disk.
const HISTORY_LIMIT: usize = 100;
/// Longest network id used as a file name, before sanitising.
const NETWORK_ID_MAX_CHARS: usize = 64;
/// Characters that are unsafe in a file name on some platform.
const UNSAFE_FILE_CHARS: [char; 10] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|', ' '];

/// Serialised in camelCase so the webview can round-trip the episode index:
/// the frontend sends `episodeIndex`, and reading it as `episode_index` silently
/// dropped the value, so resuming from history always started at episode one.
/// `alias` keeps files written before the rename readable.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub id: String,
    pub title: String,
    pub source: String,
    pub cover: Option<String>,
    pub episode: Option<String>,
    #[serde(alias = "episode_index")]
    pub episode_index: Option<i32>,
    /// The Kazumi rule the episode was opened with, and that episode's page
    /// URL: together with the subject they are enough to reopen the 番剧 panel
    /// on the same episode. Defaulted so records written before the fields
    /// existed still load.
    #[serde(default)]
    pub rule_id: Option<String>,
    #[serde(default)]
    pub episode_url: Option<String>,
    /// Playback position in seconds and total duration in seconds, so the
    /// library can show where the viewer left off and resume at the exact spot.
    #[serde(default)]
    pub position: Option<f64>,
    #[serde(default)]
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavouriteItem {
    pub id: String,
    pub title: String,
    pub source: String,
    pub cover: Option<String>,
    pub episode: Option<String>,
    pub episode_index: Option<i32>,
    pub added_at: i64,
}

/// A browse filter combination the user pinned to the sidebar.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedFilter {
    pub id: String,
    pub label: String,
    pub query: String,
}

/// On-disk envelope: `{ "items": [...] }`.
#[derive(Debug, Serialize, Deserialize)]
struct Document<T> {
    items: Vec<T>,
}

/// Borrowed view of the same envelope, used when writing.
#[derive(Debug, Serialize)]
struct DocumentRef<'a, T> {
    items: &'a [T],
}

fn read_document<T: DeserializeOwned>(path: &Path) -> Option<Vec<T>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            warn!("Cannot read {}: {err}", path.display());
            return None;
        }
    };

    match serde_json::from_slice::<Document<T>>(&bytes) {
        Ok(document) => Some(document.items),
        Err(err) => {
            warn!("Cannot parse {}: {err}", path.display());
            None
        }
    }
}

fn write_document<T: Serialize>(path: &Path, items: &[T]) -> std::io::Result<()> {
    let encoded =
        serde_json::to_vec_pretty(&DocumentRef { items }).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, encoded)?;
    fs::rename(&tmp, path)
}

/// Identity of a tracked title: `(id, source, episode)`.
trait EntryKey {
    fn key(&self) -> (&str, &str, Option<&str>);
}

impl EntryKey for HistoryItem {
    fn key(&self) -> (&str, &str, Option<&str>) {
        (&self.id, &self.source, self.episode.as_deref())
    }
}

impl EntryKey for FavouriteItem {
    fn key(&self) -> (&str, &str, Option<&str>) {
        (&self.id, &self.source, self.episode.as_deref())
    }
}

pub struct Storage {
    data_dir: PathBuf,
    history: RwLock<Vec<HistoryItem>>,
    favourites: RwLock<Vec<FavouriteItem>>,
}

impl Storage {
    pub fn new(data_dir: PathBuf) -> Self {
        if let Err(err) = fs::create_dir_all(&data_dir) {
            warn!("Cannot create {}: {err}", data_dir.display());
        }

        let history = read_document(&data_dir.join("history.json")).unwrap_or_default();
        let favourites = read_document(&data_dir.join("favourites.json")).unwrap_or_default();

        info!(
            "Loaded {} history items and {} favourites from {}",
            history.len(),
            favourites.len(),
            data_dir.display()
        );

        Self {
            data_dir,
            history: RwLock::new(history),
            favourites: RwLock::new(favourites),
        }
    }

    fn history_path(&self) -> PathBuf {
        self.data_dir.join("history.json")
    }

    fn favourites_path(&self) -> PathBuf {
        self.data_dir.join("favourites.json")
    }

    pub fn history_get_all(&self) -> Vec<HistoryItem> {
        self.history.read().clone()
    }

    pub fn history_add(&self, item: HistoryItem) {
        let mut history = self.history.write();

        if let Some(existing) = history
            .iter_mut()
            .find(|existing| existing.key() == item.key())
        {
            *existing = item;
        } else {
            history.insert(0, item);
            history.truncate(HISTORY_LIMIT);
        }

        save(&self.history_path(), &history);
    }

    pub fn history_remove(&self, id: &str, source: &str, episode: Option<&str>) {
        let mut history = self.history.write();
        history.retain(|item| item.key() != (id, source, episode));
        save(&self.history_path(), &history);
    }

    pub fn history_clear(&self) {
        let mut history = self.history.write();
        history.clear();
        save(&self.history_path(), &history);
    }

    pub fn favourites_get_all(&self) -> Vec<FavouriteItem> {
        self.favourites.read().clone()
    }

    /// Adds a favourite unless the same episode is already stored.
    pub fn favourites_add(&self, item: FavouriteItem) {
        let mut favourites = self.favourites.write();

        if favourites
            .iter()
            .any(|existing| existing.key() == item.key())
        {
            return;
        }

        favourites.insert(0, item);
        save(&self.favourites_path(), &favourites);
    }

    pub fn favourites_remove(&self, id: &str, source: &str, episode: Option<&str>) {
        let mut favourites = self.favourites.write();
        favourites.retain(|item| item.key() != (id, source, episode));
        save(&self.favourites_path(), &favourites);
    }

    pub fn favourites_clear(&self) {
        let mut favourites = self.favourites.write();
        favourites.clear();
        save(&self.favourites_path(), &favourites);
    }
}

/// Persists `items`, logging instead of failing: losing a write is not fatal,
/// and the caller has already committed the change in memory.
fn save<T: Serialize>(path: &Path, items: &[T]) {
    if let Err(err) = write_document(path, items) {
        warn!("Cannot save {}: {err}", path.display());
    }
}

/// Sidebar pinned filters: a small list that must survive app updates and the
/// webview's cache being cleared, so it lives next to history and favourites.
pub struct PinsStorage {
    path: PathBuf,
    pins: RwLock<Vec<PinnedFilter>>,
}

impl PinsStorage {
    pub fn new(data_dir: PathBuf) -> Self {
        let path = data_dir.join("pins.json");
        let pins = read_document(&path).unwrap_or_default();
        if !pins.is_empty() {
            info!("Loaded {} pinned filters", pins.len());
        }
        Self {
            path,
            pins: RwLock::new(pins),
        }
    }

    pub fn load(&self) -> Vec<PinnedFilter> {
        self.pins.read().clone()
    }

    pub fn save(&self, pins: Vec<PinnedFilter>) {
        let mut guard = self.pins.write();
        *guard = pins;
        save(&self.path, &guard);
    }
}

/// Per-network speed-test results, stored as one JSON file per network.
pub struct SpeedCacheStorage {
    dir: PathBuf,
}

impl SpeedCacheStorage {
    pub fn new(data_dir: PathBuf) -> Self {
        let dir = data_dir.join("speed_cache");
        if let Err(err) = fs::create_dir_all(&dir) {
            warn!("Cannot create {}: {err}", dir.display());
        }
        Self { dir }
    }

    fn cache_path(&self, network_id: &str) -> PathBuf {
        let safe_name: String = network_id
            .chars()
            .take(NETWORK_ID_MAX_CHARS)
            .map(|ch| {
                if UNSAFE_FILE_CHARS.contains(&ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect();

        self.dir.join(format!("{safe_name}.json"))
    }

    pub fn load(&self, network_id: &str) -> Vec<SpeedTestResult> {
        match read_document(&self.cache_path(network_id)) {
            Some(results) => {
                info!(
                    "Loaded {} speed results for network '{network_id}'",
                    results.len()
                );
                results
            }
            None => Vec::new(),
        }
    }

    pub fn save(&self, network_id: &str, results: &[SpeedTestResult]) {
        if let Err(err) = write_document(&self.cache_path(network_id), results) {
            warn!("Cannot save speed results for '{network_id}': {err}");
        }
    }

    pub fn clear_all(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };

        for entry in entries.flatten() {
            let _ = fs::remove_file(entry.path());
        }
        info!("Cleared all speed caches");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storage() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::TempDir::new().unwrap();
        let storage = Storage::new(dir.path().to_path_buf());
        (dir, storage)
    }

    fn history_item(id: &str, episode: Option<&str>) -> HistoryItem {
        HistoryItem {
            id: id.to_owned(),
            title: format!("title-{id}"),
            source: "src".to_owned(),
            cover: None,
            episode: episode.map(str::to_owned),
            episode_index: None,
            rule_id: None,
            episode_url: None,
            position: None,
            duration: None,
        }
    }

    #[test]
    fn history_is_deduplicated_and_persisted() {
        let (dir, storage) = storage();
        storage.history_add(history_item("a", Some("1")));
        storage.history_add(history_item("b", None));
        storage.history_add(history_item("a", Some("1")));

        assert_eq!(storage.history_get_all().len(), 2);

        let reloaded = Storage::new(dir.path().to_path_buf());
        assert_eq!(reloaded.history_get_all().len(), 2);
    }

    #[test]
    fn history_is_capped() {
        let (_dir, storage) = storage();
        for index in 0..(HISTORY_LIMIT + 20) {
            storage.history_add(history_item(&format!("id-{index}"), None));
        }
        assert_eq!(storage.history_get_all().len(), HISTORY_LIMIT);
    }

    #[test]
    fn favourites_are_unique_and_removable() {
        let (_dir, storage) = storage();
        let favourite = FavouriteItem {
            id: "a".into(),
            title: "t".into(),
            source: "src".into(),
            cover: None,
            episode: Some("1".into()),
            episode_index: Some(0),
            added_at: 0,
        };

        storage.favourites_add(favourite.clone());
        storage.favourites_add(favourite);
        assert_eq!(storage.favourites_get_all().len(), 1);
        assert_eq!(
            storage.favourites_get_all()[0].key(),
            ("a", "src", Some("1"))
        );

        storage.favourites_remove("a", "src", Some("1"));
        assert!(storage.favourites_get_all().is_empty());
    }

    #[test]
    fn history_episode_index_round_trips_and_legacy_files_load() {
        let item = history_item("a", None);
        let item = HistoryItem {
            episode_index: Some(3),
            rule_id: Some("kz-anime".to_owned()),
            episode_url: Some("https://example.test/play/3".to_owned()),
            position: Some(754.0),
            duration: Some(2700.0),
            ..item
        };

        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains("\"episodeIndex\":3"), "{json}");
        assert!(json.contains("\"ruleId\":\"kz-anime\""), "{json}");
        assert!(
            json.contains("\"episodeUrl\":\"https://example.test/play/3\""),
            "{json}"
        );
        assert!(json.contains("\"position\":754.0"), "{json}");
        assert!(json.contains("\"duration\":2700.0"), "{json}");
        let restored: HistoryItem = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.episode_index, Some(3));
        assert_eq!(restored.rule_id.as_deref(), Some("kz-anime"));
        assert_eq!(
            restored.episode_url.as_deref(),
            Some("https://example.test/play/3")
        );
        assert_eq!(restored.position, Some(754.0));
        assert_eq!(restored.duration, Some(2700.0));

        // Files written before the camelCase rename still deserialize, and
        // files written before the resume fields existed get `None`.
        let legacy: HistoryItem = serde_json::from_str(
            r#"{"id":"a","title":"t","source":"s","cover":null,"episode":null,"episode_index":3}"#,
        )
        .unwrap();
        assert_eq!(legacy.episode_index, Some(3));
        assert_eq!(legacy.rule_id, None);
        assert_eq!(legacy.episode_url, None);
        assert_eq!(legacy.position, None);
        assert_eq!(legacy.duration, None);
    }

    #[test]
    fn network_ids_become_safe_file_names() {
        let dir = tempfile::TempDir::new().unwrap();
        let speed = SpeedCacheStorage::new(dir.path().to_path_buf());
        let name = speed
            .cache_path("../weird\\:name?")
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();

        assert!(!name.contains(['/', '\\', ':', '?']));
        assert_eq!(
            speed.cache_path("abc").extension(),
            Some(std::ffi::OsStr::new("json"))
        );
    }
}
