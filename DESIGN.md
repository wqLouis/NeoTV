# Design

<!-- impeccable:design-schema 1 -->

NeoTV is built as a first-party Apple-platform application: macOS 26 / iPadOS 26
language (Liquid Glass), system type, translucent chrome, and one warm accent.

## Identity

- **One idea:** a calm, private window onto a large film library. The window is
  Apple's; the films are the only loud thing on screen.
- **What it refuses:** the tinted-icon-rail dashboard, blue-accent SaaS shell,
  marketing hero panels, glass as decoration, and poster grids without a
  hierarchy.
- **Accent:** projector amber (`#FF9F0A` dark / `#E8890C` light) reserved for
  playback, progress, selection, and menu highlight. Never for navigation
  selection or body chrome.

## Type

System face only: `-apple-system`, `SF Pro Text/Display`, `PingFang SC`,
`Noto Sans SC`, `Microsoft YaHei`.

| Token    | Size / line | Weight | Use                        |
| -------- | ----------- | ------ | -------------------------- |
| title-1  | 28 / 1.18   | 700    | page titles                |
| title-2  | 22 / 1.20   | 600    | feature titles             |
| title-3  | 17 / 1.25   | 600    | shelf and section headings |
| headline | 14 / 1.30   | 600    | panel titles               |
| body     | 13 / 1.45   | 400    | default text               |
| subhead  | 12 / 1.38   | 400    | secondary rows             |
| footnote | 11 / 1.34   | 400    | metadata                   |
| caption  | 10 / 1.30   | 400    | labels, counts             |

CJK text carries no negative tracking; Latin numerals are tabular (`.tnum`).

## Palette

Dark is the reference (bed, lights off, tablet): window `#171718`, sidebar
`#1F1F21`, elevated surfaces `#202022` / `#2A2A2C`, hairlines
`rgba(255,255,255,.09)`, label ramp `#F5F5F7` → 60% → 32% → 14%.

Light (desk, daytime): window `#F6F6F6`, sidebar `#ECECEE`, elevated `#FFFFFF`,
label `#1D1D1F` with the same hierarchy. State colours are the platform's:
green `#32D74B`, amber `#FF9F0A`, red `#FF453A` (dark) and their darker light
equivalents.

Poster artwork is the only saturated colour on the screen; chrome never competes
with it.

**Platform palette.** 设置 → 外观 offers the platform's own colours whenever the
platform exposes them, and the row hides itself otherwise
(`systemPaletteStore.available`).

- **Android 12+ — Material You.** The host (`MainActivity.kt`) reads the dynamic
  palettes the system generated from the wallpaper (`system_accent1_500` …
  `system_neutral2_500`) and feeds their hue and chroma back through the tonal
  palette maths Material uses (`com.google.android.material.color.utilities`,
  already a dependency) to get the full role set in both modes. The page maps
  those roles onto its own tokens (`src/lib/utils/material-you.ts`): window and
  surfaces (`--bg`, `--bg-elev*`, `--sidebar`, `--menu-bg`, `--glass*`), the
  label ramp, hairlines and fills, `--bad`, and the accent family. The app keeps
  its own hierarchy — a grey window with white cards in light, each step lifted
  in dark — and takes only the tones, so a phone looks like NeoTV tinted by the
  wallpaper rather than a foreign app. Material You is adopted on first launch
  and can be switched off for good (the choice persists; a reset restores the
  default).

  Material's own neutrals are nearly grey — the wallpaper lives in the
  _containers_ — so a literal M3 reading of `surface` in light mode looked like
  the app's own palette with a coloured accent: switch it on, see nothing. The
  window still comes off `surfaceContainerHigh` and the cards off
  `surfaceContainerLowest`, but the **chrome** (toolbar, tab bar, rails, menus,
  the source sheet) is mixed with the scheme's `secondaryContainer`, and hairlines
  and hover fills pull the ink toward `primary`. A blue wallpaper therefore
  reads blue in the frosted capsules and the pressed states, in light mode as
  clearly as in dark.

- **macOS, Windows, GNOME — accent only.** The OS highlight colour
  (`AppleHighlightColor`, `AccentColorMenu`, `gsettings … accent-color`) maps
  onto `--accent`, `--accent-strong`, `--accent-soft`, `--accent-label`,
  `--accent-text` (as text it must clear 4.5:1 on both the canvas and its own
  tint) and `--selection`. Android before 12 and iOS expose nothing usable, so
  those hosts never show the row.

The _player_ accent follows the same switch; surfaces behind video
(`--player-chrome`) are always the dark chrome.

## Materials

Two layers, per Apple's guidance:

