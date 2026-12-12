# Anime mod — Kazumi-compatible rule engine

A self-contained module that adds Kazumi-compatible rule scraping ("plugins") and
an anime browse tab. It is deliberately isolated from the rest of the app:

```
src-tauri/src/mods/anime/     Rust mod (own schema, store, engine, commands)
src/lib/mods/anime/           Svelte mod (own API client, store, components)
```

Nothing in `commands.rs`, `api.rs`, `storage.rs`, `src/routes/*` (other than the
single `<AnimeBrowse />` mount inside `/browse`) knows about the mod. The Rust
mod owns its state inside `app_data_dir()/mods/anime/` and registers its
commands through a single macro seam.

## Compatibility promise

The rule JSON is **literally Kazumi's plugin schema** (Kazumi `lib/plugins/plugins.dart`).
Any rule from a Kazumi rules repository (`Predidit/KazumiRules`, `index.json` +
`<Name>.json`) must import, search, parse chapters and play. Unknown fields are
preserved on round-trip so exporting a rule produces the same JSON shape.

Fields (Kazumi names, JSON keys):

| key                | type                 | notes                                                     |
| ------------------ | -------------------- | --------------------------------------------------------- |
| `api`              | string               | rule API level, `"1"`..`"10"`; do not reject unknown       |
| `type`             | string               | `"anime"`                                                 |
| `name`             | string               | unique id = lowercased name (Kazumi `pluginNameKey`)       |
| `version`          | string               |                                                           |
| `muliSources`      | bool (sic)           | Kazumi spelling, keep it                                  |
| `useWebview`       | bool                 | legacy, stored only                                       |
| `useNativePlayer`  | bool                 | legacy, stored only                                       |
| `usePost`          | bool                 | XPath search uses POST form instead of GET                |
| `useLegacyParser`  | bool                 | legacy, stored only                                       |
| `adBlocker`        | bool                 | stored only                                               |
| `userAgent`        | string               | UA for search/chapter/media requests; `""` = app default  |
| `baseURL`          | string               | base for relative `href`s                                 |
| `searchURL`        | string               | `@keyword` placeholder, query part becomes POST form body |
| `searchList`       | string               | XPath, document context                                   |
| `searchName`       | string               | XPath, **item context**, relative                         |
| `searchResult`     | string               | XPath, item context; the matched element's `href` is used |
| `chapterRoads`     | string               | XPath, document context                                   |
| `chapterResult`    | string               | XPath, road context; `href` + text                        |
| `referer`          | string               | playback referer                                          |
| `searchMode`       | `"xpath"` \| `"api"` | default `xpath`                                           |
| `chapterMode`      | `"xpath"` \| `"api"` | default `xpath`                                           |
| `searchApiConfig`  | object               | see below                                                 |
| `chapterApiConfig` | object               | see below                                                 |
| `antiCrawlerConfig`| object               | captcha detection only                                    |

### `searchApiConfig` / `chapterApiConfig`

Mirror Kazumi `lib/plugins/api_rule_config.dart` and
`lib/services/plugin/api_rule_strategy.dart`:

