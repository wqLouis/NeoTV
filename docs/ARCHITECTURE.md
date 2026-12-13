# NeoTV Architecture

## Overview

A modern video streaming application built with **Tauri 2.x** (Rust backend) and **SvelteKit 3 / Svelte 5** (TypeScript frontend). Supports Windows, macOS, Linux, and Android.

## Tech Stack

| Layer       | Technology                                | Purpose                          |
| ----------- | ----------------------------------------- | -------------------------------- |
| Framework   | Tauri 2.x                                 | Native desktop/mobile app shell  |
| Frontend    | SvelteKit 3, Svelte 5, TypeScript         | Reactive UI                      |
| Styling     | TailwindCSS v4 + owned primitives         | Liquid Glass tokens + components |
| Overlays    | native `<dialog>` + `closedby`            | Accessible modals                |
| Video       | hls.js + RustLoader                       | HLS stream playback              |
| State       | Svelte `$state` stores                    | Reactive state management        |
| HTTP        | reqwest (Rust)                            | Proxied HTTP requests            |
| Logging     | log + tauri-plugin-log                    | Stdout + rotating log file       |
| Cache       | moka (weighted, concurrent) + MessagePack | Image & data caching             |
| Transcoding | FFmpeg                                    | Hardware-accelerated transcoding |

## Project Structure

