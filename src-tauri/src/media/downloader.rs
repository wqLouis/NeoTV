//! Offline downloads.
//!
//! One download is a media playlist walked once, segment by segment, into a
//! single MP4 that lands in the viewer's own Videos folder — not in an app
//! sandbox, so the file is theirs to move, copy or play anywhere. Segments are
//! fetched through the same [`http`] client the player uses (host-specific
//! headers keep working), decrypted here when the playlist asks for AES-128, and
//! remuxed by [`crate::media::remux`] when the source is MPEG-TS.
//!
//! Progress lives in this process — an atomic counter per download — and is
//! published through the OS integration each platform understands: a progress
//! bar on the window (taskbar on Windows, Dock on macOS, launcher on Linux) and
//! a notification when the file is ready. Everything a download list needs is
//! written to a sidecar next to the file, so the list survives restarts and
//! stays readable if the folder is copied elsewhere.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

use aes::Aes128;
use bytes::Bytes;
use cbc::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyIvInit};
use log::{info, warn};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(desktop)]
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::{NotificationExt, PermissionState};
use tokio::io::{AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio::task::JoinSet;

use crate::http;
use crate::media::m3u8::{self, DownloadPlan, PlanSegment, SegmentKey};
use crate::media::remux;

/// Segments fetched ahead of the writer: enough to hide a slow request without
/// opening a dozen connections to hosts that dislike it.
const FETCH_WINDOW: usize = 4;
/// Folder created inside the viewer's video directory.
const FOLDER: &str = "NeoTV";
/// The viewer's own choice of folder, kept in the app's config directory.
const DIRECTORY_CHOICE_FILE: &str = "download-folder.json";
/// Persisted in-flight & failed download checkpoints so downloads recover across restarts.
const CHECKPOINT_FILE: &str = "download-queue.json";
/// Flush the part file and persist progress every N segments for crash resilience.
const CHECKPOINT_INTERVAL: u64 = 10;
/// Longest file stem kept from a title, in characters.
const MAX_STEM_CHARS: usize = 80;
/// Sidecar extension; the media file beside it is always `.mp4`.
const SIDECAR_EXTENSION: &str = "json";
/// Downloads that are walking a playlist at the same time. One task already
/// keeps [`FETCH_WINDOW`] segment requests in flight, so a whole season queued
/// in one go has to wait its turn instead of opening a hundred sockets.
const MAX_CONCURRENT: usize = 2;

type Aes128CbcDec = cbc::Decryptor<Aes128>;

/// What a download is asked to fetch, as the frontend hands it over.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DownloadRequest {
    /// Media playlist. Query strings and fragments are kept intact.
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    /// Episode label, e.g. `第01集`; omitted for films.
    #[serde(default)]
    pub episode: Option<String>,
    /// UA / referer a playback rule wants on its own media traffic. A 番剧
    /// stream is reached through a Kazumi rule, so the headers that unlock the
    /// playlist also unlock its variants, keys and segments. Empty for hosts
    /// that gate nothing, and then every request is unchanged.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// The rule's headers in the shape [`http`] takes them; it forwards only the
/// allowlisted ones (UA, referer, origin).
///
/// An empty map means the same thing as none at all — the frontend always
/// sends the field.
fn header_map(request: &DownloadRequest) -> Option<HashMap<String, String>> {
    match request.headers.is_empty() {
        true => None,
        false => Some(
            request
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        ),
    }
}

/// Where a download stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    Queued,
    Downloading,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadState {
    fn code(self) -> u8 {
        match self {
            Self::Queued => 0,
            Self::Downloading => 1,
            Self::Completed => 2,
            Self::Failed => 3,
            Self::Cancelled => 4,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Downloading,
            2 => Self::Completed,
            3 => Self::Failed,
            4 => Self::Cancelled,
            _ => Self::Queued,
        }
    }

    fn is_running(self) -> bool {
        matches!(self, Self::Queued | Self::Downloading)
    }
}

/// One entry of the download list. This is also the sidecar format, so a
/// finished download can be listed from disk alone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadItem {
    pub id: String,
    /// The playlist this file came from — kept so a failed download can be
    /// started again later without going back through playback.
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub episode: Option<String>,
    /// Absolute path of the finished media file; empty until it exists.
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub duration: Option<f64>,
    pub state: DownloadState,
    /// 0.0 – 1.0.
    #[serde(default)]
    pub progress: f32,
    #[serde(default)]
    pub segments_done: u64,
    #[serde(default)]
    pub segments_total: u64,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub created_at: u64,
}

/// A download in flight. Progress is read without locking, so polling the list
/// never waits on the writer.
pub struct Task {
    id: String,
    app: AppHandle,
    request: DownloadRequest,
    root: PathBuf,
    stem: Mutex<Option<String>>,
    part_path: Mutex<Option<PathBuf>>,
    fragmented: AtomicBool,
    state: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
    bytes: AtomicU64,
    cancel: AtomicBool,
    error: Mutex<Option<String>>,
    path: Mutex<Option<PathBuf>>,
    duration: Mutex<Option<f64>>,
    created_at: u64,
}

/// On-disk recovery record for a queued, running, or failed download.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Checkpoint {
    id: String,
    request: DownloadRequest,
    root: PathBuf,
    #[serde(default)]
    stem: Option<String>,
    #[serde(default)]
    part_path: Option<PathBuf>,
    #[serde(default)]
    fragmented: bool,
    #[serde(default)]
    segments_done: u64,
    #[serde(default)]
    segments_total: u64,
    #[serde(default)]
    bytes: u64,
    #[serde(default)]
    duration: Option<f64>,
    state: DownloadState,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    created_at: u64,
}

/// Serializes writes to `download-queue.json` so concurrent tasks never race.
static CHECKPOINT_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// Every download this process knows about, finished or not.
static TASKS: LazyLock<Mutex<BTreeMap<String, Arc<Task>>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

/// Last percentage pushed to the OS progress bar, so whole percents only.
#[cfg(desktop)]
static REPORTED: Mutex<Option<u64>> = Mutex::new(None);

/// Slots for the downloading state. A task holds one for as long as it walks
/// its playlist; while it waits it stays `queued`, which is exactly what the
/// list shows. Cancelling a queued task still works: it takes the slot, sees
/// the flag and leaves without writing anything.
static SLOTS: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(MAX_CONCURRENT));

/// The folder downloads land in when the viewer has not picked one:
/// `…/Videos/NeoTV`, `…/Movies/NeoTV` on macOS, or the app's own data directory
/// when the platform has no video folder.
fn default_directory(app: &AppHandle) -> PathBuf {
    match app.path().video_dir().ok().or_else(dirs::video_dir) {
        Some(base) => base.join(FOLDER),
        None => app
            .path()
            .app_data_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("downloads"),
    }
}