### Which navigation appears

One rule per form factor, resolved in JS (`matchMedia`) so the chrome can
cross-fade instead of snapping at a CSS breakpoint:

| Viewport  | Pointer                  | Chrome                                              |
| --------- | ------------------------ | --------------------------------------------------- |
| `< 48rem` | any                      | capsule tab bar at the bottom, pill drags to select |
| `≥ 48rem` | coarse                   | side rails: actions top-left, nav rail bottom-left  |
| `≥ 48rem` | fine                     | desktop sidebar + toolbar                           |
| `≥ 48rem` | coarse + 设置 → 桌面布局 | desktop sidebar + toolbar, same as a fine pointer   |

Anything that only exists in one of these forms has to disappear with it: the
browse pin writes a saved query into the sidebar, so it is not rendered on
touch or in the tab-bar shell (a control that promises a place the viewer can
never open is a bug, not a shortcut).

The rail is the foldable grammar from the iPhone Duo reference: a glass capsule
of 44px action circles pinned top-left, and the destination capsule pinned
bottom-left. Both capsules share `--rail-w` (a 44px target plus 6px of padding)
and sit one page gutter inside the chrome edges, so the content column reserves
`--chrome-edge + --rail-w` and keeps the same gutter between rail and content as
it keeps on the right. The right edge also adds `--safe-right` / `--danger-side`,
so a rounded or gesture-strip display never makes one side tighter than the
other. The rail never covers the last row the way the tab bar did. Rail and tab
bar leave with `translateX(-130%)` / `translateY(150%)` plus opacity, the
sidebar animates its width, and the content's padding transitions on the same
curve — so rotating a tablet or resizing a window is a morph, not a repaint.

### System insets and the gesture zones

Chrome never sits in a region the operating system owns. On Android those are
the status bar and display cutout at the top, the navigation bar at the bottom,
and the **system gesture zones** — the home swipe strip along the bottom edge
and the back swipe strips down the left and right edges, where the system takes
a swipe before the page does (`WindowInsets.Type.systemGestures()`). Anything
swipeable or tappable stays out of them.

An Android WebView does not populate `env(safe-area-inset-*)`, so the host
activity (`MainActivity.kt`) reads `WindowInsets` and writes `--inset-*` /
`--gesture-*` to the document root; both values are in CSS px, divided by the
display density. iOS and every other platform keep using `env()`.

| Token             | Meaning                                                 |
| ----------------- | ------------------------------------------------------- |
| `--safe-*`        | status bar, navigation bar, display cutout              |
| `--danger-side`   | back-swipe strips on the vertical edges                 |
| `--danger-bottom` | home-swipe strip on the bottom edge (≥ nav bar)         |
| `--corner-radius` | radius of the rounded display corners (Android 12+)     |
| `--corner-safe`   | half of it: how far edge-anchored chrome steps in       |
| `--chrome-bottom` | where floating bottom chrome sits, clear of the nav bar |
| `--chrome-edge`   | where fixed side chrome sits, clear of the strips       |
| `--rail-w`        | width of a tablet rail capsule (44px target + padding)  |

All of them are divided by `--ui-scale`, because `zoom` on the root scales the
chrome but not `env()` or an inline px value.

The toolbar starts below `--safe-top`, and so does the **desktop shell**: 设置 →
桌面布局 on a tablet turns the sidebar on, and the sidebar is the one surface that
is a window panel rather than a floating capsule, so it takes `--safe-top` /
`--safe-bottom` into its own margin and `--safe-left` / `--corner-safe` into its
first gutter. Without that the traffic-light strip — and the 设置 row at the
bottom — sat under the system bars. Bars stay visible; immersive mode is still
the player's alone. The top-right settings button is likewise never under the
status bar or a cutout. Its scroll-edge veil does not: it runs from
the physical top of the window, across the status bar and the cutout, and only
dissolves under the toolbar. Anchored to the toolbar it started with a hard line
right below the status bar — sharp content above, frosted below — which read as
the fade having been pushed down.

The tab bar floats `--chrome-bottom` above the bottom edge and is inset by
`--danger-side`, so scrubbing the selection pill cannot be read as a home or back
swipe. `--chrome-bottom` clears the **navigation bar**, not the wider
`systemGestures()` strip: the bar is what is drawn there and what a tap must not
cover, while the extra strip reserves a _swipe_ — and the pill only takes
horizontal drags, which the system does not claim at the bottom edge. Sizing the
bar to the gesture strip is what floated the tab bar ~24px too high on devices
that report a 48px strip around a 24px handle. Vertically swipeable surfaces
(sheets) still pad themselves by `--danger-bottom`, and the back-swipe strips
stay honoured on the sides. Bars stay visible for the normal UI —
immersive mode is reserved for the player, which asks the host for it over the
`NeoTVAndroid` bridge. Navigation items are 48 px targets; the tablet rail and
its pill grew to 44 px for the same reason.

