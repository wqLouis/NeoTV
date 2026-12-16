//! Home-screen interaction state, motion curves and material helpers.
//!
//! Every animated transition here goes through the shared motion helpers in
//! `crate::ui::effects` (tween / spring / shimmer / hover-group helpers).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, BoxShadow, Context, Corners, Hsla, IntoElement, ScrollHandle, SharedString, Styled, point,
    px,
};

use crate::app::NeoApp;
use crate::theme::Theme;
use crate::ui::effects::shimmer;
pub use crate::ui::effects::{
    SPRING_150, SPRING_240, SPRING_320, ease_out_css as ease_out, fade_in_css, rise_in_css,
};

// CSS motion tokens are re-exported from `crate::ui::effects`.

// ---------------------------------------------------------------------------
// Interaction / async coordination state
// ---------------------------------------------------------------------------

pub struct UiState {
    pub hovered: HashSet<String>,
    pub fan_hovered: Option<String>,
    pub shelf_hovered: HashSet<String>,
    pub shelves: HashMap<String, ScrollHandle>,
    pub shelf_scroll_gen: HashMap<String, u64>,
    pub douban_pending: HashSet<String>,
    pub douban_tokens: HashMap<String, u64>,
    pub prefetch_scheduled: bool,
    pub anime_token: u64,
    pub anime_pending: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            hovered: HashSet::new(),
            fan_hovered: None,
            shelf_hovered: HashSet::new(),
            shelves: HashMap::new(),
            shelf_scroll_gen: HashMap::new(),
            douban_pending: HashSet::new(),
            douban_tokens: HashMap::new(),
            prefetch_scheduled: false,
            anime_token: 0,
            anime_pending: false,
        }
    }
}

thread_local! {
    static UI: RefCell<UiState> = RefCell::new(UiState::default());
}

pub fn with_ui<R>(f: impl FnOnce(&mut UiState) -> R) -> R {
    UI.with(|state| f(&mut state.borrow_mut()))
}

fn refresh(cx: &mut App) {
    cx.refresh_windows();
}

pub fn set_hovered(key: &str, hovered: bool, cx: &mut App) {
    let changed = with_ui(|s| {
        if hovered {
            s.hovered.insert(key.to_owned())
        } else {
            s.hovered.remove(key)
        }
    });
    if changed {
        refresh(cx);
    }
}

pub fn is_hovered(key: &str) -> bool {
    with_ui(|s| s.hovered.contains(key))
}

pub fn clear_content_interaction() {
    with_ui(|s| {
        s.hovered
            .retain(|key| !key.starts_with("poster-") && !key.starts_with("billboard-"));
        s.fan_hovered = None;
        s.shelf_hovered.clear();
    });
}

pub fn set_fan_hovered(id: Option<&str>, cx: &mut App) {
    let changed = with_ui(|s| {
        let next = id.map(str::to_owned);
        if s.fan_hovered != next {
            s.fan_hovered = next;
            true
        } else {
            false
        }
    });
    if changed {
        refresh(cx);
    }
}

pub fn fan_hovered() -> Option<String> {
    with_ui(|s| s.fan_hovered.clone())
}

pub fn clear_fan_hovered_if(id: &str, cx: &mut App) {
    let changed = with_ui(|s| {
        if s.fan_hovered.as_deref() == Some(id) {
            s.fan_hovered = None;
            true
        } else {
            false
        }
    });
    if changed {
        refresh(cx);
    }
}

pub fn set_shelf_hovered(key: &str, hovered: bool, cx: &mut App) {
    let changed = with_ui(|s| {
        if hovered {
            s.shelf_hovered.insert(key.to_owned())
        } else {
            s.shelf_hovered.remove(key)
        }
    });
    if changed {
        refresh(cx);
    }
}

pub fn is_shelf_hovered(key: &str) -> bool {
    with_ui(|s| s.shelf_hovered.contains(key))
}

pub fn shelf_handle(key: &str) -> ScrollHandle {
    with_ui(|s| {
        s.shelves
            .entry(key.to_owned())
            .or_insert_with(ScrollHandle::new)
            .clone()
    })
}