```
NeoTV/
├── src/                              # Frontend (SvelteKit)
│   ├── lib/                          # imported as `#lib/*` (package.json subpath imports)
│   │   ├── api/                     # API clients
│   │   │   ├── bangumi.ts           # Bangumi discovery (thin client over the anime mod)
│   │   │   ├── constants.ts         # API endpoints & filter config
│   │   │   ├── douban.ts            # Douban API integration
│   │   │   └── search.ts            # Aggregated video search
│   │   ├── components/               # App-specific components
│   │   │   ├── CachedImage.svelte
│   │   │   ├── Modal.svelte
│   │   │   ├── PlayerControls.svelte
│   │   │   ├── PlayerSettingsPopup.svelte
│   │   │   ├── TrafficLights.svelte
│   │   │   ├── VideoPlayer.svelte
│   │   │   ├── VideoSourceOverlay.svelte
│   │   │   └── ui/sonner/sonner.svelte
│   │   ├── mods/anime/              # 番剧 mod (grid, source panel, player, rules UI)
│   │   ├── ui/                       # Owned design-system primitives
│   │   │   ├── Button.svelte
│   │   │   ├── Chip.svelte
│   │   │   ├── EmptyState.svelte
│   │   │   ├── Menu.svelte
│   │   │   ├── PosterCard.svelte
│   │   │   ├── SearchField.svelte
│   │   │   ├── SegmentedControl.svelte
│   │   │   ├── SettingsGroup.svelte
│   │   │   ├── SettingsRow.svelte
│   │   │   ├── Shelf.svelte
│   │   │   ├── Spinner.svelte
│   │   │   ├── Switch.svelte
│   │   │   └── menu-types.ts
│   │   ├── stores/                      # Reactive stores
│   │   │   ├── settings.svelte.ts
│   │   │   ├── history.svelte.ts
│   │   │   ├── favourites.svelte.ts
│   │   │   ├── search.svelte.ts
│   │   │   ├── theme.svelte.ts
│   │   │   └── modal.svelte.ts
│   │   ├── utils/
│   │   │   ├── format.ts                # Duration & relative time
│   │   │   ├── ranking.ts               # Search result ranking
│   │   │   └── speedTest.ts             # Source speed testing
│   │   ├── cache.ts                     # Image caching
│   │   └── utils.ts                     # cn() + type helpers
│   ├── routes/
│   │   ├── +layout.svelte               # App shell with sidebar nav
│   │   ├── +page.svelte                 # Home (Douban recommendations + 番剧 on Bangumi)
│   │   ├── browse/+page.svelte          # Browse (Douban genres, or 番剧 when ?type=anime)
│   │   ├── search/+page.svelte          # Search across sources
│   │   ├── player/+page.svelte          # Video player
│   │   ├── library/+page.svelte         # Favourites + watch history
│   │   ├── history/+page.svelte         # Redirect into /library
│   │   ├── favourites/+page.svelte      # Redirect into /library
│   │   └── settings/+page.svelte        # App settings
│   ├── hooks.ts                         # Route reroute hook
│   ├── hooks.server.ts                  # Server handle hook
│   └── service-worker.js                # Basic service worker
├── src-tauri/                           # Rust backend
│   ├── src/
│   │   ├── lib.rs                       # Tauri app setup, plugin registration
│   │   ├── main.rs                      # Entry point (calls lib::run)
│   │   ├── commands.rs                  # Tauri command handlers (thin adapters)
│   │   ├── api.rs                       # Generic HTTP proxy command support
│   │   ├── cache.rs                     # moka memory cache + MessagePack disk cache
│   │   ├── config.rs                    # Compile-time (phf) API source catalogue
│   │   ├── error.rs                     # AppError (thiserror) + HttpError DTO
│   │   ├── gst_check.rs                 # Linux gst-libav detection
│   │   ├── http.rs                      # Shared HTTP client + URL helpers
│   │   ├── media/                       # HLS pipeline (playlists, prefetch, download → MP4)
│   │   │   ├── m3u8.rs                  # M3U8 parsing, ad filtering, URL rewrite
│   │   │   ├── preloader.rs             # HLS segment prefetcher (proactive cache)
│   │   │   ├── downloader.rs            # Offline downloads (playlist → MP4 on disk)
│   │   │   └── remux/                   # MPEG-TS → MP4 (mod.rs + mp4.rs writer)
│   │   ├── mods/                       # Self-contained feature mods
│   │   │   └── anime/                  # Kazumi rule engine + Bangumi discovery
│   │   ├── network.rs                   # Active network identification
│   │   ├── speedtest.rs                 # API source latency/throughput probes
│   │   └── storage.rs                   # History & favourites persistence
│   ├── mobile/android/                  # Android host sources copied into gen/ by CI
│   │   └── app/src/main/               # MainActivity.kt (FileProvider), AnimeProbe{Plugin,Host}.kt
│   └── tauri.conf.json                  # Tauri configuration
├── scripts/                             # Build scripts
├── static/                              # Static assets (favicon, robots.txt)
└── docs/                                # Documentation
```

## Architecture Layers

### 1. Frontend (Svelte 5)

The frontend is a SvelteKit static app. It handles:

- **UI rendering**: Components, layouts, theming via TailwindCSS
- **State management**: Svelte 5 `$state` stores for settings, history, favorites
- **Keyboard navigation**: native focus order plus player keyboard shortcuts
- **Video player**: HLS.js integration with a custom `RustLoader` class that proxies segment requests through Rust
- **API calls**: All HTTP requests go through Tauri `invoke()` → Rust backend → remote server (avoids CORS)

#### Frontend conventions

- Configuration lives in `vite.config.ts` (`sveltekit({ adapter, compilerOptions })`); there is no `svelte.config.js` (SvelteKit 3).
- `src/lib` is imported as `#lib/*` through the `imports` map in `package.json`; the matching `paths` in `tsconfig.json` keeps TypeScript in sync.
- Overlays use the native `<dialog>` element with `closedby="any"` and `showModal()`; Esc, the platform back gesture, and light dismiss work without custom code.
- Theme overrides are stored in `localStorage`, pre-applied by an inline script in `app.html`, and mirrored to `<meta name="color-scheme">` so both `light-dark()` colours and native UI (scrollbars, form controls) follow the choice.
- The interface scale (90–125%) is also pre-applied in `app.html` as `--ui-scale`; `<html>` uses it as `zoom`, viewport-sized surfaces read `--app-h`/`--app-w`, and top-layer popovers convert visual coordinates back to layout px with `getUiScale()`.

#### Toolchain pins

- `typescript` stays on 6.x: SvelteKit 3 requires TypeScript 7.1+ when a 7.x compiler is installed, and 7.0.x is rejected.
- `acorn` is pinned to 8.18.0 via `overrides`; acorn 8.19 breaks `@sveltejs/acorn-typescript` while parsing some `.svelte` files in `node_modules`.

#### Key Components