Rounded display corners are not an inset — nothing reports them through
`safe-area-inset-*` — but the panel still shaves that area, so a control placed
near a corner gets cut. The host reads the real radius from
`WindowInsets.getRoundedCorner()` and the toolbar, both rails and the floating
tab bar step in by `--corner-safe` (half the radius, capped at 2rem). That holds
even if the status bar inset were 0: at half a radius the corner arc reaches
only `0.134R` down the side, far above the first control row.

- **Chrome (Liquid Glass):** toolbar controls, popovers, menus, tab bar, rails.
  `backdrop-filter: blur(28–48px) saturate(180–190%)`, an inset specular line,
  a 1px light border, and a soft outer shadow. Controls float as separate
  capsules with 8px gaps; there is no continuous toolbar bar.
- **Panels:** the sidebar is an inset, rounded panel (`18px`) floating on the
  window canvas with a soft shadow, the Tahoe window grammar — not a full-height
  column butted against the content.
- **Content (standard materials):** cards, hero, list rows, settings groups.
  Solid or lightly tinted surfaces with hairlines. No glass inside the content
  layer.

A **lean paint profile** (`<html data-perf="low">`) swaps every glass surface for
a solid one — sidebar, menus, toasts, toolbar scroll band, player chrome — drops
the hero's blurred poster wash, disables pulses and View Transitions, and is the
default on WebKitGTK/Linux, where shared-memory compositing makes
`backdrop-filter` cost whole frames. That default is about the _shared-memory_
path: where the host keeps WebKitGTK's zero-copy DMABUF frames (see
`docs/ARCHITECTURE.md`, Linux GPU), 完整 is affordable again and the user can
have the glass. 设置 → 外观 → 视觉效果 forces 自动 / 精简 / 完整; the choice is
applied before first paint from `app.html`.

The sidebar is a floating glass panel (`.material-sidebar`: 76% material, 40px
blur, hairline, panel elevation). Nothing scrolls beneath it, so the material
samples the window canvas rather than posters — no compositing artifacts, and
it still reads as Tahoe chrome.

### Window chrome

The desktop window is frameless, so the app supplies its own title bar: the
sidebar and the toolbar carry `data-tauri-drag-region="deep"`, and Tauri's
injected handler moves the window on press and toggles maximize on double
click. Dropdowns, links, buttons and fields step out of the region on their
own; `ui/SearchField` opts its whole form out explicitly so pressing the
capsule's padding focuses the input rather than the window. Nothing is a drag
region on a phone, where there is no window to move, or when 设置 → 外观 →
系统标题栏 restores the native one.

## Geometry

Concentric radii: window/hero 20–22, sidebar 18, panels 16, tiles and menus 12,
controls 8–9, popup rows 7, chips, search fields, selects, segmented controls,
the tab bar and both rails fully rounded. A popup always sits one radius step inside the
radius of what it opens from.

Spacing follows a 4px grid: 4, 8, 12, 16, 20, 24, 32, 40. Sidebar 232px,
toolbar 56px, page gutters 20px (32px on wide windows), shelf gap 12px,
poster grid gap 12 × 20. Page gutters are `--page-x`: 16 → 24 → 32 by breakpoint,
and shelves bleed to that gutter.

Poster grids step by breakpoint rather than squeezing in whatever fits: three
cards on a phone, four from 640, then five/six/seven as the window earns it. A
narrow window shows fewer, larger posters instead of a wall of thumbnails. Shelf rails size their cards with `clamp(7rem, 8.2vw, 10rem)`
so both surfaces feel like the same collection at different scales.

**UI scale.** 设置 → 外观 → 界面缩放 zooms the document root 90–125%, so
text, controls and materials grow together. `zoom` does not adjust viewport
units or the layout viewport for `dvh`, so viewport-sized surfaces read
`--app-h` / `--app-w`, and top-layer popovers convert visual
`getBoundingClientRect()` coordinates back to layout px through
`getUiScale()`. The stored scale is applied from `app.html` before first
paint.

Controls: buttons 28/32/36 tall, search field 28 (toolbar) or 36 (page),
text fields 32, selects 28/32, switches 42 × 24, segmented control 32 with a
raised thumb, sidebar rows 32 with a 9px radius. Toolbar controls are 28px so
the search capsule and the circular buttons share one baseline.

## Components