fn choice_file(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(DIRECTORY_CHOICE_FILE)
}

fn checkpoint_file(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(CHECKPOINT_FILE)
}

fn task_to_checkpoint(task: &Arc<Task>) -> Checkpoint {
    Checkpoint {
        id: task.id.clone(),
        request: task.request.clone(),
        root: task.root.clone(),
        stem: task.stem.lock().clone(),
        part_path: task.part_path.lock().clone(),
        fragmented: task.fragmented.load(Ordering::Relaxed),
        segments_done: task.done.load(Ordering::Relaxed),
        segments_total: task.total.load(Ordering::Relaxed),
        bytes: task.bytes.load(Ordering::Relaxed),
        duration: *task.duration.lock(),
        state: DownloadState::from_code(task.state.load(Ordering::Relaxed)),
        error: task.error.lock().clone(),
        created_at: task.created_at,
    }
}

/// Persists all recoverable tasks (queued, downloading, or failed) atomically.
fn persist_checkpoints(app: &AppHandle) {
    let entries: Vec<Checkpoint> = TASKS
        .lock()
        .values()
        .filter(|task| {
            let state = DownloadState::from_code(task.state.load(Ordering::Relaxed));
            matches!(
                state,
                DownloadState::Queued | DownloadState::Downloading | DownloadState::Failed
            )
        })
        .map(task_to_checkpoint)
        .collect();

    let file = checkpoint_file(app);
    let _guard = CHECKPOINT_LOCK.lock();

    if entries.is_empty() {
        let _ = std::fs::remove_file(&file);
        return;
    }

    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let Ok(encoded) = serde_json::to_vec_pretty(&entries) else {
        return;
    };
    let tmp = file.with_extension("json.tmp");
    if std::fs::write(&tmp, encoded).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

fn read_checkpoints(app: &AppHandle) -> Vec<Checkpoint> {
    let file = checkpoint_file(app);
    std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<Checkpoint>>(&bytes).ok())
        .unwrap_or_default()
}

fn spawn_task(task: Arc<Task>) {
    let root = task.root.clone();
    let worker = Arc::clone(&task);

    tauri::async_runtime::spawn(async move {
        /* Queued until a slot is free: `run` is what flips the state to
           `downloading`, so the list reads honestly while a season waits. */
        let slot = SLOTS.acquire().await;
        if slot.is_err() {
            finish(&worker, Err("下载队列已关闭".to_owned()));
            return;
        }
        let outcome = run(&worker, &root).await;
        drop(slot);
        finish(&worker, outcome);
    });
}

/// Restores interrupted and failed downloads from disk on app startup.
///
/// Tasks that were `queued` or `downloading` when the app closed are
/// automatically re-queued and resumed from their saved segment checkpoint;
/// `failed` tasks stay visible in the list ready for one-tap resume.
pub fn recover(app: AppHandle) {
    let checkpoints = read_checkpoints(&app);
    if checkpoints.is_empty() {
        return;
    }

    let mut resumed = 0usize;
    let mut restored_failed = 0usize;

    for cp in checkpoints {
        let should_run = cp.state.is_running();
        let initial_state = if should_run {
            DownloadState::Queued
        } else {
            DownloadState::Failed
        };

        let target_path = cp
            .stem
            .as_deref()
            .map(|stem| cp.root.join(format!("{stem}.mp4")));

        let task = Arc::new(Task {
            id: cp.id.clone(),
            app: app.clone(),
            request: cp.request,
            root: cp.root,
            stem: Mutex::new(cp.stem),
            part_path: Mutex::new(cp.part_path),
            fragmented: AtomicBool::new(cp.fragmented),
            state: AtomicU8::new(initial_state.code()),
            done: AtomicU64::new(cp.segments_done),
            total: AtomicU64::new(cp.segments_total),
            bytes: AtomicU64::new(cp.bytes),
            cancel: AtomicBool::new(false),
            error: Mutex::new(if should_run { None } else { cp.error }),
            path: Mutex::new(target_path),
            duration: Mutex::new(cp.duration),
            created_at: cp.created_at,
        });

        TASKS.lock().insert(task.id.clone(), Arc::clone(&task));

        if should_run {
            resumed += 1;
            spawn_task(task);
        } else {
            restored_failed += 1;
        }
    }

    if resumed > 0 || restored_failed > 0 {
        info!(
            "Recovered downloads: {} auto-resumed, {} failed awaiting retry",
            resumed, restored_failed
        );
        persist_checkpoints(&app);
    }
}

/// Resumes a failed or cancelled download from its saved partial segments.
pub fn resume(app: AppHandle, id: &str) -> Result<DownloadItem, String> {
    let task = TASKS
        .lock()
        .get(id)
        .cloned()
        .ok_or_else(|| "没有找到可恢复的下载任务".to_owned())?;

    let state = DownloadState::from_code(task.state.load(Ordering::Relaxed));
    if state.is_running() {
        return Ok(snapshot(&task));
    }
    if state == DownloadState::Completed {
        return Err("这个下载已经完成".to_owned());
    }

    task.cancel.store(false, Ordering::Relaxed);
    *task.error.lock() = None;
    set_state(&task, DownloadState::Queued);
    persist_checkpoints(&app);
    spawn_task(Arc::clone(&task));

    Ok(snapshot(&task))
}

/// Persisted as `{ "directory": "/absolute/path" }`; `null` means the default.
#[derive(Debug, Default, Serialize, Deserialize)]
struct DirectoryChoice {
    #[serde(default)]
    directory: Option<String>,
}

fn read_choice(app: &AppHandle) -> DirectoryChoice {
    std::fs::read(choice_file(app))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The viewer's folder, when it is set and still exists.
fn chosen_directory(app: &AppHandle) -> Option<PathBuf> {
    let chosen = read_choice(app).directory?;
    let path = PathBuf::from(chosen);
    path.is_dir().then_some(path)
}

/// The folder downloads are written to. A folder the viewer picked wins; a
/// folder that has since been deleted falls back to the platform default
/// instead of failing every download.
pub fn directory(app: &AppHandle) -> PathBuf {
    chosen_directory(app).unwrap_or_else(|| default_directory(app))
}

/// Every folder a download list has to read: the active one first, then the
/// default. A finished file stays in the folder it was written to, so switching
/// folders must not make yesterday's downloads disappear from the list.
fn roots(app: &AppHandle) -> Vec<PathBuf> {
    let active = directory(app);
    let default = default_directory(app);
    if active == default {
        return vec![active];
    }
    vec![active, default]
}

/// Where downloads go, for a settings row: the folder in use, the platform
/// default it would fall back to, and whether the viewer picked it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadFolder {
    pub path: String,
    pub default_path: String,
    pub custom: bool,
}