| Component                                       | Purpose                                                               |
| ----------------------------------------------- | --------------------------------------------------------------------- |
| `VideoPlayer.svelte`                            | Main player: HLS.js, RustLoader, keyboard controls, error recovery    |
| `VideoSourceOverlay.svelte`                     | Source selection panel — searches all APIs, ranks by relevance        |
| `src/lib/mods/anime/AnimeSourcesOverlay.svelte` | 番剧 source panel — Bangumi subject plus hits from every enabled rule |
| `ui/PosterCard.svelte`                          | Poster tile with rating, meta and a right-click menu                  |
| `ui/Shelf.svelte`                               | Snap-scrolling poster rail with hover chevrons                        |
| `CachedImage.svelte`                            | Lazy-loaded image with Rust disk caching                              |
| `Modal.svelte`                                  | Confirm dialog built on the native `<dialog>` element                 |
| `TrafficLights.svelte`                          | macOS-style window controls for Windows/Linux                         |

#### Keyboard navigation

Every interactive element follows the browser's native focus order (`Tab`/`Shift+Tab`),
so no custom spatial-navigation layer is required. The player adds media shortcuts
(Space/K, ←/→ ±5s, Shift+←/→ ±30s, J/L ±10s, ArrowUp/Down volume, M, F) and overlays
use `<dialog>` so Esc and the platform back gesture dismiss them.

#### Routes

| Route            | Purpose                                                                |
| ---------------- | ---------------------------------------------------------------------- |
| `/`              | Home — Douban recommendations (hot/new movies/TV) plus 番剧 on Bangumi |
| `/browse`        | Browse Douban genres, or 番剧 discovery with `?type=anime`             |
| `/search`        | Search across all API sources or filter Douban                         |
| `/player?id=...` | Full-screen video player                                               |
| `/history`       | Watch history (persisted via Rust)                                     |
| `/favourites`    | Saved favorites (persisted via Rust)                                   |
| `/settings`      | App settings, API selection, speed test, 番剧 sources                  |

### 2. Rust Backend (Tauri)

The Rust backend provides everything the frontend can't do from the browser:

- **HTTP proxying** — fetch remote content with proper headers, avoid CORS
- **M3U8 processing** — parse playlists, filter ads, resolve variant playlists, rewrite relative URLs to absolute
- **Segment prefetching** — proactive HLS segment cache for instant playback
- **Caching** — weighted in-memory (moka) + MessagePack disk cache for images and API responses
- **Persistence** — history and favorites stored as JSON files
- **Speed testing** — measure API source latency and throughput
- **Platform integration** — detect missing codecs (gst-libav on Linux), identify WiFi network, window controls
- **Logging** — `log` macros routed to stdout and a rotating file in the OS log directory (`tauri-plugin-log`)

#### Key Modules

| Module                | Responsibility                                                                                                                                                                                                                                                                                       |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `commands.rs`         | Tauri commands exposed via `invoke()`; each one delegates to a module below                                                                                                                                                                                                                          |
| `mods/anime/`         | Kazumi-compatible rule engine and Bangumi discovery; own state under `app_data/mods/anime/`. `probe.rs` owns the media-sniff policy, the injected scripts and the timeout budget; `probe_mobile.rs` (`cfg(target_os = "android")`) hands that to the `AnimeProbePlugin` bridge and owns nothing else |
| `api.rs`              | Generic HTTP proxy: method/header validation, per-call timeout on the shared client                                                                                                                                                                                                                  |
| `media/m3u8.rs`       | Playlist detection, variant selection via `m3u8-rs`, ad filtering, URI absolutisation                                                                                                                                                                                                                |
| `media/preloader.rs`  | Byte-bounded moka cache filled by a bounded pool of segment workers                                                                                                                                                                                                                                  |
| `media/downloader.rs` | Offline downloads: playlist walk, AES-128, progress, sidecars, OS progress and notifications                                                                                                                                                                                                         |
| `media/remux/`        | Pure-Rust MPEG-TS → MP4 remux (H.264/AAC), no ffmpeg                                                                                                                                                                                                                                                 |
| `cache.rs`            | Weighted moka memory tier with MessagePack files on disk and per-entry TTLs                                                                                                                                                                                                                          |
| `config.rs`           | API source catalogue as a `phf::Map` (perfect hashing, no lazy init); see [API_SOURCES.md](API_SOURCES.md)                                                                                                                                                                                           |
| `storage.rs`          | `parking_lot::RwLock`-guarded history/favourites with atomic JSON writes                                                                                                                                                                                                                             |
| `speedtest.rs`        | Source latency and throughput probes, results cached per source                                                                                                                                                                                                                                      |
| `network.rs`          | Active network identifier (Wi-Fi SSID via `iw`/`nmcli` on Linux)                                                                                                                                                                                                                                     |
| `http.rs`             | One pooled `reqwest::Client` plus `url`-based base/resolve helpers                                                                                                                                                                                                                                   |
| `error.rs`            | `AppError` (thiserror) internally, `HttpError` at the IPC boundary                                                                                                                                                                                                                                   |
| `gst_check.rs`        | Linux GStreamer libav codec detection (Linux-only)                                                                                                                                                                                                                                                   |