pub fn scroll_shelf(
    cx: &mut Context<NeoApp>,
    key: String,
    handle: ScrollHandle,
    direction: f32,
    max_scroll: f32,
    viewport_w: f32,
) {
    if max_scroll <= 4.0 {
        return;
    }
    let generation = with_ui(|s| {
        let g = s.shelf_scroll_gen.entry(key.clone()).or_insert(0);
        *g += 1;
        *g
    });
    let start_x = f32::from(handle.offset().x);
    // Scroll offsets are non-positive (content translated left); right scrolling
    // decreases the offset, left scrolling brings it back toward zero.
    let target_x = (start_x - direction * viewport_w * 0.82).clamp(-max_scroll, 0.0);
    if (target_x - start_x).abs() < 0.5 {
        return;
    }
    let entity = cx.entity().downgrade();
    cx.spawn(async move |_this, cx| {
        let start = cx.background_executor().now();
        let duration_ms = 320.0_f32;
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let elapsed = cx
                .background_executor()
                .now()
                .duration_since(start)
                .as_secs_f32()
                * 1000.0;
            let p = (elapsed / duration_ms).clamp(0.0, 1.0);
            let eased = ease_out(p);
            let x = start_x + (target_x - start_x) * eased;
            let ok = entity
                .update(cx, |_app, cx| {
                    let current_gen =
                        with_ui(|s| s.shelf_scroll_gen.get(&key).copied().unwrap_or(0));
                    if current_gen != generation {
                        return false;
                    }
                    handle.set_offset(point(px(x), handle.offset().y));
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !ok || p >= 1.0 {
                break;
            }
        }
    })
    .detach();
}

pub fn reset_wash() {}

// ---------------------------------------------------------------------------
// Loading / request coordination
// ---------------------------------------------------------------------------

pub fn next_douban_token(kind: &str) -> u64 {
    with_ui(|s| {
        let token = s.douban_tokens.entry(kind.to_owned()).or_insert(0);
        *token += 1;
        *token
    })
}

pub fn douban_token(kind: &str) -> u64 {
    with_ui(|s| s.douban_tokens.get(kind).copied().unwrap_or(0))
}

pub fn mark_douban_pending(kind: &str) {
    with_ui(|s| {
        s.douban_pending.insert(kind.to_owned());
    });
}

pub fn unmark_douban_pending(kind: &str) {
    with_ui(|s| {
        s.douban_pending.remove(kind);
    });
}

pub fn is_douban_pending(kind: &str) -> bool {
    with_ui(|s| s.douban_pending.contains(kind))
}

pub fn any_douban_pending() -> bool {
    with_ui(|s| !s.douban_pending.is_empty())
}

pub fn next_anime_token() -> u64 {
    with_ui(|s| {
        s.anime_token += 1;
        s.anime_token
    })
}

pub fn anime_token() -> u64 {
    with_ui(|s| s.anime_token)
}

pub fn mark_anime_pending() {
    with_ui(|s| s.anime_pending = true);
}

pub fn unmark_anime_pending() -> bool {
    with_ui(|s| {
        let was = s.anime_pending;
        s.anime_pending = false;
        was
    })
}

pub fn is_anime_pending() -> bool {
    with_ui(|s| s.anime_pending)
}

pub fn take_prefetch_slot() -> bool {
    with_ui(|s| {
        if s.prefetch_scheduled {
            false
        } else {
            s.prefetch_scheduled = true;
            true
        }
    })
}

// Style/motion wrappers are re-exported from `crate::ui::effects`.

pub fn hover_target(key: &str) -> f32 {
    if is_hovered(key) { 1.0 } else { 0.0 }
}

// ---------------------------------------------------------------------------
// Materials / colour helpers
// ---------------------------------------------------------------------------

pub fn with_alpha(mut color: Hsla, alpha: f32) -> Hsla {
    color.a = alpha;
    color
}

pub fn brightness(mut color: Hsla, factor: f32) -> Hsla {
    color.l = (color.l * factor).clamp(0.0, 1.0);
    color
}

/// `--elevation-float`.
pub fn elevation_float(theme: &Theme) -> Vec<BoxShadow> {
    if theme.dark {
        vec![
            BoxShadow::new(px(0.0), theme.s(8.0), crate::ui::ha(0x000000, 0.70))
                .blur_radius(theme.s(24.0))
                .spread_radius(theme.s(-6.0)),
            BoxShadow::new(px(0.0), theme.s(28.0), crate::ui::ha(0x000000, 0.90))
                .blur_radius(theme.s(64.0))
                .spread_radius(theme.s(-24.0)),
        ]
    } else {
        vec![
            BoxShadow::new(px(0.0), theme.s(6.0), crate::ui::ha(0x000000, 0.16))
                .blur_radius(theme.s(18.0))
                .spread_radius(theme.s(-4.0)),
            BoxShadow::new(px(0.0), theme.s(20.0), crate::ui::ha(0x000000, 0.28))
                .blur_radius(theme.s(44.0))
                .spread_radius(theme.s(-16.0)),
        ]
    }
}

/// `--elevation-panel`.
pub fn elevation_panel(theme: &Theme) -> Vec<BoxShadow> {
    if theme.dark {
        vec![
            BoxShadow::new(px(0.0), theme.s(1.0), crate::ui::ha(0x000000, 0.50))
                .blur_radius(theme.s(2.0)),
            BoxShadow::new(px(0.0), theme.s(16.0), crate::ui::ha(0x000000, 0.70))
                .blur_radius(theme.s(44.0))
                .spread_radius(theme.s(-14.0)),
        ]
    } else {
        vec![
            BoxShadow::new(px(0.0), theme.s(1.0), crate::ui::ha(0x000000, 0.05))
                .blur_radius(theme.s(2.0)),
            BoxShadow::new(px(0.0), theme.s(10.0), crate::ui::ha(0x000000, 0.16))
                .blur_radius(theme.s(30.0))
                .spread_radius(theme.s(-10.0)),
        ]
    }
}

/// The `.glass` utility's elevation: inset specular, hairline, soft shadow.
pub fn glass_shadow(theme: &Theme) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.0), theme.s(1.0), theme.glass_highlight).inset(),
        BoxShadow::new(px(0.0), theme.s(-1.0), crate::ui::ha(0xffffff, 0.04)).inset(),
        BoxShadow::new(px(0.0), theme.s(10.0), theme.glass_shadow)
            .blur_radius(theme.s(30.0))
            .spread_radius(theme.s(-12.0)),
    ]
}

