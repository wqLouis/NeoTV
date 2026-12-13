# Anime mod — Kazumi-compatible rules + Bangumi discovery

A self-contained module that adds Kazumi-compatible rule scraping ("plugins") and
the 番剧 surface: Bangumi supplies the catalogue (trending, schedule, search,
subject), the rules supply the playable sources. It is deliberately isolated
from the rest of the app:

```
src-tauri/src/mods/anime/       Rust mod (own schema, store, engine, media, probe)
src-tauri/src/mods/anime/bangumi.rs
                                Bangumi discovery: endpoints, normalisation, cache, commands
src/lib/api/bangumi.ts          thin invoke client for the four bangumi_* commands
src/lib/mods/anime/             Svelte mod (own API client, rules store, components)
src-tauri/mobile/android/app/src/main/java/com/neotv/app/MainActivity.kt
                                Android probe host and FileProvider intents
```

Nothing in `commands.rs`, `api.rs`, `storage.rs` knows about the mod. Routes only
mount it: the 番剧 segment on `/`, the 番剧 segment on `/browse`, and
`<AnimeRulesSettings />` inside `/settings`. The Rust mod owns its rule state
inside `app_data_dir()/mods/anime/` and registers all its commands (rules and
Bangumi) through a single macro seam.

## Compatibility promise

The rule JSON is **literally Kazumi's plugin schema** (Kazumi `lib/plugins/plugins.dart`).
Any rule from a Kazumi rules repository (`Predidit/KazumiRules`, `index.json` +
`<Name>.json`) must import, search, parse chapters and play. Unknown fields are
preserved on round-trip so exporting a rule produces the same JSON shape.

The guarantee is the schema and the engine semantics, not that every site still
works. Fixtures cover XPath/API parsing and media extraction, and three rules
(AGE, moonci, 7sefun) are exercised live, but arbitrary real-site parsing is
untested: a site that changed shape answers with a rule error, exactly as it
would in Kazumi, and the other rules in the fan-out keep their results.

Fields (Kazumi names, JSON keys):

| key                 | type                 | notes                                                     |
| ------------------- | -------------------- | --------------------------------------------------------- |
| `api`               | string               | rule API level, `"1"`..`"10"`; do not reject unknown      |
| `type`              | string               | `"anime"`                                                 |
| `name`              | string               | unique id = lowercased name (Kazumi `pluginNameKey`)      |
| `version`           | string               |                                                           |
| `muliSources`       | bool (sic)           | Kazumi spelling, keep it                                  |
| `useWebview`        | bool                 | legacy, stored only                                       |
| `useNativePlayer`   | bool                 | legacy, stored only                                       |
| `usePost`           | bool                 | XPath search uses POST form instead of GET                |
| `useLegacyParser`   | bool                 | legacy, stored only                                       |
| `adBlocker`         | bool                 | stored only                                               |
| `userAgent`         | string               | UA for search/chapter/media requests; `""` = app default  |
| `baseURL`           | string               | base for relative `href`s                                 |
| `searchURL`         | string               | `@keyword` placeholder, query part becomes POST form body |
| `searchList`        | string               | XPath, document context                                   |
| `searchName`        | string               | XPath, **item context**, relative                         |
| `searchResult`      | string               | XPath, item context; the matched element's `href` is used |
| `chapterRoads`      | string               | XPath, document context                                   |
| `chapterResult`     | string               | XPath, road context; `href` + text                        |
| `referer`           | string               | playback referer                                          |
| `searchMode`        | `"xpath"` \| `"api"` | default `xpath`                                           |
| `chapterMode`       | `"xpath"` \| `"api"` | default `xpath`                                           |
| `searchApiConfig`   | object               | see below                                                 |
| `chapterApiConfig`  | object               | see below                                                 |
| `antiCrawlerConfig` | object               | captcha detection only                                    |

### `searchApiConfig` / `chapterApiConfig`

Mirror Kazumi `lib/plugins/api_rule_config.dart` and
`lib/services/plugin/api_rule_strategy.dart`:

```jsonc
{
	"request": {
		"method": "GET",
		"url": "...@keyword...",
		"headers": {},
		"query": {},
		"bodyType": "none|json|form",
		"body": null
	},
	"listPath": "$.list[*]",
	"namePath": "$.name",
	"sourcePath": "$.id",
	"sourceTemplate": "https://host/anime/@source.html"
}
```