### 3. Video Playback Architecture

```
User clicks play on a source
       │
       ▼
VideoSourceOverlay → search all APIs → rank results → group by name
       │
       ▼
Navigate to /player?id=...&source=...
       │
       ▼
player/+page.svelte:
  processVideoUrl() → if M3U8, invoke('fetch_media_url')
       │                                │
       │                    ┌───────────┴───────────┐
       │                    ▼                       ▼
       │               Success                  Error (fallback)
       │                    │                       │
       ▼                    ▼                       ▼
  VideoPlayer.svelte ◄─────┴───────────────────────┘
       │
       ├── type='native' ────► HTML5 <video> element
       │
       └── type='hls' ───────► initHls()
                                    │
                            RustLoader class
                            (custom hls.js loader)
                                    │
                    ┌───────────────┼───────────────┐
                    ▼               ▼               ▼
          fetch_hls_m3u8     fetch_hls_segment   preloader
          (manifest)          (segment data)     (background)
                                                    │
                                              PRELOADER.start()
                                              pre-fetches segments
```

### 3.1 Video enhancement (planned — not implemented)

Upscaling and frame-rate boost do not exist yet. The intended design is in
[VSR_ARCHITECTURE.md](VSR_ARCHITECTURE.md) and is summarised as:

- A Tauri-free `vsr` crate in `src-tauri/src/vsr/` (probe → plan → budget governor →
  per-platform backends), plus a `player/` module that wraps libmpv with an explicit
  `PresentationMode::{ChildSurface, Canvas}` switch.
- Two attachment seams: mpv user shaders (`--glsl-shaders`, all platforms, ships first)
  and a Rust-owned canvas that receives mpv's render-API output at source resolution
  so vendor backends (NVIDIA D3D11 video-processor extension / RTX Video SDK, Intel
  VPE, AMD AMF HQ Scaler, Apple MetalFX) can run in between.
- Nothing is wired into the current hls.js player, and the mpv migration itself is a
  prerequisite.

### 4. Segment Prefetcher (Preloader)

The preloader proactively caches HLS segments in the background so they're available instantly when hls.js requests them.

```
PRELOADER.start(content, base_url)
    │
    ├── Resolve all segment URLs from the playlist
    ├── Build a fresh byte-bounded moka cache
    └── Spawn N workers (default: 6) that claim segments by index

Cache (moka, weight = segment size)
├── max_capacity = configured budget (512 MB default)
├── sharded, concurrent, lock-free reads
└── LRU/TinyLFU eviction handled by the cache

The cache is memory-only: segments are deliberately not persisted, since a
stale segment is worse than a refetch. The budget in Settings caps this tier.

   Workers need no locks: they insert into the shared cache and any
   segment evicted before playback is refetched by `get_or_fetch`.
```

### 4b. Offline Downloads

A download is one playlist walked once, written as a single MP4 into the
viewer's own video folder — `~/Videos/NeoTV` on Windows/Linux, `~/Movies/NeoTV`
on macOS, the app data directory when the platform has no video folder. 设置 →
下载 can point that at any folder (`download_set_directory`, remembered in the
app config directory as `download-folder.json`); a folder that has since been
deleted falls back to the default instead of failing every download, and the
list reads the sidecars of **both** folders so switching does not hide files
that are already on disk.