/// Edge-arrow elevation from `layout.css`.
pub fn edge_arrow_shadow(theme: &Theme) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.0), theme.s(1.0), theme.glass_highlight).inset(),
        BoxShadow::new(px(0.0), theme.s(6.0), theme.glass_shadow)
            .blur_radius(theme.s(18.0))
            .spread_radius(theme.s(-8.0)),
    ]
}

// ---------------------------------------------------------------------------
// Skeleton blocks (effects::shimmer, matching `.skeleton`)
// ---------------------------------------------------------------------------

pub fn skeletonize<E: Styled + IntoElement + 'static>(
    theme: &Theme,
    id: impl Into<SharedString>,
    el: E,
    radius: gpui::Pixels,
) -> impl IntoElement {
    let base_color = with_alpha(theme.label, 0.07);
    let el = el.rounded(radius).bg(base_color);
    shimmer(theme, id, el, 1800)
}

// ---------------------------------------------------------------------------
// Custom painted images (scaled cover / animated ambient)
// ---------------------------------------------------------------------------

pub fn cover_bounds(
    bounds: gpui::Bounds<gpui::Pixels>,
    image_size: (f32, f32),
) -> gpui::Bounds<gpui::Pixels> {
    let (iw, ih) = image_size;
    if iw <= 0.0 || ih <= 0.0 {
        return bounds;
    }
    let bounds_ratio = f32::from(bounds.size.width) / f32::from(bounds.size.height).max(0.001);
    let image_ratio = iw / ih;
    let new_size = if bounds_ratio > image_ratio {
        gpui::size(
            bounds.size.width,
            px(f32::from(bounds.size.width) / image_ratio),
        )
    } else {
        gpui::size(
            px(f32::from(bounds.size.height) * image_ratio),
            bounds.size.height,
        )
    };
    let origin = point(
        bounds.origin.x + (bounds.size.width - new_size.width) / 2.0,
        bounds.origin.y + (bounds.size.height - new_size.height) / 2.0,
    );
    gpui::Bounds {
        origin,
        size: new_size,
    }
}

/// Paint a scaled, rounded cover image through a canvas so the hover zoom can
/// be animated without layout changes.
pub fn scaled_cover_paint(
    data: Rc<RefCell<Option<std::sync::Arc<gpui::RenderImage>>>>,
    radius: gpui::Pixels,
    scale: Rc<Cell<f32>>,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let data = data.borrow().clone();
            let Some(data) = data else {
                return;
            };
            let size = data.size(0);
            let iw = size.width.0 as f32;
            let ih = size.height.0 as f32;
            if iw <= 0.0 || ih <= 0.0 {
                return;
            }
            let base = cover_bounds(bounds, (iw, ih));
            let s = scale.get().max(0.01);
            let new_size = gpui::size(base.size.width * s, base.size.height * s);
            let image_bounds = gpui::Bounds {
                origin: point(
                    base.origin.x + (base.size.width - new_size.width) / 2.0,
                    base.origin.y + (base.size.height - new_size.height) / 2.0,
                ),
                size: new_size,
            };
            let r = radius;
            let corners = Corners {
                top_left: r,
                top_right: r,
                bottom_right: r,
                bottom_left: r,
            };
            let _ = window.paint_image(bounds, image_bounds, corners, data, 0, false);
        },
    )
    .size_full()
}

pub fn box_shadow_scaled(shadows: &[BoxShadow], p: f32) -> Vec<BoxShadow> {
    shadows
        .iter()
        .map(|shadow| {
            let mut shadow = shadow.clone();
            shadow.color.a = (shadow.color.a * p).clamp(0.0, 1.0);
            shadow
        })
        .collect()
}

pub fn _keep_window(_: Option<gpui::Window>) {}