- `ui/Button` — glass secondary, amber primary, ghost, danger; no anchor variant.
- `ui/SegmentedControl` — capsule tablist with a sliding raised thumb, one
  height everywhere: a 28px segment inside the 3px inset, 11px label, so it
  lines up with the 28px chips and selects beside it. It used to take a `size`
  prop, which let two of these sit in the same settings group at 34 and 38px —
  a segmented control is one control. The 44px touch target is a halo, never a
  taller pill.
- `ui/SearchField` — one input for both places: 28px capsule in the toolbar,
  36px on a page. Magnifier 12px, 12.5–13px text, clear control appears only
  with a value, Escape clears then blurs, ⌘F focuses it from anywhere.
- `ui/TextField` — labelled field: 11px label, 32px input, helper or error text,
  accent ring on focus, `aria-invalid` on error.
- `ui/Select` — a real pop-up button plus a custom `role="listbox"` in the top
  layer: capsule trigger, 12px list, 28px rows, checkmark on the current option,
  arrow/Home/End/typeahead keys, Esc and outside-click close, focus returned to
  the trigger. The list centres on its trigger when it is wider, and left-aligns
  when narrower. No native picker anywhere (the native one cannot be branded in
  WebKitGTK, and `appearance: base-select` is not supported there yet).
- `ui/PosterCard` — 2:3 art, 12px radius, **borderless**: no ring, no resting
  shadow, elevation only on hover. The score rides on the artwork as a 50%
  black badge, so the caption stays two lines: title (13/500, label) and one
  meta line (11, label-3) joining `year · genre` or the kind with `导演 …` /
  `主演 …`. Right-click menu (`ui/Menu`).
- Side rail (`+layout.svelte`, compact touch) — actions (搜索, 设置) and
  destinations (首页, 浏览, 片库) as two vertical glass capsules, 44px circles,
  selection pill sliding with `translateY` and spring easing: the plate is the
  thing that moves, so changing destination is one gesture rather than two
  colour swaps. The icon fills and takes the accent on top of it. Labels stay in
  `aria-label`; the icons carry the meaning. The toolbar carries **no centred
  title capsule** — it repeated the one word the rail or sidebar is already
  showing, and it sat in the middle of the search field's own row.
- Toasts (`ui/sonner`) — rendered `unstyled`: sonner keeps the stacking, the
  enter/exit and the swipe, the app draws the box. One surface with two widths:
  a 24rem card on a desktop, a snackbar across the gutters on a phone, sitting
  above the tab bar (`--toast-w`, `--toast-pad`, `--toast-gap-bottom`). Title
  13.5/500, description 12.5 in label-2, 16px icon, 12–13px radius, menu
  elevation and the same glass as a menu.
- Return to top (`browse`) — a 44px glass circle that fades in once the grid is
  a screen and a quarter past the top, floating above the tab bar on a phone and
  in the corner from 48rem up, clear of the safe area and the corner arc.
- `ui/Shelf` — horizontally snapping rail with hover chevrons, no visible
  scrollbar; touch swipe on tablets.
- Home billboard (`.billboard`, `+page.svelte` + `layout.css`) — the one
  cinematic surface, and the only place the app spends a poster's colour over
  a whole panel. The art is over-saturated (270%) and under-exposed (74%)
  _before_ it blurs at 64px: blurring a poster as-is spreads paper, not
  picture, and that is what made the old wash invisible. It sits under a
  101° scrim from `--bg-elev`, which keeps the copy side legible while the
  open side stays pure light. The panel is capped at 74rem and centred in the
  content column: the shelves are rails that fade out, this is the one object
  on the page, and its composition — poster, copy, hand — is dense enough to
  earn the width it takes. From 1280 the poster becomes the panel's spine: it
  runs full height from the left edge and dissolves into its own light with a
  mask (62% → 84% → 0) instead of cutting the panel in two. Below 1280 it
  stays a padded 12px card, and the hand of three real titles from the same
  row (`billboard-fan`) tucks under the actions; from 1280 the hand floats in
  the open side and the copy column reserves exactly its width
  (`--fan-w`, computed from `--card` and `--fan-count`) plus the gutter, so the
  deck can never overlap the text. Picking a card promotes it: the outgoing
  cover keeps painting for 700ms while the incoming one blooms and the copy
  re-enters through a 6px→0 focus pull. On a fine pointer the poster leans up
  to 8°/7° and the field trails 14px behind it; a 6% specular sheen follows
  the pointer. The lean profile drops the wash, the sheen and the lean,
  leaving a solid panel that keeps the deck.