```
download_start(request)                      gives back the queue entry at once
    │
    ├── fetch_content(url, ad_filtering = true)   same playlist walk the player does,
    │                                             so advert splices are never downloaded
    ├── m3u8::download_plan(content)              segments, durations, AES-128 keys, EXT-X-MAP
    ├── fetch segments, 4 at a time, written in order
    │      AES-128 → decrypted (PKCS#7 stripped) before it touches the file
    ├── MPEG-TS     → remux::ts_to_mp4            H.264/AAC remux, ffmpeg not required
    │   or fMP4     → init + fragments concatenate into a valid fragmented MP4
    ├── rename .part → <title>.mp4
    └── write <title>.json sidecar
```

- **Queue**: two downloads walk their playlist at a time (`MAX_CONCURRENT`);
  everything else sits in `queued`, holding a slot request on a semaphore, which
  is what the list already draws as 排队中. A season handed over in one tap
  therefore costs two playlists' worth of connections, not a hundred. The UI
  never opens one download per episode by hand: `components/EpisodeDownloadPicker`
  collects the chosen episodes and hands them to the same command.
- **List**: `download_list` returns the in-process tasks first (with live
  progress) and then every sidecar in the folder, so the list survives restarts
  and stays meaningful if the folder is moved. Each item carries its source
  `url`, so a failed download can be queued again without going back through
  playback, and `download_start` hands back the running task when the same
  episode is asked for twice.
- **Surface**: 下载 is the third segment of 片库's tab group
  (`/library?tab=downloads`), beside 收藏 and 历史 — the app's list grammar, not
  a separate destination. The player adds a 下载本集 chip next to 选集; the list
  polls `download_list` only while that tab is mounted and the document is
  visible. Two more ways in share the same walker: 右键 → 下载 on a poster
  (`utils/download-title.ts`) searches with the viewer's own sources and keeps
  the first line that answers with a playlist, and a line row in the source
  panel downloads that line's first playable episode. A folder picker is the one
  desktop-only piece (`tauri-plugin-dialog`, `dialog:allow-open`), because
  Android keeps downloads in app-private storage.
- **Progress**: atomics per task; the window's OS progress bar (taskbar / Dock /
  launcher) shows one percentage averaged over all running downloads, and turns
  indeterminate while the remux runs. `download_cancel` flips a flag the writer
  checks between segments and removes the partial file.
- **Notifications**: `tauri-plugin-notification` reports completion, failure and
  cancellation. On Android the plugin needs its runtime permission.
- **Background**: Android stops an app's process once the activity is gone, so a
  downloader living in that process needs a promise the system recognises. The
  downloads store tells the host over the `NeoTVAndroid` bridge whenever the set
  of running tasks changes (`setDownloading(active, label)`), and
  `DownloadService.kt` turns that into a `dataSync` foreground service with one
  low-importance ongoing notification. The service is lowered when the last task
  settles; the queue, progress, OS progress bar and completion notification all
  stay in Rust.
- **Codecs**: H.264 + AAC only. HEVC sources fail with a clear error rather than
  producing a broken file.

### 5. Caching Strategy

#### Image Cache

- Weighted in-memory cache (moka) backed by MessagePack files named after the URL's SHA-256
- Images are base64-encoded and returned as data URLs
- TTL: 1 hour for cached responses

#### API Response Cache

- HTTP responses cached in both tiers for 10 minutes (per-entry TTL)
- Used by `make_http_request` for CMS search queries
- Keyed by URL, so only a bodiless `GET` may read or write it; a `POST` would
  otherwise be served another request's answer
- Only `200` non-video/audio bodies under 5MB are stored — an error page must
  not stay cached for ten minutes
