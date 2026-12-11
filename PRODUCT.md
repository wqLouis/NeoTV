# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Primary: Simplified-Chinese-speaking viewers watching films, series, anime, and variety on an **Android tablet**, usually reclined or in bed, holding the device in two hands or resting it on a stand. Sessions are long, casual, and discovery-led — "what can I watch tonight?" — not appointment viewing of a known title.

Secondary: the same person on a **desktop** build (Windows/macOS/Linux), typically at a desk with a mouse and keyboard, using the desktop app as a companion to the tablet.

Tertiary (implied, not yet confirmed): people who arrive with a specific title in mind and want the fastest possible path to a working stream.

## Product Purpose

NeoTV is a free, account-less, ad-free search and playback client for online video. It aggregates third-party Chinese video-search APIs into one result list, discovers titles through 豆瓣 charts and genre filters, tests candidate sources for speed, and plays the chosen source as HLS inside a native app shell.

Success is: a viewer gets from "I want to watch something" to a playing stream in as few decisions as possible, and the stream keeps playing without them thinking about sources.

## Positioning

Everything that normally lives on someone else's server lives in the local app: HTTP proxying, 豆瓣/API aggregation, ad filtering in playlists, HLS segment prefetching, and source-speed ranking all run in the Rust backend. No account, no watch-party service, no ads, no recommendation cloud — the product's honesty is that it is a thin, fast, private lens over public sources, on every OS the user owns.

## Operating Context

- Used at home, on a personal network; network identity matters because source speed is network-dependent and speed results are cached per network.
- Browsing is poster-led: 豆瓣 supplies covers, ratings, year, and genre; the source APIs supply playable episodes.
- Multi-step flow per title: discover (豆瓣 chart or search) → open a title → compare sources/episodes → play → possibly switch source mid-stream if it stalls.
- Settings are consulted rarely but matter: which API sources are enabled, custom API endpoints, ad filtering, content filters, theme, interface scale, grid density.
- Playback happens in-app (hls.js + Rust loader / native video), with quality, playback rate, and subtitle selection.

## Capabilities and Constraints

Confirmed functionality:

- Multi-source search across a catalogue of built-in API sources plus user-added custom sources, with per-source enablement.
- 豆瓣 discovery: charts by hot/new/top, genre, country, rating range, movie vs. TV; search by title.
- Source selection with latency/throughput testing and ranking; manual override.
- HLS playback with quality levels, playback rate, subtitle tracks, ad filtering, resume, and source switching.
- Watch history and favourites, persisted locally by the Rust backend.
- Settings: source selection, custom APIs, ad/content filters, theme (light/dark/system), interface scale, grid density.
- Image and API response caching; HLS segment preloading.

Technical constraints:

- **Svelte 5 and SvelteKit 3 are fixed.** The renderer must stay a SvelteKit app.
- The Tauri Rust backend and its command surface are fixed; the frontend is a client of `invoke()` commands (fetch, HLS, preloader, storage, speedtest).
- Android is a first-class build target; the UI runs inside a WebView, so no browser-only APIs that WebView lacks, and touch input must be assumed.
- UI language is Simplified Chinese. Terminology currently in use: 首页, 浏览, 搜索, 历史, 收藏, 设置, 选源, 豆瓣.
- The project must remain open source and honest: it stores, uploads, and distributes no video content.

Explicitly open / undecided:

- Whether the six-destination navigation model survives, and what the discovery surface is called.
- Whether any feature is dropped (none has been ruled out by the user).
- Long-term visual identity beyond the name.

## Brand Commitments

- Name: **NeoTV** (fixed).
- Personality implied by the product, not yet designed: quiet, fast, private, unglamorous about sources, generous about films.
- No colour, typeface, or logo system is contractual. The shipped icon is a black rounded TV outline on white; the app currently uses default shadcn-svelte tokens.
- Voice: Simplified Chinese, plain and direct. No marketing superlatives, no invented ratings or claims.

## Evidence on Hand

- Working frontend and Rust backend in this repository; `docs/ARCHITECTURE.md`, `docs/API_SOURCES.md`, `docs/STORES.md`.
- README screenshots of the Android build (light theme, poster grids, player) at `README.md`.
- App icons in `src-tauri/icons/` and `icon.png`.
- Live 豆瓣 and source-API data available at runtime through the backend; no offline fixture set.

## Product Principles

1. **Time-to-playing beats breadth of choice.** Every screen should shorten the path to a stream, not showcase the catalogue.
2. **Sources are plumbing, not content.** Never make the viewer admire the aggregator; make switching sources feel like changing a channel.
3. **The tablet is the reference device.** If a layout fails at 800×1280 in two hands, it fails.
4. **Private by construction.** No accounts, no telemetry, no server-side storage; the app says so by behaving that way.
5. **Trust is repaired instantly.** Failures name what broke and offer the next source in one tap.

## Accessibility & Inclusion

Not yet established with the user. Incumbent code targets keyboard operability, focus visibility, reduced motion, and light/dark `prefers-color-scheme`; the redesign should not regress those. Touch targets on tablet must meet at least 44×44 CSS px.