```jsonc
{
  "request": { ... },
  "format": "nested|delimited",
  "roadsPath": "$.data.roads[*]", "roadNamePath": "$.name",
  "episodesPath": "$.episodes[*]", "episodeNamePath": "$.name",
  "episodeUrlPath": "$.url",
  "roadNamesPath": "", "roadEpisodesPath": "",
  "roadSeparator": "$$$", "episodeSeparator": "#", "fieldSeparator": "$",
  "variables": { "vid": "$.data.vid" },
  "episodePage": { "url": "", "query": {} }
}
```

Template semantics: `@keyword`, `@source`, `@episodeUrl`, `@roadIndex`,
`@roadNumber`, `@episodeIndex`, `@episodeNumber`, plus every key in `variables`.
A value that is exactly `@name` substitutes the raw variable (keeps JSON types);
otherwise text substitution with URL-encoded values. `(?<![A-Za-z0-9_])@` guards
so `/GV@source` works. `sourceTemplate` replaces `@source` with the URL-encoded
source.

`RestrictedJsonPath` subset (validate exactly like Kazumi): must start with `$`;
segments are `.name` (`[A-Za-z0-9_$-]+`), `[123]`, `[*]`, `['quoted']`, `["quoted"]`.
Without `[*]` at the end a path still returns the single matched value as one
element. No filters/unions/recursion.

## Discovery (Bangumi)

Bangumi is the 番剧 catalogue, never a playable source. It is a public
third-party API with no SLA: `next.bgm.tv` and `api.bgm.tv` can change shape or
refuse a request, and the surface degrades to an inline error rather than
inventing data. The client mirrors the one Kazumi ships.

`src/lib/api/bangumi.ts` is the thin invoke client: it passes options through,
maps the backend's `{ kind, message }` rejection onto `BangumiError`, and retries
transport failures (three attempts, each under a 15 s deadline — the backend's
own request budget is 12 s — with a short backoff). Outside Tauri —
`bun run dev` in a browser — there is no Rust to call, so the module falls back
to the SvelteKit `/api/proxy` and a copy of the normaliser. Rust is the source of
truth; the preview path deliberately keeps no cache.

`src-tauri/src/mods/anime/bangumi.rs` owns fetching, normalisation, mirror
fallback and caching, because the pooled HTTP client and the tiered response
cache already live in the backend.

| call              | endpoint                                                                 |
| ----------------- | ------------------------------------------------------------------------ |
| trending          | `https://next.bgm.tv/p1/trending/subjects?type=2&limit=&offset=`         |
| calendar          | `https://next.bgm.tv/p1/calendar`                                        |
| search            | `https://api.bgm.tv/v0/search/subjects?limit=&offset=` (POST, JSON body) |
| subject           | `https://next.bgm.tv/p1/subjects/{id}`                                   |
| trending fallback | `https://api.kazumi.fyi/kazumi/v1/popular/subjects?limit=&offset=`       |

`next.bgm.tv` refuses the trending feed intermittently, so that one call falls
back to the Kazumi mirror. The mirror is a fallback only: no setting, and no
other endpoint uses it. Requests carry a NeoTV `User-Agent`; bgm.tv rejects a
blank one and the shared client sets no default.

### Two payload shapes, one `BangumiSubject`

bgm.tv answers in two shapes and the backend normalises both:

- the **next** shape (`next.bgm.tv/p1/…`): `nameCN`, `metaTags`, `info` (a
  `"12话 / 2026年10月3日 / 龍輪直征 / …"` line), an `airtime` block on the
  detail endpoint, a `platform` _object_ (`{ typeCN: "TV" }`), and
  `rating.count` as a histogram array. It carries neither `date` nor `summary`
  outside the detail endpoint, so the air date and episode count are recovered
  from `info`.
- the **v0** shape (`api.bgm.tv/v0/…`): `name_cn`, `meta_tags`, `date`, `eps`,
  `summary`, `platform` as a plain string, tags as `{ name, count }`, and
  `rating.count` keyed by score.

The title is `nameCN`/`name_cn` when present, else the original `name`. Platform
tags (`TV`, `WEB`, `剧场版`, …) become `platform` and are removed from `tags`,
which are capped at six. Any entry without an id or a title is dropped; the rest
of the page still renders.