- A caller that validates the payload itself sends `cache: false`, so a backend
  that answers `200` with an error envelope (Douban's anti-bot refusal) can
  never be stored, or replayed long after the refusal lifted
- Douban API answers are therefore cached in the webview instead
  (`douban_api_cache_v2:` entries in `localStorage`, 10-minute TTL, 40 entries,
  validated payloads only). `douban.ts` also detects the `{"r":1,"msg":…}`
  refusal envelope, and the movie grid falls back to `j/search_subjects` tags
  when `j/new_search_subjects` is refused (see below)
- The disk tier is capped at 512 MB; a write that pushes it past the cap triggers
  a prune pass that deletes the oldest files until it is back at 90%. Stale
  entries still leave lazily when they are read, and a prune also sweeps the
  `.tmp` files an interrupted write leaves behind

#### Douban Endpoints

| Endpoint                | Serves                                        | Notes                                                                                                       |
| ----------------------- | --------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `j/new_search_subjects` | Movie browse (genre + country + score + sort) | Behind an anti-bot gate: refuses busy/CGNAT addresses with `200 {"r":1}`                                    |
| `j/search_subjects`     | TV browse, home shelves, movie fallback       | Always open, but one `tag` only and no score range: the movie fallback ranks the filters and drops the rest |
| `j/search_tags`         | Filter tags                                   | Open                                                                                                        |
| `j/chart/top_list`      | Charts by genre (score band in `interval_id`) | Open                                                                                                        |
| `j/subject_abstract`    | Detail sheet metadata                         | Open                                                                                                        |

The fallback runs only after the filter-aware endpoint fails, and the failure
is remembered for two minutes so pagination does not re-probe it on every page.
A genre browse keeps the `time` order, because `recommend` answers nothing for
genre tags.

#### Speed Cache

- In-memory cache (moka, 30-minute TTL) with disk persistence per WiFi network
- Used to speed up source ranking without re-testing
- 30-minute TTL

### 6. State Management (Stores)

| Store                  | Purpose                                  | Persistence    |
| ---------------------- | ---------------------------------------- | -------------- |
| `settings.svelte.ts`   | User preferences, API selection, filters | localStorage   |
| `history.svelte.ts`    | Watch history                            | Rust JSON file |
| `favourites.svelte.ts` | Saved favorites                          | Rust JSON file |
| `search.svelte.ts`     | Search query history                     | localStorage   |
| `theme.svelte.ts`      | Dark/light/system theme                  | localStorage   |
| `modal.svelte.ts`      | Modal dialog state                       | In-memory only |

See [STORES.md](STORES.md) for detailed store documentation.

### 7. Data Flow

#### Video Search Flow

```
User types query → /search page
    │
    ▼
SearchBar.svelte → handleSearch()
    │
    ├── API mode: invoke('make_http_request') for each API → aggregate → filter
    │
    └── Douban mode: invoke('make_http_request') to Douban API → filter
    │
    ▼
Render grid of VideoCard or DoubanCard components
```

## CI/CD

The GitHub workflow (`.github/workflows/build.yml`) builds both Linux and Windows binaries on Ubuntu runners:

| Job             | Target                                        | Signing                                |
| --------------- | --------------------------------------------- | -------------------------------------- |
| `build-linux`   | `x86_64-unknown-linux-gnu`                    | N/A                                    |
| `build-windows` | `x86_64-pc-windows-gnu` (MinGW cross-compile) | osslsigncode if certificate configured |

See [SIGNING.md](SIGNING.md) for Windows code signing setup.

## Build Targets

| Platform | Command                      | Output                   |
| -------- | ---------------------------- | ------------------------ |
| Linux    | `./scripts/build-linux.sh`   | `dist-linux/neotv`       |
| Windows  | `./scripts/build-windows.sh` | `dist-windows/neotv.exe` |
| Android  | `./scripts/build-android.sh` | APK                      |

## Key Files Reference

| File                                      | Purpose                                    |
| ----------------------------------------- | ------------------------------------------ |
| `src/lib/components/VideoPlayer.svelte`   | Video player with HLS.js and RustLoader    |
| `src/lib/components/TrafficLights.svelte` | Window controls for Windows/Linux          |
| `src/routes/+layout.svelte`               | App shell with navigation handling         |
| `src/routes/player/+page.svelte`          | Player page, URL processing                |
| `src-tauri/src/commands.rs`               | Core Tauri commands                        |
| `src-tauri/src/mods/anime/`               | 番剧 rule engine and Bangumi discovery     |
| `src/lib/mods/anime/AnimeDiscover.svelte` | 番剧 browse grid; source panel on open     |
| `src-tauri/src/media/m3u8.rs`             | M3U8 parsing and ad filtering              |
| `src-tauri/src/media/preloader.rs`        | HLS segment prefetcher                     |
| `src-tauri/src/cache.rs`                  | Memory (moka) and disk (MessagePack) cache |
| `src/lib/stores/settings.svelte.ts`       | User preferences and grid density          |

## Rust commands in use

All registered commands are wired from the UI: transport (`fetch_url`,
`fetch_media_url`, `fetch_hls_m3u8`, `fetch_hls_segment`), preloading
(`preloader_*`), window control (`window_*`), storage
(`favourites_*`, `history_*`, `pins_load`, `pins_save`), cache (`cache_stats`,
`cache_clear`), and speed
ranking (`get_network_id`, `speed_cache_load`, `test_source_speed`,
`speed_cache_save`, `speed_cache_clear_all`), and platform appearance
(`system_accent_color`, best effort: macOS `AppleHighlightColor`, Windows
`AccentColorMenu`, GNOME `accent-color`, Android 12+ `system_accent1_500` over
JNI; `None` on iOS so the app keeps its amber accent).

Android additionally publishes the whole Material You scheme over the WebView
bridge (`NeoTVAndroid.palette()` in `MainActivity.kt`), which the frontend maps
onto its own tokens in `src/lib/utils/material-you.ts`; `system_accent_color` is
the accent-only fallback for the other platforms and for a phone without a
dynamic palette.

The 番剧 mod registers its own commands through
`mods::anime::handler_commands!` (spliced into the app's `generate_handler!`):
rule management (`anime_rule_*`, `anime_settings_*`), search/chapters/media
(`anime_search`, `anime_rule_search`, `anime_rule_chapters`, `anime_rule_trace`,
`anime_rule_media`, `anime_probe_media`) and Bangumi discovery
(`bangumi_trending`, `bangumi_calendar`, `bangumi_search`, `bangumi_subject`).

Linux GPU: `src-tauri/src/linux_gpu.rs` picks WebKitGTK's render path before the
webview starts, using `webkit2gtk-nvidia-quirk` for the detection.

The quirk crate disables the DMABUF renderer on NVIDIA/X11 and, unconditionally,
on tiling Wayland compositors, and disables NVIDIA explicit sync on strict or
older Wayland hosts. The DMABUF arm is a crash guard, but it is also the
expensive path: WebKitGTK then hands frames over through shared memory, so every
frame is a full-window CPU copy — ~33 MB per frame on a maximised 4K window,
which no amount of CSS wins back.

So the Hyprland arm is now conditional. It exists for WebKitGTK's missing Wayland
acquire point ([bug #280210](https://bugs.webkit.org/show_bug.cgi?id=280210)) and
for drivers that only had the classic `egl-wayland` platform; neither holds on a
current stack. When the host reports an NVIDIA primary GPU, a Wayland session
with a tiling compositor, **WebKitGTK ≥ 2.48** (acquire point) and an NVIDIA
driver **≥ 560** whose selected `egl-wayland2` platform is in play, the
zero-copy DMABUF path is kept. Everything else — X11, older WebKitGTK, older
drivers, strict-sync compositors — still gets the workaround, unchanged.

Escapes, for support and for anyone whose compositor disagrees:
`--disable-dmabuf-renderer` or `NEOTV_WEBKIT=shm` forces the safe shared-memory
path, `--keep-dmabuf` or `NEOTV_WEBKIT=dmabuf` keeps the GPU path regardless, and
`--disable-nv-explicit-sync` forces that arm. The decision is logged at `info`
level on every start, with the reason it went either way.

Disabling the DMABUF renderer is not software rendering — WebKitGTK still
composites on the GPU, it only copies frames through shared memory. The UI's
lean paint profile (below) keeps that mode usable; with the zero-copy path kept,
设置 → 外观 → 视觉效果 → 完整 is affordable again.

The source sheet probes every enabled API three at a time as results arrive,
re-ranks the list on each result, and persists the measurements per network.