- `ui/Menu` — top-layer popover at 94% material (menus must stay readable over
  poster art), 12px radius, 5px inset, 26px rows, 13px text, amber row
  highlight with dark label, checkmark column, right-aligned shortcuts, section
  headings and separators, arrow/Home/End keys, Esc and outside-click dismiss
  with focus returned to the trigger.
- `ui/SettingsGroup` / `ui/SettingsRow` — inset grouped lists.
- Toasts — sonner keeps the motion; the surface is the 12px menu material,
  13px/500 title, 12px description, compact (fit-content, centred).
- `components/VideoSourceOverlay` — the title page. The poster is the card: it
  fills the column edge to edge, and 豆瓣 score, title (24/700, white) plus
  `year · genre · region · runtime` sit on the artwork's own darkened band
  (`.poster-scrim` 88% → 0 with a masked 10px `.poster-blur` the lean profile
  drops). Director, cast, 简介 and 豆瓣短评 follow on the panel surface, which
  scrolls with the same top/bottom edge fade as the line list. Below `lg` the
  page is a full-screen cover; at `lg` it is the two-pane dialog. Fastest line
  first, signal bars from
  measured latency, accent reserved for the "最快" marker. Metadata comes from
  `subject_abstract`; a synopsis is only reused when a source's title matches
  exactly, because the search is fuzzy and happily returns 我不是食神.
  The list is **relevance first**: only groups whose title contains the film's
  own name are unlabelled rows; everything else waits behind one `其他相似结果`
  disclosure, which previews five of them while closed (a single row in an
  704px pane reads as a broken sheet) and reveals the rest on demand. The
  disclosure is one row of 13px text, never a second card. Rows carry no
  "待测速" placeholder — the column keeps its width, and the pane header says
  `正在测速…` once, or `按速度排序` when the ranking is real; the first-row tint
  and the 最快 badge only appear once a measured order exists. A group without
  artwork gets a `bg-fill-2` tile with a 4px `FilmSlate` at label-4, never a
  blank 40×60 box.
- Downloads — one folder, four ways in. `components/DownloadsList` is the 下载
  tab of 片库; 设置 → 下载 shows the folder and hands the platform's picker to
  `download_set_directory` (a folder that later disappears falls back to the
  default instead of failing every download, and finished files stay where they
  were written — the list reads both). A line row carries a 下载 glyph beside
  its play pill (its own button, not a nested one: on touch both need 44px) and
  opens the same picker for that line — a film starts at once, a series asks.
  右键 → 下载 on a poster resolves the title through the viewer's own sources and
  downloads the first line that answers with a playlist.
  **A series is downloaded in runs, not one episode at a time.** 下载 in the
  player opens `components/EpisodeDownloadPicker`: a capped sheet of episodes
  with a real checkbox each, 全选, and a footer that says what the button will do
  (`下载 12 集`, then `已选 12 集`). Episodes already queued or on disk are marked
  已在列表 and cannot be picked twice, and a film — one episode — skips the
  question entirely. 番剧 uses the same sheet; each chosen episode is resolved
  through its rule first and the footer reports `正在解析 3/12`, with the static
  pass only (a probe is 25s per episode, which a batch of twelve must not ask
  for). Rust runs two downloads at a time and keeps the rest `queued`, so a
  whole season can be handed over in one tap without opening a hundred sockets.
  On Android a `dataSync` foreground service (`DownloadService.kt`, raised over
  the `NeoTVAndroid` bridge while anything is running) keeps the process alive
  when the app is not on screen; the ongoing notification is the price of that
  guarantee, and the service is lowered when the last file lands.
- `mods/anime/AnimeSourcesOverlay` — the same shell and the same two-pane
  grammar for 番剧: poster pane with Bangumi score/tags/首播/简介, list pane where
  each **rule** is one section (name, hit count, elapsed, per-rule inline error)
  and a hit expands to that rule's roads and episodes. One visual language, two
  providers: lines from AppleCMS sources here, roads from Kazumi rules there.
- Filter sheet — compact widths fold 类型/地区/评分 into one 筛选 button that
  opens a bottom sheet of 36px chips; the selected filters come back as
  removable chips above the grid. Desktop keeps the three selects.