pub fn folder(app: &AppHandle) -> DownloadFolder {
    let active = directory(app);
    let default = default_directory(app);
    DownloadFolder {
        custom: active != default,
        path: active.to_string_lossy().into_owned(),
        default_path: default.to_string_lossy().into_owned(),
    }
}

/// Sets — or with `None` clears — the folder downloads are written to, and
/// returns where they will land. The folder is created when it is missing, so a
/// fresh drive handed over by the picker starts working immediately.
pub fn set_directory(app: &AppHandle, path: Option<&str>) -> Result<String, String> {
    let target = match path.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => {
            let chosen = PathBuf::from(value);
            if !chosen.is_absolute() {
                return Err("请选择一个绝对路径的文件夹".to_owned());
            }
            std::fs::create_dir_all(&chosen)
                .map_err(|err| format!("无法创建这个文件夹：{err}"))?;
            Some(chosen)
        }
        None => None,
    };

    let file = choice_file(app);
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let choice = DirectoryChoice {
        directory: target
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
    };
    let encoded = serde_json::to_vec_pretty(&choice)
        .map_err(|err| format!("无法保存下载位置：{err}"))?;
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, encoded).map_err(|err| format!("无法保存下载位置：{err}"))?;
    std::fs::rename(&tmp, &file).map_err(|err| format!("无法保存下载位置：{err}"))?;

    info!("Download folder: {}", directory(app).display());
    Ok(directory(app).to_string_lossy().into_owned())
}

/// Registers a download and starts it. The returned item is the queue entry; the
/// file appears when the task finishes.
pub fn start(app: AppHandle, request: DownloadRequest) -> DownloadItem {
    /* The same episode asked for twice would fetch it twice and write two
    files; hand back the download already in flight instead. */
    let existing = TASKS
        .lock()
        .values()
        .find(|task| {
            DownloadState::from_code(task.state.load(Ordering::Relaxed)).is_running()
                && same_download(&task.request, &request)
        })
        .map(snapshot);

    if let Some(item) = existing {
        return item;
    }

    let root = directory(&app);
    let task = Arc::new(Task {
        id: new_id(&request),
        app: app.clone(),
        request: request.clone(),
        root,
        stem: Mutex::new(None),
        part_path: Mutex::new(None),
        fragmented: AtomicBool::new(false),
        state: AtomicU8::new(DownloadState::Queued.code()),
        done: AtomicU64::new(0),
        total: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        cancel: AtomicBool::new(false),
        error: Mutex::new(None),
        path: Mutex::new(None),
        duration: Mutex::new(None),
        created_at: now_secs(),
    });

    let item = snapshot(&task);
    TASKS.lock().insert(task.id.clone(), Arc::clone(&task));
    persist_checkpoints(&app);
    spawn_task(task);

    item
}

/// Every known download: the ones in flight, then whatever the folder holds.
/// Finished entries come from their sidecars, so they survive a restart.
pub async fn list(app: &AppHandle) -> Vec<DownloadItem> {
    let mut items: Vec<DownloadItem> = TASKS.lock().values().map(snapshot).collect();

    let known: HashSet<String> = items.iter().map(|item| item.id.clone()).collect();

    for root in roots(app) {
        for item in read_sidecars(&root).await {
            if !known.contains(&item.id) {
                items.push(item);
            }
        }
    }

    items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
    items
}

/// Asks a running download to stop. The task removes its partial file.
pub fn cancel(id: &str) -> Result<(), String> {
    let task = TASKS
        .lock()
        .get(id)
        .cloned()
        .ok_or_else(|| "没有这个下载".to_owned())?;

    if !DownloadState::from_code(task.state.load(Ordering::Relaxed)).is_running() {
        return Err("下载已结束".to_owned());
    }

    task.cancel.store(true, Ordering::Relaxed);

    /* A queued task has not started, and telling the viewer it is still 排队中
       after they cancelled it would be a lie: mark it now, and let the task
       itself do nothing when its slot comes round. */
    if DownloadState::from_code(task.state.load(Ordering::Relaxed)) == DownloadState::Queued {
        set_state(&task, DownloadState::Cancelled);
        cleanup_partials(&task);
        persist_checkpoints(&task.app);
    }
    Ok(())
}