```jsonc
{
  "request": { "method": "GET", "url": "...@keyword...", "headers": {}, "query": {}, "bodyType": "none|json|form", "body": null },
  "listPath": "$.list[*]", "namePath": "$.name", "sourcePath": "$.id",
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
2. `webview` (desktop only) — create an **invisible** Tauri `WebviewWindow`
   labelled `anime-probe-<token>` at the episode URL, inject a sniffer that
   hooks `fetch`, `XMLHttpRequest.open`, `HTMLMediaElement.src` and polls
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

Result:

```ts
interface MediaResolution {
	url: string;                 // absolute, playable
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

```ts
interface RuleEntry {
	id: string;                 // lowercase name
	rule: KazumiRule;           // full schema above
	enabled: boolean;
	installedAt: number;        // unix seconds
	updatedAt: number;
	sourceRepo: string | null;  // base URL it came from
}
interface RepoEntry { name: string; version: string; lastUpdate: number; antiCrawlerEnabled: boolean; useNativePlayer: boolean; installed: boolean; installedVersion: string | null; }
interface RepoCatalog { repo: string; mirror: 'direct' | 'ghProxy' | 'ghfast'; entries: RepoEntry[]; }
interface SearchItem { name: string; source: string; }
interface Road { name: string; identifiers: string[]; urls: string[]; }
interface RuleSearchOutcome { ruleId: string; ruleName: string; items: SearchItem[]; error: AnimeError | null; elapsedMs: number; }
```

## Commands (Rust)

All take/return camelCase payloads (`#[serde(rename_all = "camelCase")]`).

| command | payload | returns |
| --- | --- | --- |
| `anime_rules_list` | — | `RuleEntry[]` |
| `anime_rule_get` | `id` | `RuleEntry` |
| `anime_rule_save` | `rule: KazumiRule` | `RuleEntry` |
| `anime_rule_delete` | `id` | — |
| `anime_rule_set_enabled` | `id, enabled` | `RuleEntry` |
| `anime_rule_import` | `json: string` | `RuleEntry[]` (accepts a rule, an array, or `{ rules: [] }`) |
| `anime_rule_export` | `ids?: string[]` | `string` (JSON array, Kazumi shape) |
| `anime_rule_catalog` | `repoUrl?, mirror?` | `RepoCatalog` |
| `anime_rule_install` | `name, repoUrl?, mirror?` | `RuleEntry` |
| `anime_rule_update_all` | `repoUrl?, mirror?` | `RuleEntry[]` |
| `anime_settings_get` | — | `{ repoUrl, mirror }` |
| `anime_settings_set` | `{ repoUrl, mirror }` | — |
| `anime_search` | `keyword, ruleIds?: string[]` | `RuleSearchOutcome[]` (enabled rules, concurrent, 20 s each) |
| `anime_rule_search` | `ruleId, keyword` | `SearchItem[]` |
| `anime_rule_chapters` | `ruleId, source` | `Road[]` |
| `anime_rule_trace` | `ruleId, keyword` | `{ raw: string, items, diagnostics, json: boolean }` |
| `anime_rule_media` | `ruleId, episodeUrl` | `MediaResolution` (static only) |
| `anime_probe_media` | `ruleId, episodeUrl` | `MediaResolution` (static, then webview) |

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
list as tokens and emits the single `tauri::generate_handler!` invocation.
Tauri's `generate_handler!` cannot receive a nested macro call (`expected ,`), and
a macro cannot hand back a bare path list, so this token splice is the smallest
seam that keeps the mod's command list in the mod.

## Storage

```
app_data/mods/anime/rules.json      // Vec<InstalledRule>
app_data/mods/anime/settings.json   // { repoUrl, mirror }
```

Atomic writes (`.tmp` + rename, `parking_lot::RwLock`). Corrupt/missing files
degrade to empty defaults, never panic. Default repo:
`https://raw.githubusercontent.com/Predidit/KazumiRules/main/`. Mirrors:
`ghProxy` prefixes `https://gh-proxy.org/`, `ghfast` prefixes `https://ghfast.top/`.

## Tests

Unit (`cargo test`, offline):
- rule round-trip: parse each fixture in `src-tauri/tests/fixtures/anime/*.json`,
  assert field mapping, defaults, unknown-field preservation.
- XPath: fixture HTML + Kazumi selectors, item-relative `//`, attribute/text,
  `contains()`, position predicates, union, ancestor axis, text().
- JSONPath subset + template rendering (raw vs encoded, negative lookbehind).
- URL normalization (`baseURL` + relative href, scheme fix, query/fragment).
- media static extractor against fixture pages (iframe, direct m3u8, player_aaaa).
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

## Frontend mount (phase 2)

No new navigation destination. The mod is a **third segment in `/browse`'s tab
list** (`电影 / 剧集 / 番剧`), not a sidebar/tab-bar item:

- `src/routes/browse/+page.svelte`: `Kind` becomes `'movie' | 'tv' | 'anime'`;
  under `anime` the Douban filters/selects/sort are hidden and the scroll body
  renders one mod component (`<AnimeBrowse />` from `src/lib/mods/anime/`).
  `?type=anime` stays shareable/deep-linkable and the 浏览 nav item keeps its
  highlight because the pathname never leaves `/browse`.
- `src/lib/mods/anime/AnimeBrowse.svelte` owns everything inside the segment:
  installed-rules strip, rule shop sheet, search field, aggregated results
  grouped by rule (with per-rule loading/error/empty states), rule editor
  dialog (import/export JSON, save/delete/test).
- Detail is an in-page view (`search → detail → episodes`) driven by query
  params (`type=anime&q=…&rule=…&source=…`), with the list scroll position
  preserved; back uses history like the rest of the app.
- Playback is a **full-screen overlay** inside the browse page (fixed inset-0,
  same geometry as `/player`) that reuses `VideoPlayer.svelte`; the app chrome
  stays behind it. Episode list comes from the selected road, `onEnded`
  advances to the next episode, and the media is resolved with
  `anime_rule_media` first, then `anime_probe_media` (25 s budget, cancellable).
- `VideoPlayer.svelte` takes an optional `requestHeaders` prop and passes it to
  RustLoader as `headers` on `fetch_hls_m3u8` / `fetch_hls_segment`. The backend
  forwards only `user-agent`, `referer` and `origin`, overrides its defaults
  with them, skips the preloader for header-carrying streams (its cache and
  workers are keyed by URL alone) and fetches those segments uncached.
- Native (`mp4`) playback stays direct from the webview; a `video` element
  cannot set request headers, so a header-gated mp4 would need a Rust streaming
  proxy (documented follow-up). HLS playlists, variants, segments and AES key
  URIs all go through the header-aware path.

Route files `src/routes/anime/*` are therefore **not** created in this phase.

## Implementation notes

- `pub mod mods;` (not private) so `tests/` and `examples/` can drive the same
  code the commands drive.
- Search results carry **absolute** `source` URLs (normalized with `baseURL`);
  Kazumi stores the raw `href`, but every later chapter request re-normalizes,
  so this is idempotent and avoids 7sefun-style relative links leaking into the
  UI.
- `anime_rule_media` (static only) returns `webview_required` when a page needs
  JavaScript; `unsupported` is reserved for builds without a desktop webview.
  `anime_probe_media` escalates from static to the sniffer.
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
- The probe report channel is an event (see Playback), relayed from subframes
  through `window.top.postMessage`. `core:default` covers the emit; the
  capability's remote URL patterns need an explicit `:*` port.
- Playback headers are an allowlist (`user-agent`, `referer`, `origin`), merged
  over the transport defaults; illegal values are dropped rather than failing
  playback. An empty map is treated as "no headers" so existing callers and the
  prefetcher keep their exact behaviour.
- AGE's current `云解析` player does not request media in this WebKitGTK
  webview even with a visible window, UA, gesture nudge, and its scripts
  loaded. That is a provider-side gate, not a rule-engine failure: AGE search
  and chapters parse normally, and the play page reports `webview_required`
  from the static pass. moonci resolves a real `mp4` end to end.
- Rule URLs and probe pages are fetched as the rule asks, including localhost
  and arbitrary hosts (same trust model as Kazumi: the user installs the rule).
  The static iframe pass is capped (depth 3, 8 fetches) so a page cannot make
  the app crawl indefinitely.