### Search and sorting

The search endpoint takes bgm.tv's own filter object: `type: [2]`, `rank`
`>0`/`<=99999` (keeps unranked fan art out), `nsfw: false`, plus optional `tag`,
`rating >= scoreMin` and an `air_date` range for `year`. `scoreMin`/`year` of
`0` mean "not asked" and are left out of the body entirely — `>=0` would match
everything and change the cache key for what is the same query. An empty keyword
is how browse-with-filters is spelled.

`sort` is `heat` or `rank`. **`sort=date` is not accepted upstream** (bgm.tv
sorts by match/heat/rank/score), so the 首播 chip fetches with `heat` and orders
the received pages client-side by `airDate`, newest first. That orders the
pages the grid has fetched, not a global date index; infinite scrolling still
page-fetches under the server sort.

### Failures

Discovery errors are `{ kind, message }`, with `kind` one of `network`,
`payload`, `empty`:

- `network` — timeout, HTTP failure, transport; the client retries these.
- `payload` — a well-formed response the normaliser could not read; final.
- `empty` — a valid "nothing here" (an unknown subject id); final.

## HTML → XPath

XPath 1.0 over a real HTML5 DOM, relative to item/road nodes exactly like
Kazumi (`package:xpath` semantics). `sxd-xpath` treats a leading `//` as
absolute (whole document), so every element-context selector is rewritten to be
relative: each `|`-separated alternative that starts with `//` becomes `.//`,
one that starts with `/` becomes `.`, otherwise it is used as-is. Document
context is evaluated unchanged.

Implementation: parse with `html5ever` (`markup5ever_rcdom`), convert to
`sxd_document`, evaluate with `sxd_xpath`. Text value = XPath string-value;
attribute = `attribute_value("href")` (Dart `.attributes['href']`). Failing
selector → error with the field name; empty result is not an error.

Charset: use the HTTP `charset` when present, else sniff `<meta charset>` /
`<meta http-equiv>` in the first 4 KiB, else `chardetng` detection, else
UTF-8 lossy. Keep the raw bytes decode in one helper.

## Playback (media resolution)

Kazumi resolves playback with a hidden webview that sniffs the first m3u8/mp4
request. The mod does the same, with a cheap static pass first:

1. `static` — fetch the episode page (rule UA + referer), find `<iframe src>`,
   direct `m3u8`/`mp4` URLs in markup/scripts, MacCMS `player_aaaa` JSON,
   `url=` params (base64/urlencoded), and recurse into iframes (depth ≤ 3,
   same-rule headers). Returns the first usable URL.
2. `webview` (desktop) — `probe.rs`'s `webview_pass` creates an **invisible**
   Tauri `WebviewWindow` labelled `anime-probe-<token>` at the episode URL,
   injects a sniffer that hooks `fetch`, `XMLHttpRequest.open`,
   `HTMLMediaElement.src` and polls
   `performance.getEntriesByType('resource')` + `video/source` elements for
   `.m3u8` / `.mp4`, and reports through a Tauri **event**
   (`anime-probe-<token>`, payload `{ url }`). Close the window on result or
   timeout (default 25 s). Never visible, `skip_taskbar`, no decorations,
   `focus(false)`.

   The report is an event, not an app command: Tauri gates remote-origin IPC
   on the ACL, and declaring an app permission would make every command in the
   app ACL-gated for local windows too. `core:event:allow-emit` is already in
   `core:default`, so the probe capability only needs `remote.urls`; the
   unguessable token keeps concurrent probes apart and ignores stray emitters.
   URL patterns must spell the port (`https://*:*/*`): a URLPattern without it
   means the protocol's default port, so 8443/8765 pages would not match.

   Tauri injects its IPC bootstrap into the top frame only, so the injected
   sniffer posts `{__animeProbe, url, media}` to `window.top`; the top frame
   owns the event. The probe also nudges lazy players (`video.play()`, a click
   on the player container) at 2.5/6/12 s, and `NEOTV_ANIME_PROBE_VISIBLE=1`
   keeps the probe window visible for support when a site throttles hidden
   WebKitGTK views.