/// Deletes a download: the media file, its sidecar and the list entry.
pub async fn remove(app: &AppHandle, id: &str) -> Result<(), String> {
    let removed_task = {
        let mut tasks = TASKS.lock();

        if let Some(task) = tasks.get(id) {
            if DownloadState::from_code(task.state.load(Ordering::Relaxed)).is_running() {
                return Err("请先取消这个下载".to_owned());
            }
            tasks.remove(id)
        } else {
            None
        }
    };

    if let Some(task) = removed_task {
        cleanup_partials(&task);
        persist_checkpoints(app);
    }

    let mut entry = None;
    for root in roots(app) {
        entry = read_sidecars(&root)
            .await
            .into_iter()
            .find(|item| item.id == id);
        if entry.is_some() {
            break;
        }
    }

    if let Some(entry) = entry {
        remove_files(Path::new(&entry.path)).await;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// The download itself
// ---------------------------------------------------------------------------

async fn run(task: &Arc<Task>, root: &Path) -> Result<PathBuf, String> {
    /* A task cancelled while it was still waiting for a slot must not start:
       it takes its turn, sees the flag and leaves without touching the disk. */
    task.cancel_check()?;
    set_state(task, DownloadState::Downloading);

    tokio::fs::create_dir_all(root)
        .await
        .map_err(|err| format!("无法创建下载目录 {}: {err}", root.display()))?;

    /* One header set for the whole walk: a rule's UA gates the playlist, its
    variants, the AES key and every segment alike. */
    let headers = header_map(&task.request);
    let plan = prepare_plan(&task.request.url, headers.as_ref()).await?;
    task.total
        .store(plan.segments.len() as u64, Ordering::Relaxed);
    *task.duration.lock() = Some(plan.duration());

    let stem = {
        let existing = task.stem.lock().clone();
        match existing {
            Some(stem) => stem,
            None => {
                let stem = unique_stem(root, &file_stem(&task.request)).await;
                *task.stem.lock() = Some(stem.clone());
                stem
            }
        }
    };
    let target = root.join(format!("{stem}.mp4"));
    *task.path.lock() = Some(target.clone());
    persist_checkpoints(&task.app);

    let keys = resolve_keys(&plan, headers.as_ref()).await?;
    let source = walk_plan(task, &plan, &keys, headers.as_ref(), root, &stem).await?;
    task.cancel_check()?;

    match source {
        Source::FragmentedMp4(part) => {
            tokio::fs::rename(&part, &target)
                .await
                .map_err(|err| format!("无法保存 {}: {err}", target.display()))?;
        }
        Source::TransportStream(part) => {
            /* Remuxing has no meaningful percentage, so the bar goes
            indeterminate rather than sitting at 100% while it works. */
            show_indeterminate(&task.app);
            let mp4 = root.join(format!("{stem}.mp4.part"));
            let (source_file, out_file) = (part.clone(), mp4.clone());

            /* Remuxing a feature-length file is CPU work; keep it off the
            runtime that serves the UI. */
            tokio::task::spawn_blocking(move || remux_file(&source_file, &out_file))
                .await
                .map_err(|err| format!("转封装线程失败: {err}"))??;
            let _ = tokio::fs::remove_file(&part).await;
            tokio::fs::rename(&mp4, &target)
                .await
                .map_err(|err| format!("无法保存 {}: {err}", target.display()))?;
        }
    }

    Ok(target)
}

/// The intermediate the segments were written to, and how to turn it into an MP4.
enum Source {
    /// Byte stream already an MP4: init segment plus fragments concatenate.
    FragmentedMp4(PathBuf),
    /// MPEG-TS that [`crate::media::remux`] still has to mux.
    TransportStream(PathBuf),
}

/// Fetches the playlist with advert segments already removed, and flattens it.
async fn prepare_plan(
    url: &str,
    headers: Option<&HashMap<String, String>>,
) -> Result<DownloadPlan, String> {
    let clean = url.split('#').next().unwrap_or(url).trim().to_owned();
    /* `fetch_content_with_headers` walks the master playlist itself and sends
    the same headers with every document it reads. */
    let content = m3u8::fetch_content_with_headers(&clean, true, headers)
        .await
        .map_err(|err| format!("无法解析播放列表: {err}"))?;

    let plan = m3u8::download_plan(&content);

    if plan.segments.is_empty() {
        return Err("播放列表里没有可下载的片段".to_owned());
    }
    if plan.fragmented_ranges {
        return Err("该片源按字节范围切片，暂不支持下载".to_owned());
    }

    Ok(plan)
}

/// Fetches every distinct AES-128 key once and returns them by URI.
async fn resolve_keys(
    plan: &DownloadPlan,
    headers: Option<&HashMap<String, String>>,
) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut keys = HashMap::new();

    for key in plan
        .segments
        .iter()
        .filter_map(|segment| segment.key.as_ref())
    {
        if keys.contains_key(&key.uri) {
            continue;
        }

        let (data, _) = http::fetch_bytes_with_headers(&key.uri, None, headers)
            .await
            .map_err(|err| format!("无法获取解密密钥: {err}"))?;

        if data.len() != 16 {
            return Err(format!("解密密钥长度异常（{} 字节）", data.len()));
        }

        keys.insert(key.uri.clone(), data.to_vec());
    }

    Ok(keys)
}

/// Walks the plan into one file, reporting progress as it goes.
///
/// If a matching partial file from an earlier interrupted run exists on disk
/// and its byte length covers the last checkpointed segment, opens it at the
/// exact saved byte offset and resumes from `segments_done` instead of starting
/// over.
async fn walk_plan(
    task: &Arc<Task>,
    plan: &DownloadPlan,
    keys: &HashMap<String, Vec<u8>>,
    headers: Option<&HashMap<String, String>>,
    root: &Path,
    stem: &str,
) -> Result<Source, String> {
    let fragmented = plan.init.is_some();
    let part = root.join(match fragmented {
        true => format!("{stem}.mp4.part"),
        false => format!("{stem}.ts.part"),
    });

    let saved_done = task.done.load(Ordering::Relaxed);
    let saved_bytes = task.bytes.load(Ordering::Relaxed);
    let can_resume = saved_done > 0
        && (saved_done as usize) < plan.segments.len()
        && saved_bytes > 0
        && task.fragmented.load(Ordering::Relaxed) == fragmented
        && tokio::fs::metadata(&part)
            .await
            .map(|meta| meta.is_file() && meta.len() >= saved_bytes)
            .unwrap_or(false);

    let (file, start_index) = if can_resume {
        let mut f = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&part)
            .await
            .map_err(|err| format!("无法打开续传文件 {}: {err}", part.display()))?;
        /* Trim any trailing bytes written after the last saved checkpoint so
           re-fetching from `saved_done` never duplicates data. */
        f.set_len(saved_bytes)
            .await
            .map_err(|err| format!("无法对齐续传文件 {}: {err}", part.display()))?;
        f.seek(SeekFrom::End(0))
            .await
            .map_err(|err| format!("无法定位续传文件 {}: {err}", part.display()))?;
        info!(
            "Resuming {} from segment {}/{} ({} bytes)",
            part.display(),
            saved_done,
            plan.segments.len(),
            saved_bytes
        );
        (f, saved_done as usize)
    } else {
        task.done.store(0, Ordering::Relaxed);
        task.bytes.store(0, Ordering::Relaxed);
        let f = tokio::fs::File::create(&part)
            .await
            .map_err(|err| format!("无法写入 {}: {err}", part.display()))?;
        (f, 0usize)
    };

    task.fragmented.store(fragmented, Ordering::Relaxed);
    *task.part_path.lock() = Some(part.clone());

    let mut sink = tokio::io::BufWriter::with_capacity(1 << 20, file);

    if start_index == 0 {
        if let Some(init) = &plan.init {
            let (data, _) = http::fetch_bytes_with_headers(init, None, headers)
                .await
                .map_err(|err| format!("无法获取初始化片段: {err}"))?;
            sink.write_all(&data)
                .await
                .map_err(|err| format!("写入失败: {err}"))?;
            task.bytes.fetch_add(data.len() as u64, Ordering::Relaxed);
        }
    }

    let app_for_cp = task.app.clone();
    write_segments_from(
        start_index,
        plan,
        keys,
        headers,
        &mut sink,
        || task.cancel.load(Ordering::Relaxed),
        |written| {
            task.bytes.fetch_add(written as u64, Ordering::Relaxed);
            let done = task.done.fetch_add(1, Ordering::Relaxed) + 1;
            report_progress(task);
            done.is_multiple_of(CHECKPOINT_INTERVAL)
        },
        || {
            persist_checkpoints(&app_for_cp);
        },
    )
    .await?;

    sink.flush()
        .await
        .map_err(|err| format!("写入失败: {err}"))?;
    drop(sink);
    task.cancel_check()?;

    info!(
        "Wrote {} segments to {}",
        plan.segments.len(),
        part.display()
    );

    Ok(match fragmented {
        true => Source::FragmentedMp4(part),
        false => Source::TransportStream(part),
    })
}