- `components/PlayerControls` — chrome over video in two states, one control
  language, and no plates: over a film every control is its own glyph or label
  on a scrim, because a floating panel covers the picture it is meant to serve.
  The material still exists (`--player-chrome`, used by the debug panel and the
  slider's hover capsule), and the targets still behave: 36px on a mouse, 44px
  under `pointer: coarse` — the tablet is the primary device — but growing the
  target now costs nothing visually, since the box is invisible. Labels sit at
  12.5px/600 with 14px bold Phosphor glyphs, and there is one amber play.
  While playing: the back glyph, the title and its source/episode line centred on
  the window — not on the space left over by two unequal button groups — the
  播放设置 glyph, and **one** bar across the bottom edge, inset by the same
  clearance as the curtain so the rail lands where it will land when the film
  pauses. On a tablet or a desktop that bar is a single line: play, ±10s, the
  rail (elapsed, scrubber, remaining), then mute, volume, debug and fullscreen —
  the scrubber gets the whole width of the frame instead of a third of it,
  because there is no longer a panel with a fixed measure to fit inside. The rail
  drops to a line under the transport only when the window is too narrow to hold
  a usable scrubber, which is a second row instead of a 60px slider.
  Pausing opens the curtain over a gradient that starts below the middle of the
  frame — a full-frame tint would dim the whole picture the moment it stops:
  the title at display size with its source/episode line, the large amber play
  between ±10s glyphs, the same rail, then 播放设置 (and 选集 / 下载本集 when the
  caller offers them) with mute, volume, debug and fullscreen trailing.

  The two states are never swapped, and they are not two different controls
  either. Both layers stay mounted and everything cross-fades, but the play
  button and the scrubber are _the same_ control in two places, so they fly:
  when the state flips, each incoming copy is measured against the outgoing one
  and plays a FLIP (`translate` + `scale`) out of its old box — the amber play
  grows 36 → 56px on its way from the bar's corner to the transport cluster, the
  rail leaves the bar and widens to the width of the frame — while the scrim
  fades in over 320ms, the copy rises 14px 60ms behind it, and the rest of the
  compact chrome steps out by 10px. Resuming plays the same move backwards, and the chrome waits 90ms so the
  curtain is already lifting before the controls arrive. The back chip is not
  duplicated: it lives outside both layers, because a chip that sits in the same
  place in both states can only flicker if it is cross-faded. Both sides keep
  `inert` on the layer that is not in play, so a hidden control never takes a tap
  meant for the film.

  The gesture grammar follows the same logic. A tap on the film reveals or hides
  the chrome and nothing else — it never starts or stops the picture, so the
  timecode can be read without losing your place. Space (or K) is the transport
  key and works even while a control holds focus; Enter presses whatever control
  is focused. A second tap on the same half inside 280ms seeks, and puts the
  chrome back exactly as the first tap found it.

  Hiding answers at once; revealing waits out that 280ms window first, so a seek
  that starts right after a tap never flashes the HUD on its way in — the seek
  burst is the only thing that answers. A pointer that merely drifts while it
  clicks (under 6px) never wakes the chrome either, and neither does a touch:
  only a real move does. That is what keeps a double click on the desktop from
  calling out the overlay it was not asking for.

  The player is the one screen that runs edge-to-edge in landscape, so its
  layers use the same clearance tokens as the rest of the chrome: every floating
  element steps in from `--safe-left/--safe-right` and `--corner-safe`, and the
  curtain copy from a clamp that is at least the cutout — a corner arc cuts a
  back chip in fullscreen exactly as it cuts the tab bar. Bars are hidden by the
  player (immersive), so `--safe-top`/`--safe-bottom` are 0 there and only the
  cutout and the corner radius do the work. Android also rotates the phone into
  landscape while the picture is on screen and hands the screen back on exit
  (`setOrientation` over the `NeoTVAndroid` bridge, `SENSOR_LANDSCAPE` so either
  handedness works); 设置 → 播放 closes the door with 播放时横屏.
  `components/PlayerSlider` owns both sliders (progress and volume). It reads
  the pointer from the same track box the fill and thumb are drawn in — a
  native range input insets its track by half a thumb and drifts at the ends —
  so the thumb is always under the cursor at any UI scale. Pointers preview
  (elapsed label and hover capsule follow, the video seeks once on release),
  the thumb is always visible, `role="slider"` takes arrows/PageUp/PageDown/
  Home/End. Debug opens a panel with preload stats, worker chips and the live
  console log stream instead of a separate overlay. The settings sheet is
  scoped `.dark`: the player is always dark, so its sheet is too, even when the
  system is light.

  That sheet is a floating panel, not a plate welded to the window edge: it is
  inset from `--safe-top`/`--safe-right`/`--corner-safe`, capped by `--app-h`,
  and hugs its content, so 播放速度 alone is a small card in the top-right (where
  the chip that opened it lives) and sixty episodes grow it into a scroller.
  Inside it reads as three inset lists, not a form: 播放速度 is the
  `ui/SegmentedControl` capsule, 线路 is a grouped card whose live row carries
  the accent tint and a check, 选集 is a 4-column grid on one surface whose live
  cell is the only place the accent is painted solid — it answers "where am I"
  at a glance. Opening on 选集 scrolls the grid into place with the episode that
  is playing in view, and the scroll body dissolves its first and last 24px
  (`mask-image`, driven by `scrollEdge`) instead of slicing a row against the
  header. Focus lands on the panel, not on 关闭.

- `components/TrafficLights` — real window controls on Windows/Linux, 12px.
  The whole custom chrome is optional: 设置 → 系统窗口装饰 hands the frame back
  to the OS (`setDecorations`) and the lights disappear, leaving the 10px strip
  behind the sidebar. Nothing else in the layout moves.
- Sidebar filters — 固定到边栏 on the browse page stores the current
  类型/地区/评分 combination as a `/browse?…` link under a 筛选 heading in the
  sidebar. Compact widths have no sidebar, so the same feature lives in the
  filter sheet: a 已固定 list at the top (tap to apply, ✕ to unpin) and a
  固定这组筛选 toggle at the bottom, wired to the same store and the same
  file on disk. A pin is just a link, so it deep-links, highlights when its query is
  the current one, and unpins from a hover ✕ (no hidden drag or menus).
  Selecting filters rewrites the URL with a shallow replace, so the address bar
  and the pins never drift apart.

## Loading

Skeletons are the layout, not a generic block grid: the home skeleton draws the
hero panel at real padding with a poster-sized block, then shelves with the same
title row, card width (`clamp(7rem, 8.2vw, 10rem)`), 12px radius and two caption
lines the real cards will have. Every block fades in over 240ms and the row's
right edge is masked to transparent so it dissolves instead of slicing through a
poster. The fill is `color-mix(in srgb, var(--label) 7%, transparent)` with a 5%
shimmer, which lands at the same contrast in both themes — a grey slab in dark
mode is a bug, not a skeleton.

## Motion

Three durations, one curve family: `--dur-1` 90ms (press, menu), `--dur-2`
140ms (colour, hover, exit), `--dur-3` 240ms (thumb slides, sheets), all on
`cubic-bezier(.32,.72,0,1)`.

- Menus enter from the corner nearest their anchor: 4px rise plus 0.97 → 1
  scale in 90ms, exit over 140ms with `display`/`overlay` as discrete
  properties, so the popover stays painted until it has faded.
- The billboard cuts, it never cross-fades its own frame: two wash layers are
  the maximum, the outgoing art fades out over 700ms while the incoming blooms
  in over 640ms, and the copy arrives behind a blur that pulls into focus in
  420ms — the field changes like light, not like a slide. A 36s drift keeps the
  field alive at rest (opacity/transform only, reduced motion cancels it), and
  a `view()` timeline dims the field to 45% as the panel leaves the scrollport
  (progressive: no fallback where the timeline is absent).
- Route changes use the View Transitions API on the content area only
  (`view-transition-name: app-content`, root snapshots disabled): old fades
  down 130ms, new rises 5px in 200ms. Where VT is missing, the same fade runs
  as a WAAPI fallback — no remount, no layout thrash. Compact windows skip VT
  and use the WAAPI fade, so the live bottom tab bar is never snapshotted (and
  never pseudo-scaled by the UI zoom). Sibling top-level destinations
  (首页/浏览/搜索/片库/设置) use the WAAPI fade too: their panels differ in
  height, and a snapshot cross-fade reads as the old page stretching rather
  than a navigation.
- Bottom sheets (`data-sheet="bottom"`) fly the height of the panel in 420ms on
  the sheet curve, so they read as a sheet arriving rather than a card popping.
  The attribute is only a hint: at `lg` most of those dialogs (rules shop, rules
  manager, trace panel, filter sheet) become floating cards, and a card that
  rises from the bottom edge travels a distance it does not live at — it reads as
  overshooting its own position. So the motion asks the layout: a slide needs a
  sheet that actually hangs off the bottom edge (or one that already fills the
  screen); anything else pops in place with the 8px rise.
- Dialogs animate with WAAPI, not CSS `allow-discrete`: the card fades and rises
  8px plus 0.98 → 1 in 320ms on open, and the close runs 170ms _before_
  `dialog.close()` so WebKitGTK (no discrete `display` transitions) animates
  too. The scrim carries the fade in both directions, so the panel itself never
  shows the page through it — 280ms on the ordinary curve, not the sheet curve:
  a 220ms expo-out fade is 85% dark in the first four frames, which reads as the
  screen simply going black the moment the dialog opens.
- `prefers-reduced-motion` keeps the wash and drops the travel: the backdrop
  still fades (180ms) and the panel is simply there. An OS that asks for less
  motion is asking for less _movement_ — a scrim that snaps to full black is not
  the calm version of the same thing, it is a flicker.
- Seeking answers with one glyph, not a sentence. A double tap (or double click)
  on a half of the film darkens that half under a soft elliptical veil and puts
  a 76px circle on it: double chevrons for the direction, the number of seconds
  beneath with a 10px 秒 at 55% white. No verb — the chevrons carry it, and the
  same unit answers the arrow keys and the ±10s chips in the centre. Repeated
  taps on one side accumulate inside 900ms (10 → 20 → 30) instead of restarting,
  and the circle pops on the spring curve (0.86 → 1.05 → 1) keyed on the new
  total. The whole burst folds away by itself over 860ms, and a tap never wakes
  the chrome, so seeking leaves the film alone.
- Pause ⇄ play is a shared-element move, not a dissolve of two overlays: the
  play button and the rail are measured before and after the state flip and
  animated from the old box into the new one (FLIP, 420ms on the standard
  `cubic-bezier(.32,.72,0,1)`), so the control the thumb just touched is the
  control that arrives at the bigger size. The rail's `scaleX` stays within
  1.05 of unity, so the timecodes never visibly stretch. Skipped entirely under
  `prefers-reduced-motion`, where the state change itself carries the meaning.
- Source sheets animate their own height (240ms) when skeletons turn into
  results, so loading never snaps the card.
- Disclosures open where they stand: 其他相似结果 and the phone's 简介 slide their
  own height (300ms, `slide`), and a 简介 paragraph grows from six lines to its
  measured `scrollHeight` instead of snapping to full height
  (`ui/ExpandableText`). The 展开 affordance only exists when the copy is
  actually clipped, measured from the rendered box rather than guessed from a
  character count.
- Only `transform`, `scale`, `translate`, `opacity` and colour are animated;
  never `width`, `height` or `top`. One exception, because it is the gesture
  itself: a disclosure opens its own `height`/`max-height` (其他相似结果, 简介,
  the phone's copy block) — 300ms, expo-out, measured, never a guessed ceiling.
- `prefers-reduced-motion: reduce` removes every transition and animation.

The page bottom carries the same idea at full strength: a 96px `--bg` fade under
the last row, tall enough to sit behind the tab bar, so a cut-off shelf reads as
"more below" instead of a clipped image.

Scroll edges: content keeps moving behind the chrome, so the boundary is a
5px masked blur plus a scrim gradient that dissolves over 72px, opaque across
the status bar and the cutout so the veil starts at the physical top of the
window (no shear line under the bars). Nothing is fully hidden — a card passing
under the toolbar is frosted, not erased. The lean profile drops the blur and
**strengthens the veil in exchange**, because the blur was doing half the work:
it reaches 92px down and stays solid for the first 12px under the status bar, so
scrolled content never grazes the toolbar. A blur-free veil at the full
profile's 40% left the top of the page legible through the toolbar — the one
place where "frosted, not erased" turns into "text over text".
Scrollbars are **off by default**. Every scroller inside the shell is a pane
with its own edge fade, so a system bar is either duplicate feedback or — the
case that made this a rule — a stripe that flashes for a frame while a snapshot,
a zoom step or an expanding disclosure momentarily overflows its pane. The
document itself never scrolls (`html, body { overflow: hidden }`), the shell is
a fixed-height box, and `* { scrollbar-width: none }` keeps the engine from
drawing one. A scroller that genuinely earns a bar opts in with
`.scrollbar-visible`, which is the page scroller (`#main-content`) on a fine
pointer only: there the bar answers "how far into this list am I", and
`scrollbar-gutter: stable` keeps a tab switch from shifting the content
sideways. On touch the fades and the 回到顶部 button do that job, and a bar would
only widen the right gutter.

## States

Hover lifts cards 2px (only on devices with a pointer) and brightens surfaces;
press scales to 0.97; focus is a 2px amber outline with 1px offset; disabled is
35% opacity. Hover-only affordances (shelf arrows) are always visible under
`@media (hover: none)`, so tablets and touch laptops never hide a control. Empty states carry
an icon, one sentence, and one action. Loading uses skeletons shaped like the
final content, never a spinner over the whole page.

## Do not

- No gradient text, no glass in the content layer, no coloured glow on buttons.
- No emoji or Unicode glyphs as icons; Phosphor at matching weights (fill for
  the active item).
- Sidebar selection is the accent tint (Tahoe's selected capsule), never a grey row.
- No pure black outside the player.
- No animated layout properties, no transition on `all`, no bounce beyond the
  single 0.97 press scale.