3. `webview` (Android) — a `WebView` cannot be created off the UI thread and
   has no document-start API, so the sniff still runs in one, but the WebView is
   only a host. `probe_mobile.rs` registers a Tauri mobile plugin
   (`register_android_plugin("com.neotv.app", "AnimeProbePlugin")`) and calls
   `run_mobile_plugin_async` with `start { token, url, userAgent, referer,
scripts, timeoutMs, channel }`, later `loadFrame { token, url }` and
   `stop { token }`. `AnimeProbePlugin.kt` forwards those to `AnimeProbeHost.kt`,
   which owns **one** offscreen `WebView` for the app session (`about:blank`
   between probes, destroyed with the activity): it loads the page with the
   rule's UA, splices the scripts it is handed into every HTML document — main
   frame _and_ iframes — in `shouldInterceptRequest`, so the hooks exist before
   any page script, and forwards candidates back over the `tauri::ipc::Channel`
   it was given (`{ token, event: "candidate", source, url, contentType? }`).
   Everything decided rather than hosted lives in Rust: the URL policy
   (`classify`, blocklist), the scripts (`android_scripts`, token-stamped), the
   25 s budget and the frame-retry rule. Reports are correlated by token, so a
   late event from a stopped page is dropped rather than resolving the next
   probe; `AnimePlayer.svelte` calls `animeApi.probe` unconditionally and passes
   the rule's UA/Referer to `VideoPlayer` as `requestHeaders`.

Also in `MainActivity.kt`: `openFile`/`openFolder` hand a downloaded file or its
folder to the system through a `FileProvider` declared in the manifest. The
provider roots live in `res/xml/file_paths.xml` (app-private files, cache,
external files, `Movies/NeoTV`); CI copies the Kotlin sources, manifest and this
resource into the generated Android project. `src/lib/utils/reveal.ts` calls the
bridge on Android and `plugin:shell|open` elsewhere, so the downloads screen can
open a file in the system player.

Result:

```ts
interface MediaResolution {
	url: string; // absolute, playable
	kind: 'hls' | 'native';
	strategy: 'static' | 'webview';
	headers: Record<string, string>; // user-agent + referer for segment fetches
	pageUrl: string;
}
```

Errors are typed: `{ code, message, details? }` with codes
`bad_rule`, `http`, `timeout`, `no_results`, `captcha_required`,
`parse`, `unsupported`, `io`, `not_found`, `conflict`.

## Data model (IPC)

Discovery answers (normalised once, in Rust):

```ts
interface BangumiSubject {
	id: number;
	title: string; // Chinese title when present, else the original
	original: string; // original title, for the detail view's second line
	cover: string;
	score: number; // 0 when unrated
	rank: number; // 0 when unranked
	ratingTotal: number;
	airDate: string; // "2026-10-03" or ''
	airWeekday: number; // 1..7 (bgm.tv order) or 0
	eps: number; // 0 when unknown
	platform: string; // 'TV' / 'WEB' / '剧场版' / ''
	tags: string[]; // platform tags removed, max 6
	summary: string; // '' for the next shape outside the detail endpoint
	info: string; // raw "12话 / 2026年10月3日 / …" line, or ''
}
interface CalendarDay {
	weekday: number; // 1..7
	label: string; // 星期一 … 星期日
	items: BangumiSubject[];
}
```

Rules and playback:

```ts
interface RuleEntry {
	id: string; // lowercase name
	rule: KazumiRule; // full schema above
	enabled: boolean;
	installedAt: number; // unix seconds
	updatedAt: number;
	sourceRepo: string | null; // base URL it came from
}
interface RepoEntry {
	name: string;
	version: string;
	lastUpdate: number;
	antiCrawlerEnabled: boolean;
	useNativePlayer: boolean;
	installed: boolean;
	installedVersion: string | null;
}
interface RepoCatalog {
	repo: string;
	mirror: 'direct' | 'ghProxy' | 'ghfast';
	entries: RepoEntry[];
}
interface SearchItem {
	name: string;
	source: string;
}
interface Road {
	name: string;
	identifiers: string[];
	urls: string[];
}
interface RuleSearchOutcome {
	ruleId: string;
	ruleName: string;
	items: SearchItem[];
	error: AnimeError | null;
	elapsedMs: number;
}
```

## Commands (Rust)

All take/return camelCase payloads (`#[serde(rename_all = "camelCase")]`).