/// Walks a plan into `sink`, in playlist order, fetching ahead by
/// [`FETCH_WINDOW`] and decrypting as it goes.
///
/// Split from [`walk_plan`] so the fetch order, the decryption and the
/// cancel/progress wiring can be exercised without a Tauri application around
/// them.
#[cfg_attr(not(test), allow(dead_code))]
async fn write_segments<W, Cancelled, Segment>(
    plan: &DownloadPlan,
    keys: &HashMap<String, Vec<u8>>,
    headers: Option<&HashMap<String, String>>,
    sink: &mut W,
    cancelled: Cancelled,
    mut on_segment: Segment,
) -> Result<usize, String>
where
    W: AsyncWrite + Unpin,
    Cancelled: Fn() -> bool,
    Segment: FnMut(usize),
{
    write_segments_from(
        0,
        plan,
        keys,
        headers,
        sink,
        cancelled,
        |written| {
            on_segment(written);
            false
        },
        || {},
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn write_segments_from<W, Cancelled, Segment, Checkpoint>(
    start_index: usize,
    plan: &DownloadPlan,
    keys: &HashMap<String, Vec<u8>>,
    headers: Option<&HashMap<String, String>>,
    sink: &mut W,
    cancelled: Cancelled,
    mut on_segment: Segment,
    mut on_checkpoint: Checkpoint,
) -> Result<usize, String>
where
    W: AsyncWrite + Unpin,
    Cancelled: Fn() -> bool,
    Segment: FnMut(usize) -> bool,
    Checkpoint: FnMut(),
{
    /* Segments are fetched from spawned tasks, so the headers travel as a
    shared copy rather than a borrow. */
    let headers: Option<Arc<HashMap<String, String>>> =
        headers.map(|headers| Arc::new(headers.clone()));
    let mut queue: JoinSet<(usize, Result<Bytes, String>)> = JoinSet::new();
    let mut fetched: BTreeMap<usize, Bytes> = BTreeMap::new();
    let mut next_fetch = start_index;
    let mut next_write = start_index;

    loop {
        if cancelled() {
            return Err("已取消".to_owned());
        }

        while next_fetch < plan.segments.len() && queue.len() < FETCH_WINDOW {
            let index = next_fetch;
            let uri = plan.segments[index].uri.clone();
            let decrypt = decryptor(&plan.segments[index], keys);
            let headers = headers.clone();

            queue.spawn(async move {
                let data = http::fetch_bytes_with_headers(&uri, None, headers.as_deref()).await;
                let data = match data {
                    Ok((bytes, _content_type)) => bytes,
                    Err(err) => return (index, Err(format!("无法获取片段: {err}"))),
                };

                (
                    index,
                    match decrypt {
                        Some((key, iv)) => decrypt_segment(&data, &key, &iv),
                        None => Ok(data),
                    },
                )
            });

            next_fetch += 1;
        }

        let Some(joined) = queue.join_next().await else {
            break;
        };

        let (index, bytes) = joined.map_err(|err| format!("下载线程失败: {err}"))?;
        let data = match bytes {
            Ok(data) => data,
            Err(err) => {
                /* Flush whatever contiguous segments were already written so a
                   subsequent resume starts right at `next_write`. */
                let _ = sink.flush().await;
                on_checkpoint();
                return Err(err);
            }
        };
        fetched.insert(index, data);

        while let Some(data) = fetched.remove(&next_write) {
            if cancelled() {
                return Err("已取消".to_owned());
            }

            sink.write_all(&data)
                .await
                .map_err(|err| format!("写入失败: {err}"))?;
            next_write += 1;
            if on_segment(data.len()) {
                sink.flush()
                    .await
                    .map_err(|err| format!("写入失败: {err}"))?;
                on_checkpoint();
            }
        }
    }

    Ok(next_write)
}

/// Key material for a segment, when it is encrypted.
fn decryptor(
    segment: &PlanSegment,
    keys: &HashMap<String, Vec<u8>>,
) -> Option<([u8; 16], [u8; 16])> {
    let SegmentKey { uri, iv } = segment.key.as_ref()?;
    let key: [u8; 16] = keys.get(uri)?.as_slice().try_into().ok()?;
    Some((key, *iv))
}

/// `AES-128` segments are CBC-encrypted and padded to the block size. The
/// padding is stripped when it is well formed and left alone when the host got
/// it wrong — a few trailing bytes are better than a refused download.
fn decrypt_segment(data: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Result<Bytes, String> {
    if !data.len().is_multiple_of(16) {
        return Err(format!("加密片段长度不是 16 的倍数（{} 字节）", data.len()));
    }

    let mut buffer = data.to_vec();
    let plain = Aes128CbcDec::new(key.into(), iv.into())
        .decrypt_padded_mut::<NoPadding>(&mut buffer)
        .map_err(|err| format!("解密失败: {err}"))?;

    let keep = strip_pkcs7(plain).len();
    Ok(Bytes::copy_from_slice(&plain[..keep]))
}

/// Length of the payload once valid PKCS#7 padding is removed.
fn strip_pkcs7(data: &[u8]) -> &[u8] {
    let Some(&pad) = data.last() else {
        return data;
    };
    let pad = pad as usize;

    if pad == 0 || pad > 16 || pad > data.len() {
        return data;
    }

    match data[data.len() - pad..]
        .iter()
        .all(|&byte| byte as usize == pad)
    {
        true => &data[..data.len() - pad],
        false => data,
    }
}

fn remux_file(ts: &Path, mp4: &Path) -> Result<(), String> {
    let input = File::open(ts).map_err(|err| format!("无法读取 {}: {err}", ts.display()))?;
    let output = File::create(mp4).map_err(|err| format!("无法写入 {}: {err}", mp4.display()))?;

    let stats = remux::ts_to_mp4(BufReader::new(input), BufWriter::new(output))
        .map_err(|err| format!("转封装失败: {err}"))?;

    info!(
        "Remuxed {:.1}s ({} video / {} audio frames) into {}",
        stats.duration_secs,
        stats.video_frames,
        stats.audio_frames,
        mp4.display()
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Finishing touches: state, list entry, notification, OS progress
// ---------------------------------------------------------------------------

fn finish(task: &Arc<Task>, outcome: Result<PathBuf, String>) {
    match outcome {
        Ok(path) => {
            set_state(task, DownloadState::Completed);
            task.done
                .store(task.total.load(Ordering::Relaxed), Ordering::Relaxed);

            let mut item = snapshot(task);
            item.size = std::fs::metadata(&path)
                .map(|meta| meta.len())
                .unwrap_or(item.size);

            if let Err(err) = write_sidecar_blocking(&path, &item) {
                warn!("Cannot write sidecar for {}: {err}", path.display());
            }

            *task.part_path.lock() = None;
            persist_checkpoints(&task.app);

            notify(
                &task.app,
                "下载完成",
                &format!("{} 已保存到 {}", task.request.title, path.display()),
            );
        }
        Err(err) => {
            let cancelled = task.cancel.load(Ordering::Relaxed);
            set_state(
                task,
                match cancelled {
                    true => DownloadState::Cancelled,
                    false => DownloadState::Failed,
                },
            );
            *task.error.lock() = Some(err.clone());
            warn!("Download {} stopped: {err}", task.id);

            match cancelled {
                true => {
                    cleanup_partials(task);
                    notify(&task.app, "下载已取消", &task.request.title);
                }
                false => {
                    /* Keep the partial file on disk so resuming picks up from
                       the last checkpointed segment instead of restarting. */
                    notify(
                        &task.app,
                        "下载失败",
                        &format!("{}：{err}", task.request.title),
                    );
                }
            }

            persist_checkpoints(&task.app);
        }
    }

    /* Another download may still be running; only clear the bar when none is. */
    let running = TASKS
        .lock()
        .values()
        .any(|task| DownloadState::from_code(task.state.load(Ordering::Relaxed)).is_running());

    if running {
        clear_reported();
    } else {
        hide_progress_bar(&task.app);
    }
}

/// Removes whatever a failed task left in the download folder.
fn cleanup_partials(task: &Arc<Task>) {
    let Some(target) = task.path.lock().clone() else {
        return;
    };

    let parts = [
        target.with_extension("mp4.part"),
        target.with_extension("ts.part"),
    ];

    tauri::async_runtime::spawn(async move {
        for file in parts {
            let _ = tokio::fs::remove_file(&file).await;
        }
    });
}

fn snapshot(task: &Arc<Task>) -> DownloadItem {
    let total = task.total.load(Ordering::Relaxed);
    let done = task.done.load(Ordering::Relaxed);
    let state = DownloadState::from_code(task.state.load(Ordering::Relaxed));

    DownloadItem {
        id: task.id.clone(),
        url: task.request.url.clone(),
        title: task.request.title.clone(),
        source: task.request.source.clone(),
        cover: task.request.cover.clone(),
        episode: task.request.episode.clone(),
        path: match state {
            DownloadState::Completed => task
                .path
                .lock()
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            _ => String::new(),
        },
        size: task.bytes.load(Ordering::Relaxed),
        duration: *task.duration.lock(),
        state,
        progress: match total {
            0 => 0.0,
            _ => (done as f32 / total as f32).clamp(0.0, 1.0),
        },
        segments_done: done,
        segments_total: total,
        error: task.error.lock().clone(),
        created_at: task.created_at,
    }
}

impl Task {
    fn cancel_check(&self) -> Result<(), String> {
        match self.cancel.load(Ordering::Relaxed) {
            true => Err("已取消".to_owned()),
            false => Ok(()),
        }
    }
}

fn set_state(task: &Arc<Task>, state: DownloadState) {
    task.state.store(state.code(), Ordering::Relaxed);
}

/// Forgets the last percentage pushed to the OS bar.
#[cfg(desktop)]
fn clear_reported() {
    REPORTED.lock().take();
}

#[cfg(mobile)]
fn clear_reported() {}

/// Publishes progress to the window's progress bar as one percentage across
/// every running download, so the bar does not flicker between tasks.
///
/// The progress bar is a desktop window API; Android has no such surface, so
/// the mobile build keeps the same calls and does nothing.
#[cfg(desktop)]
fn report_progress(task: &Arc<Task>) {
    let (done, total) = TASKS
        .lock()
        .values()
        .filter(|known| {
            DownloadState::from_code(known.state.load(Ordering::Relaxed))
                == DownloadState::Downloading
        })
        .fold((0u64, 0u64), |(done, total), known| {
            (
                done + known.done.load(Ordering::Relaxed),
                total + known.total.load(Ordering::Relaxed),
            )
        });

    if total == 0 {
        return;
    }

    let percent = (done.saturating_mul(100) / total).min(100);

    {
        let mut reported = REPORTED.lock();
        if *reported == Some(percent) {
            return;
        }
        *reported = Some(percent);
    }

    if let Some(window) = task.app.get_webview_window("main") {
        let _ = window.set_progress_bar(ProgressBarState {
            status: Some(ProgressBarStatus::Normal),
            progress: Some(percent),
        });
    }
}

#[cfg(mobile)]
fn report_progress(_task: &Arc<Task>) {}

#[cfg(desktop)]
fn show_indeterminate(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_progress_bar(ProgressBarState {
            status: Some(ProgressBarStatus::Indeterminate),
            progress: None,
        });
    }
}

#[cfg(mobile)]
fn show_indeterminate(_app: &AppHandle) {}

#[cfg(desktop)]
fn hide_progress_bar(app: &AppHandle) {
    REPORTED.lock().take();

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_progress_bar(ProgressBarState {
            status: Some(ProgressBarStatus::None),
            progress: None,
        });
    }
}

#[cfg(mobile)]
fn hide_progress_bar(_app: &AppHandle) {}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let notifications = app.notification();

    /* Desktop grants this; Android asks the viewer the first time, which is the
    only moment a download notification is worth interrupting them for. */
    if !matches!(
        notifications.permission_state(),
        Ok(PermissionState::Granted)
    ) {
        let _ = notifications.request_permission();
    }

    if let Err(err) = notifications.builder().title(title).body(body).show() {
        /* A denied permission must not fail the download. */
        warn!("Cannot show notification: {err}");
    }
}

// ---------------------------------------------------------------------------
// Folder inventory
// ---------------------------------------------------------------------------

async fn read_sidecars(root: &Path) -> Vec<DownloadItem> {
    let mut items = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(root).await else {
        return items;
    };

    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();

        if path.extension().and_then(|ext| ext.to_str()) != Some(SIDECAR_EXTENSION) {
            continue;
        }

        let Ok(text) = tokio::fs::read_to_string(&path).await else {
            continue;
        };
        let Ok(mut item) = serde_json::from_str::<DownloadItem>(&text) else {
            continue;
        };

        /* A sidecar whose media file is gone is not a download any more. */
        let Ok(meta) = tokio::fs::metadata(&item.path).await else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }

        item.size = meta.len();
        item.progress = 1.0;
        item.state = DownloadState::Completed;
        items.push(item);
    }

    items
}

fn write_sidecar_blocking(media: &Path, item: &DownloadItem) -> Result<(), String> {
    let sidecar = media.with_extension(SIDECAR_EXTENSION);
    let json =
        serde_json::to_string_pretty(item).map_err(|err| format!("无法序列化列表项: {err}"))?;

    std::fs::write(&sidecar, json).map_err(|err| format!("无法写入 {}: {err}", sidecar.display()))
}

async fn remove_files(media: &Path) {
    let _ = tokio::fs::remove_file(media).await;
    let _ = tokio::fs::remove_file(media.with_extension(SIDECAR_EXTENSION)).await;
}

/// Title (and episode) reduced to something every filesystem accepts.
fn file_stem(request: &DownloadRequest) -> String {
    let title = sanitize(&request.title);

    let stem = match &request.episode {
        Some(episode) if !episode.trim().is_empty() && !request.title.contains(episode.trim()) => {
            format!("{title} - {}", sanitize(episode))
        }
        _ => title,
    };

    match stem.is_empty() {
        true => "NeoTV 下载".to_owned(),
        false => stem,
    }
}

fn sanitize(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            character if character.is_control() => ' ',
            character => character,
        })
        .collect();

    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(['.', ' ']).to_owned();

    trimmed.chars().take(MAX_STEM_CHARS).collect()
}