| command                  | payload                                                    | returns                                                                                             |
| ------------------------ | ---------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `anime_rules_list`       | —                                                          | `RuleEntry[]`                                                                                       |
| `anime_rule_get`         | `id`                                                       | `RuleEntry`                                                                                         |
| `anime_rule_save`        | `rule: KazumiRule`                                         | `RuleEntry`                                                                                         |
| `anime_rule_delete`      | `id`                                                       | —                                                                                                   |
| `anime_rule_set_enabled` | `id, enabled`                                              | `RuleEntry`                                                                                         |
| `anime_rule_import`      | `json: string`                                             | `RuleEntry[]` (accepts a rule, an array, or `{ rules: [] }`)                                        |
| `anime_rule_export`      | `ids?: string[]`                                           | `string` (JSON array, Kazumi shape)                                                                 |
| `anime_rule_catalog`     | `repoUrl?, mirror?`                                        | `RepoCatalog`                                                                                       |
| `anime_rule_install`     | `name, repoUrl?, mirror?`                                  | `RuleEntry`                                                                                         |
| `anime_rule_update_all`  | `repoUrl?, mirror?`                                        | `RuleEntry[]`                                                                                       |
| `anime_settings_get`     | —                                                          | `{ repoUrl, mirror }`                                                                               |
| `anime_settings_set`     | `repoUrl?, mirror?`                                        | —                                                                                                   |
| `anime_search`           | `keyword, ruleIds?: string[]`                              | `RuleSearchOutcome[]` (enabled rules, concurrent, 20 s each)                                        |
| `anime_rule_search`      | `ruleId, keyword`                                          | `SearchItem[]`                                                                                      |
| `anime_rule_chapters`    | `ruleId, source`                                           | `Road[]`                                                                                            |
| `anime_rule_trace`       | `ruleId, keyword`                                          | `{ raw: string, items, diagnostics, json: boolean }`                                                |
| `anime_rule_media`       | `ruleId, episodeUrl`                                       | `MediaResolution` (static only)                                                                     |
| `anime_probe_media`      | `ruleId, episodeUrl`                                       | `MediaResolution` (static, then webview; the webview pass is desktop only)                          |
| `bangumi_trending`       | `limit?, offset?`                                          | `BangumiSubject[]` (defaults 24/0; falls back to the Kazumi mirror)                                 |
| `bangumi_calendar`       | —                                                          | `CalendarDay[]` (always seven rows, empty ones included)                                            |
| `bangumi_search`         | `keyword?, sort?, tag?, scoreMin?, year?, limit?, offset?` | `BangumiSubject[]` (defaults: `""`, `heat`, `""`, `0`, `0`, 20, 0; `sort=date` is the client's job) |
| `bangumi_subject`        | `id`                                                       | `BangumiSubject` (`empty` when the id is unknown)                                                   |

State: a `OnceLock` store initialised lazily from `AppHandle`'s app data dir
(`mods/anime/`). Commands take `AppHandle` instead of relying on extra
`manage()` wiring, so `lib.rs` only grows two lines:

```rust
pub mod mods; // public so tests/ and examples/ reach it
// ...
.invoke_handler(mods::anime::handler_commands!(
	commands::make_http_request,
	/* ...the app's existing command list... */
))
```

`handler_commands!` is an exported `macro_rules!` that takes the app's command
list as tokens and emits the single `tauri::generate_handler!` invocation. It
lists both the rule commands and the four `bangumi_*` commands, so `lib.rs` keeps
its original command list. Tauri's `generate_handler!` cannot receive a nested
macro call (`expected ,`), and a macro cannot hand back a bare path list, so this
token splice is the smallest seam that keeps the mod's command list in the mod.

## Storage and caching

```
app_data/mods/anime/rules.json      // Vec<InstalledRule>
app_data/mods/anime/settings.json   // { repoUrl, mirror }
app_data/cache/                     // shared two-tier HTTP cache (MessagePack files)
```

Atomic writes (`.tmp` + rename, `parking_lot::RwLock`). Corrupt/missing files
degrade to empty defaults, never panic. Default repo:
`https://raw.githubusercontent.com/Predidit/KazumiRules/main/`. Mirrors:
`ghProxy` prefixes `https://gh-proxy.org/`, `ghfast` prefixes `https://ghfast.top/`.

Bangumi answers go into the same two-tier HTTP cache the rest of the app uses
(weighted moka memory + MessagePack disk), with a ten-minute TTL. The key is

```
bangumi:v1:{METHOD} {url} {sha256(body)}
```

The shared URL-keyed cache cannot tell two searches apart: both POST the same
URL and differ only in their filter body. The method and body digest are
therefore part of the key, and the digest keeps a whole filter payload out of a
file name. Only validated, non-empty results are stored — a stored refusal would
outlive the reason it happened, and a stored empty page would hide a list
published a minute later. Trending's primary and mirror URLs are distinct keys;
calendar and subject are GETs with the `no-body` digest.

## Tests

Unit (`cargo test`, offline):

- rule round-trip: parse each fixture in `src-tauri/tests/fixtures/anime/*.json`,
  assert field mapping, defaults, unknown-field preservation.
- XPath: fixture HTML + Kazumi selectors, item-relative `//`, attribute/text,
  `contains()`, position predicates, union, ancestor axis, text().
- JSONPath subset + template rendering (raw vs encoded, negative lookbehind).
- URL normalization (`baseURL` + relative href, scheme fix, query/fragment).
- media static extractor against fixture pages (iframe, direct m3u8, player_aaaa).
- Bangumi normalisation: the next and v0 shapes, dates and episode counts
  recovered from `info`, weekday numbering, platform fallback to the tag list,
  unusable entries dropped, and cache keys that separate two search bodies.
- store save/load/atomic write with `tempfile`.

Live (`#[ignore]`, run with `--ignored --test-threads=1`): AGE (xpath search +
chapters), moonci (api search + xpath chapters), 7sefun (xpath search). Serial
matters: agedm.io rate-limits parallel requests.

`src-tauri/examples/anime_cli.rs` — offline-first harness so the backend can be
checked without the UI:

```
cargo run --example anime_cli -- search AGE 芙莉莲
cargo run --example anime_cli -- chapters AGE <detail-url>
cargo run --example anime_cli -- media AGE <episode-url>
```

`src-tauri/examples/anime_probe_live.rs` — the webview sniffer needs a real
Tauri app, so `anime_cli probe` can only report "needs the desktop app". This
second harness boots the app context, installs the AGE fixture rule, runs
`probe::resolve`, prints the resolution and exits (verified: real `m3u8` from a
local fixture, a cross-origin iframe relay fixture, and moonci's real `mp4`):

```
cargo run --example anime_probe_live -- https://www.agedm.io/play/20260029/1/1
```

## Frontend surfaces

The mod is not a navigation destination; it is a segment of the two discovery
surfaces plus a settings section.

- `src/routes/+page.svelte` (发现): `Kind` is `'movie' | 'tv' | 'anime'`. The
  番剧 segment shows a Bangumi billboard (trending) and three shelves:
  本周热门, 今日放送 (the calendar row for today) and 高分番剧. All of them open
  `AnimeSourcesOverlay` with the subject; 电影/剧集 stay on Douban.
- `src/routes/browse/+page.svelte`: `?type=anime` renders
  `src/lib/mods/anime/AnimeDiscover.svelte`; the Douban filters/selects/sort are
  hidden in that segment. The grid has sort chips 热度/排名/首播, 标签/评分/年份
  selects, a keyword `SearchField`, a poster grid and infinite scroll. State
  lives in the URL (`type=anime&sort=&tag=&score=&year=&q=`), written with the
  same shallow replace the Douban grid uses, so a shared link and back/forward
  land on the same grid. 首播 orders client-side because the API has no date
  sort.
- `src/lib/mods/anime/AnimeSourcesOverlay.svelte` is the source panel: a
  Kazumi-style `<dialog>` with a poster pane and a list pane (full-height sheet
  below `lg`). It searches **every enabled rule by the subject's Chinese title**,
  folds each rule's hits (five visible, the rest expandable), resolves a chosen
  hit to chapters/roads/episodes, and hands the chosen episode to
  `AnimePlayer`. The old multi-rule keyword search is gone; a failing rule is
  reported inline in its own card and never costs the other rules their results.
  The detail endpoint fills any synopsis a trending entry lacks.
- `src/lib/mods/anime/AnimeRulesSettings.svelte`, mounted in
  `src/routes/settings/+page.svelte`, owns the rules: repository URL and mirror
  through `anime_settings_*`, installed rules with enable switches,
  `anime_rule_update_all`, plus the shop and manager dialogs. There is no rule
  list, editor or import UI in `/browse`.
- Playback is a **full-screen overlay** (`AnimePlayer.svelte`) that reuses
  `VideoPlayer.svelte`; the app chrome stays behind it. Episode lists come from
  the selected road, `onEnded` advances to the next episode, and the media is
  resolved with `anime_rule_media` first, then the desktop sniffer or the
  Android bridge (25 s budget, cancellable).
- `VideoPlayer.svelte` takes an optional `requestHeaders` prop and passes it to
  RustLoader as `headers` on `fetch_hls_m3u8` / `fetch_hls_segment`. The backend
  forwards only `user-agent`, `referer` and `origin`, overrides its defaults
  with them, skips the preloader for header-carrying streams (its cache and
  workers are keyed by URL alone) and fetches those segments uncached.
- Native (`mp4`) playback stays direct from the webview; a `video` element
  cannot set request headers, so a header-gated mp4 would need a Rust streaming
  proxy (documented follow-up). HLS playlists, variants, segments and AES key
  URIs all go through the header-aware path.

Route files `src/routes/anime/*` are therefore **not** created.

## Implementation notes

- `pub mod mods;` (not private) so `tests/` and `examples/` can drive the same
  code the commands drive.
- Search results carry **absolute** `source` URLs (normalized with `baseURL`);
  Kazumi stores the raw `href`, but every later chapter request re-normalizes,
  so this is idempotent and avoids 7sefun-style relative links leaking into the
  UI.
- `anime_rule_media` (static only) returns `webview_required` when a page needs
  JavaScript; `unsupported` is reserved for builds without a desktop webview.
  `anime_probe_media` escalates from static to the sniffer on desktop; on
  Android the same escalation happens in the frontend through the host bridge,
  because the Rust mobile `webview_pass` is unsupported by design.
- Export re-serializes `searchApiConfig`/`chapterApiConfig` with Kazumi's
  defaults (Kazumi's own `toJson` does the same). Unknown top-level keys and
  unknown sub-keys are preserved through `#[serde(flatten)]`.
- `anime_rule_chapters` returns `no_results` when nothing parses; an empty
  search result is a successful empty list.
- Road names are synthesized (`播放线路N`) like Kazumi, because the rules carry
  no road-name selector; episode names drop all whitespace.
- `sxd_xpath::nodeset::Nodeset` is a `HashSet`; every result set is taken in
  `document_order()` or episodes come back in hash order.
- XPath element contexts rewrite `//x` → `.//x` and `/x` → `./x` per
  `|`-alternative (quote-aware split), matching Dart `package:xpath` relative
  semantics. `./x`, not `.x`, because the latter does not parse.
- The desktop probe report channel is an event (see Playback), relayed from
  subframes through `window.top.postMessage`. `core:default` covers the emit;
  the capability's remote URL patterns need an explicit `:*` port.
- Playback headers are an allowlist (`user-agent`, `referer`, `origin`), merged
  over the transport defaults; illegal values are dropped rather than failing
  playback. An empty map is treated as "no headers" so existing callers and the
  prefetcher keep their exact behaviour.
- Bangumi cards read one normalised shape, so the two upstream payloads never
  reach the Svelte components. Trending and calendar wrap each subject in
  `{ subject, count }` / `{ subject, watchers }`; the normaliser unwraps both.
- The Bangumi cache stores normalised results, not raw bodies. That is what
  makes the mirror and primary interchangeable to the caller.
- AGE's current `云解析` player does not request media in this WebKitGTK
  webview even with a visible window, UA, gesture nudge, and its scripts
  loaded. That is a provider-side gate, not a rule-engine failure: AGE search
  and chapters parse normally, and the play page reports `webview_required`
  from the static pass. moonci resolves a real `mp4` end to end.
- Rule URLs and probe pages are fetched as the rule asks, including localhost
  and arbitrary hosts (same trust model as Kazumi: the user installs the rule).
  The static iframe pass is capped (depth 3, 8 fetches) so a page cannot make
  the app crawl indefinitely.
- On Android the probe is one-at-a-time: a second request supersedes the first
  with a "已开始解析别的剧集" answer, and an answer that arrives after the
  timeout cannot resolve a call.