/// Appends ` (2)`, ` (3)` … until the name is free; the sidecar counts as taken,
/// so a finished download is never overwritten.
async fn unique_stem(root: &Path, stem: &str) -> String {
    let mut candidate = stem.to_owned();
    let mut index = 2;

    while exists(root, &candidate).await {
        candidate = format!("{stem} ({index})");
        index += 1;
    }

    candidate
}

async fn exists(root: &Path, stem: &str) -> bool {
    tokio::fs::metadata(root.join(format!("{stem}.mp4")))
        .await
        .is_ok()
        || tokio::fs::metadata(root.join(format!("{stem}.{SIDECAR_EXTENSION}")))
            .await
            .is_ok()
}

/// Whether two requests are for the same episode. The URL carries the source's
/// identity; the title and episode label decide the file name.
fn same_download(left: &DownloadRequest, right: &DownloadRequest) -> bool {
    left.url == right.url && left.title == right.title && left.episode == right.episode
}

fn new_id(request: &DownloadRequest) -> String {
    let mut hasher = Sha256::new();
    hasher.update(request.url.as_bytes());
    hasher.update(request.title.as_bytes());
    hasher.update(now_nanos().to_be_bytes());

    hex::encode(&hasher.finalize()[..8])
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short H.264/AAC transport stream, or `None` when ffmpeg is missing.
    fn sample_ts() -> Option<Vec<u8>> {
        let output = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=25",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=44100",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-bf",
                "2",
                "-c:a",
                "aac",
                "-f",
                "mpegts",
                "pipe:1",
            ])
            .output()
            .ok()?;

        (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
    }

    /// Serves byte routes on a throwaway port for the duration of the test.
    async fn serve(routes: Vec<(String, Vec<u8>)>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes = Arc::new(routes);

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let routes = Arc::clone(&routes);
                tokio::spawn(async move {
                    let mut request = [0u8; 2048];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or("/");

                    let body = routes
                        .iter()
                        .find(|(route, _)| route == path)
                        .map(|(_, body)| body.clone())
                        .unwrap_or_default();

                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                });
            }
        });

        format!("http://{addr}")
    }

    /// [`serve`], keeping the request head of every hit so a test can see
    /// which headers actually travelled.
    async fn serve_recording(routes: Vec<(String, Vec<u8>)>) -> (String, Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes = Arc::new(routes);
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        let recorder = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let routes = Arc::clone(&routes);
                let recorder = Arc::clone(&recorder);
                tokio::spawn(async move {
                    let mut request = [0u8; 2048];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or("/");
                    recorder.lock().push(request.clone());

                    let body = Arc::clone(&routes)
                        .iter()
                        .find(|(route, _)| route == path)
                        .map(|(_, body)| body.clone())
                        .unwrap_or_default();

                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                });
            }
        });

        (format!("http://{addr}"), seen)
    }

    /// AES-128-CBC with the PKCS#7 padding HLS hosts apply.
    fn seal(data: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Vec<u8> {
        use cbc::cipher::BlockEncryptMut;

        let pad = 16 - data.len() % 16;
        let mut buffer = data.to_vec();
        buffer.resize(buffer.len() + pad, pad as u8);
        let len = buffer.len();

        cbc::Encryptor::<Aes128>::new(key.into(), iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut buffer, len)
            .unwrap()
            .to_vec()
    }

    /// The whole download path: playlist in, decrypted MPEG-TS out, MP4 on disk.
    #[tokio::test]
    async fn a_sealed_playlist_walks_into_a_playable_mp4() {
        let Some(ts) = sample_ts() else {
            return;
        };

        let key = [7u8; 16];
        let packets = ts.len() / 188;
        let per_segment = packets / 3;

        let mut plain = Vec::new();
        let mut routes: Vec<(String, Vec<u8>)> = vec![(
            "/index.m3u8".to_owned(),
            b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n\
              #EXT-X-KEY:METHOD=AES-128,URI=\"/key\"\n\
              #EXTINF:0.67,\n/s0.ts\n#EXTINF:0.67,\n/s1.ts\n#EXTINF:0.66,\n/s2.ts\n\
              #EXT-X-ENDLIST\n"
                .to_vec(),
        )];
        routes.push(("/key".to_owned(), key.to_vec()));

        for index in 0..3 {
            let start = index * per_segment * 188;
            let end = match index {
                2 => ts.len(),
                _ => (index + 1) * per_segment * 188,
            };
            let segment = &ts[start..end];
            plain.extend_from_slice(segment);

            let mut iv = [0u8; 16];
            iv[15] = index as u8;
            routes.push((format!("/s{index}.ts"), seal(segment, &key, &iv)));
        }

        let base = serve(routes).await;
        let content = m3u8::fetch_content(&format!("{base}/index.m3u8"), true)
            .await
            .unwrap();
        let plan = m3u8::download_plan(&content);
        assert_eq!(plan.segments.len(), 3);
        let keys = resolve_keys(&plan, None).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let ts_path = dir.path().join("download.ts");
        let mp4_path = dir.path().join("download.mp4");

        let mut sink = tokio::io::BufWriter::new(tokio::fs::File::create(&ts_path).await.unwrap());
        let written = write_segments(&plan, &keys, None, &mut sink, || false, |_| {})
            .await
            .unwrap();
        sink.flush().await.unwrap();
        drop(sink);

        assert_eq!(written, 3);
        let downloaded = std::fs::read(&ts_path).unwrap();
        assert_eq!(
            downloaded, plain,
            "decrypted segments must match the source"
        );

        let mut out = std::fs::File::create(&mp4_path).unwrap();
        remux::ts_to_mp4(std::io::Cursor::new(&downloaded), &mut out).unwrap();
        out.sync_all().unwrap();
        drop(out);

        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name",
                "-of",
                "csv=p=0",
            ])
            .arg(&mp4_path)
            .output()
            .unwrap();
        let codecs = String::from_utf8_lossy(&probe.stdout);
        assert!(codecs.contains("h264"), "unexpected codecs: {codecs}");
        assert!(codecs.contains("aac"), "unexpected codecs: {codecs}");

        let decode = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&mp4_path)
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            decode.stderr.is_empty(),
            "ffmpeg complained: {}",
            String::from_utf8_lossy(&decode.stderr)
        );
    }

    #[tokio::test]
    async fn a_cancelled_walk_stops_before_writing_anything() {
        let routes = vec![(
            "/index.m3u8".to_owned(),
            b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\n/s0.ts\n".to_vec(),
        )];
        let base = serve(routes).await;
        let content = m3u8::fetch_content(&format!("{base}/index.m3u8"), true)
            .await
            .unwrap();
        let plan = m3u8::download_plan(&content);

        let mut sink =
            tokio::io::BufWriter::new(tempfile::tempfile().map(tokio::fs::File::from_std).unwrap());
        let result = write_segments(&plan, &HashMap::new(), None, &mut sink, || true, |_| {}).await;

        assert_eq!(result, Err("已取消".to_owned()));
        drop(sink);
    }

    /// A 番剧 download is gated twice: the rule's UA opens the playlist, and
    /// the same UA has to open its key and its segments or every fetch 403s.
    #[tokio::test]
    async fn a_rules_headers_reach_the_playlist_key_and_segments() {
        let key = [5u8; 16];
        let iv = [0u8; 16];
        let routes = vec![
            (
                "/index.m3u8".to_owned(),
                b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n\
                  #EXT-X-MEDIA-SEQUENCE:0\n\
                  #EXT-X-KEY:METHOD=AES-128,URI=\"/key\"\n\
                  #EXTINF:2,\n/s0.ts\n#EXT-X-ENDLIST\n"
                    .to_vec(),
            ),
            ("/key".to_owned(), key.to_vec()),
            ("/s0.ts".to_owned(), seal(&[7u8; 32], &key, &iv)),
        ];
        let (base, seen) = serve_recording(routes).await;

        let request = DownloadRequest {
            url: format!("{base}/index.m3u8"),
            title: "葬送的芙莉莲".to_owned(),
            source: Some("演示规则".to_owned()),
            cover: None,
            episode: Some("第 1 集".to_owned()),
            headers: BTreeMap::from([
                (
                    "referer".to_owned(),
                    "https://rule.example/play/1".to_owned(),
                ),
                ("user-agent".to_owned(), "RuleUA/1.0".to_owned()),
            ]),
        };
        let headers = header_map(&request);

        let plan = prepare_plan(&request.url, headers.as_ref()).await.unwrap();
        let keys = resolve_keys(&plan, headers.as_ref()).await.unwrap();
        let mut sink =
            tokio::io::BufWriter::new(tempfile::tempfile().map(tokio::fs::File::from_std).unwrap());
        let written = write_segments(&plan, &keys, headers.as_ref(), &mut sink, || false, |_| {})
            .await
            .unwrap();
        sink.flush().await.unwrap();
        drop(sink);

        assert_eq!(written, 1);

        let seen = seen.lock();
        let paths: Vec<&str> = seen
            .iter()
            .filter_map(|head| head.split_whitespace().nth(1))
            .collect();
        assert_eq!(paths, ["/index.m3u8", "/key", "/s0.ts"], "{seen:?}");

        for head in seen.iter() {
            let head = head.to_ascii_lowercase();
            assert!(head.contains("user-agent: ruleua/1.0"), "{head}");
            assert!(
                head.contains("referer: https://rule.example/play/1"),
                "{head}"
            );
        }
    }

    fn request(title: &str, url: &str, episode: Option<&str>) -> DownloadRequest {
        DownloadRequest {
            url: url.to_owned(),
            title: title.to_owned(),
            source: Some("ffzy".to_owned()),
            cover: None,
            episode: episode.map(str::to_owned),
            headers: BTreeMap::new(),
        }
    }

    #[test]
    fn the_same_episode_is_one_download() {
        let first = request("狂飙", "https://cdn/a/index.m3u8", Some("第01集"));
        assert!(same_download(&first, &first.clone()));

        /* A different line for the same episode is a different file. */
        assert!(!same_download(
            &first,
            &request("狂飙", "https://cdn/b/index.m3u8", Some("第01集"))
        ));
        /* And so is the next episode of the same line. */
        assert!(!same_download(
            &first,
            &request("狂飙", "https://cdn/a/index.m3u8", Some("第02集"))
        ));
    }

    #[test]
    fn titles_lose_what_filesystems_refuse() {
        assert_eq!(
            sanitize(" 流浪地球: 2 / 导演剪辑版 "),
            "流浪地球 2 导演剪辑版"
        );
        assert_eq!(sanitize("a\u{0}b"), "a b");
        assert_eq!(sanitize("..."), "");
    }

    #[test]
    fn long_titles_are_cut_by_characters_not_bytes() {
        let stem = sanitize(&"流".repeat(200));
        assert_eq!(stem.chars().count(), MAX_STEM_CHARS);
    }

    #[test]
    fn an_episode_is_part_of_the_file_name_only_once() {
        let request = DownloadRequest {
            url: "https://cdn.example/x/index.m3u8".to_owned(),
            title: "狂飙 第01集".to_owned(),
            source: None,
            cover: None,
            episode: Some("第01集".to_owned()),
            headers: BTreeMap::new(),
        };
        assert_eq!(file_stem(&request), "狂飙 第01集");

        let film = DownloadRequest {
            episode: None,
            ..request
        };
        assert_eq!(file_stem(&film), "狂飙 第01集");
    }

    #[test]
    fn pkcs7_padding_is_stripped_when_it_is_valid() {
        let mut data = vec![7u8; 32];
        data[28..].fill(4);
        assert_eq!(strip_pkcs7(&data).len(), 28);

        /* A block of zeroes is not padding. */
        assert_eq!(strip_pkcs7(&[0u8; 16]).len(), 16);
        /* A bogus length is not padding either. */
        assert_eq!(strip_pkcs7(&[1u8, 2, 3, 17]).len(), 4);
    }

    #[test]
    fn an_aes_segment_round_trips() {
        use cbc::cipher::BlockEncryptMut;

        let key = [9u8; 16];
        let iv = [3u8; 16];
        /* 52 bytes of payload plus 12 bytes of padding: a whole number of AES
        blocks, the way a segment arrives from the host. */
        let mut payload = vec![42u8; 48];
        payload.extend_from_slice(&[12u8; 4]);
        let expected = payload.clone();

        payload.resize(payload.len() + 16 - payload.len() % 16, 12);
        let plain_len = payload.len();
        let sealed = cbc::Encryptor::<Aes128>::new(&key.into(), &iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut payload, plain_len)
            .unwrap()
            .to_vec();
        payload.clear();

        let opened = decrypt_segment(&sealed, &key, &iv).unwrap();
        assert_eq!(&opened[..], &expected[..]);
    }
}
