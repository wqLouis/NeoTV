//! Reusable motion and material effects for the GPUI 0.3 shell.
//!
//! This module centralises the Tauri frontend's motion grammar and liquid-glass
//! recipes so screens do not grow their own one-off animations:
//!
//! * **Motion tokens** — `DUR_1` (90ms, press/menu), `DUR_2` (140ms,
//!   colour/hover/exit), `DUR_3` (240ms, thumb slides/sheets), plus the dialog
//!   (320ms), scrim (280ms), sheet (420ms) and reduced-motion (180ms) tokens.
//! * **Easing** — the standard `cubic-bezier(.32,.72,0,1)` solved accurately,
//!   plus cubic out/in and a soft CSS-ease curve.
//! * **Element helpers** — fade, rise, menu/dialog/sheet entrances, pulse,
//!   shimmer and SVG scale-or-fade. Every duration-based helper goes through
//!   `AnimationExt`, so GPUI automatically renders a static state when
//!   `App::reduce_motion()` is set (oneshot animations land on their end
//!   state; repeating animations hold their start state).
//! * **Springs** — NeoTV's `snappy` / `smooth` / `bouncy` presets and wrappers
//!   over `gpui::SpringAnimation`, with optional initial values so a spring can
//!   animate in or retarget without remounting.
//! * **Animated state transitions** — `MotionHoverExt`, `MotionPressExt`,
//!   `MotionStateExt`, `MotionFocusExt` and `MotionGroupHoverExt` are drop-in
//!   replacements for GPUI's instantaneous `.hover`, `.active`, `.focus` and
//!   `.group_hover` styles. Their elements interpolate *every* property in a
//!   style delta (solid backgrounds, text/border colours, opacity, box
//!   shadows, inset/size/margin/padding, border widths, radii, font weight,
//!   font size and line height) with retargetable springs while preserving the
//!   inner element's event listeners and parent/child chaining. `animate_bool`
//!   and `group_hover_animate` cover non-interactive elements (including SVG
//!   icons), `tween_element` / `TweenExt` cover duration-based properties, and
//!   the `svg_*` spring helpers animate `Transformation` (scale/translate) on
//!   icons. No UI state should use raw `.hover`/`.active`/`.group_hover`/
//!   `.focus` styles or direct GPUI animation calls.
//! * **Liquid glass** — `GlassTier` maps the theme's glass tokens to fill,
//!   hairline border, inset specular highlight, soft outer shadow and an
//!   optional top sheen gradient, all derived from `Theme`.
//! * **Magnetic hover** — pure parallax math plus a small builder that tracks
//!   pointer movement and feeds a persistent `MagneticState`.
//!
//! ## GPUI 0.3 notes
//!
//! `gpui::Transformation` (scale/translate/rotate) only exists on `Svg`; `Div`
//! styles have no transform/scale property. Dialog and menu helpers therefore
//! use opacity + relative `top` travel, while their `MotionFrame` still exposes
//! the intended scale value (and [`scale_or_fade_svg`] implements it for SVG
//! icons). Likewise GPUI's leave event is `on_mouse_exit` (there is no
//! `on_mouse_leave`) and persistent element state is held in an `Rc<Cell<_>>`
//! here rather than a `State` type (GPUI 0.3 has no such type).

#![allow(dead_code)]

use std::cell::{Cell as StdCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AbsoluteLength, Animation, AnimationExt, AnyElement, App, Background, Bounds, BoxShadow, Div,
    Element, ElementId, Fill, FocusHandle, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement, Interactivity, IntoElement, LayoutId, Length, MouseButton, MouseExitEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, SharedString, SpringAnimation, SpringConfig,
    Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Svg, Transformation, Window,
    canvas, div, linear_color_stop, linear_gradient, percentage, px, relative, size,
    transparent_black,
};

use crate::theme::Theme;

// ---------------------------------------------------------------------------
// Motion tokens
// ---------------------------------------------------------------------------

/// `--dur-1`: presses and menus (90ms).
pub const DUR_1_MS: u64 = 90;
/// `--dur-2`: colour, hover and exits (140ms).
pub const DUR_2_MS: u64 = 140;
/// `--dur-3`: thumb slides and small sheets (240ms).
pub const DUR_3_MS: u64 = 240;

/// Dialog card enter (320ms).
pub const DUR_DIALOG_MS: u64 = 320;
/// Scrim fade in both directions (280ms).
pub const DUR_SCRIM_MS: u64 = 280;
/// Bottom sheet travel (420ms).
pub const DUR_SHEET_MS: u64 = 420;
/// Reduced-motion fade (no travel) token, kept for callers that explicitly
/// branch on the preference.
pub const DUR_REDUCED_MS: u64 = 180;
/// Typical duration of a sampled spring curve. Physical springs settle by
/// configuration; this token is for non-spring fallbacks and tests.
pub const DUR_SPRING_MS: u64 = 320;

/// `--dur-1` as a `Duration`.
pub const DUR_1: Duration = Duration::from_millis(DUR_1_MS);
/// `--dur-2` as a `Duration`.
pub const DUR_2: Duration = Duration::from_millis(DUR_2_MS);
/// `--dur-3` as a `Duration`.
pub const DUR_3: Duration = Duration::from_millis(DUR_3_MS);
/// Dialog enter duration.
pub const DUR_DIALOG: Duration = Duration::from_millis(DUR_DIALOG_MS);
/// Scrim fade duration.
pub const DUR_SCRIM: Duration = Duration::from_millis(DUR_SCRIM_MS);
/// Sheet travel duration.
pub const DUR_SHEET: Duration = Duration::from_millis(DUR_SHEET_MS);
/// Reduced-motion fade duration.
pub const DUR_REDUCED: Duration = Duration::from_millis(DUR_REDUCED_MS);
/// Typical spring sample duration.
pub const DUR_SPRING: Duration = Duration::from_millis(DUR_SPRING_MS);

/// Menu enter travel in design pixels (4px rise).
pub const MENU_TRAVEL: f32 = 4.0;
/// Dialog enter travel in design pixels (8px rise).
pub const DIALOG_TRAVEL: f32 = 8.0;
/// Menu initial scale (0.97 → 1).
pub const MENU_SCALE_FROM: f32 = 0.97;
/// Dialog initial scale (0.98 → 1).
pub const DIALOG_SCALE_FROM: f32 = 0.98;
/// Press scale from the Tauri design system (0.97). Divs cannot scale in GPUI
/// 0.3; [`press_feedback`] uses opacity instead and SVG callers can pass this
/// to [`press_scale_transformation`].
pub const PRESS_SCALE: f32 = 0.97;
/// Press opacity used by [`press_feedback`].
pub const PRESS_OPACITY: f32 = 0.86;

const BEZIER_EPSILON: f32 = 1e-5;

fn non_zero_ms(duration_ms: u64) -> Duration {
    Duration::from_millis(duration_ms.max(1))
}

// ---------------------------------------------------------------------------
// Easing curves
// ---------------------------------------------------------------------------

fn bezier_axis(t: f32, p1: f32, p2: f32) -> f32 {
    let mt = 1.0 - t;
    3.0 * mt * mt * t * p1 + 3.0 * mt * t * t * p2 + t * t * t
}

fn bezier_axis_derivative(t: f32, p1: f32, p2: f32) -> f32 {
    let mt = 1.0 - t;
    3.0 * mt * mt * p1 + 6.0 * mt * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
}

/// Evaluate a CSS-style `cubic-bezier(x1, y1, x2, y2)` at normalized `x`.
///
/// The x coordinate is solved with Newton–Raphson and falls back to bisection
/// when the derivative is flat, so the standard curve's steep ending stays
/// accurate without external dependencies.
pub fn cubic_bezier_eval(x: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }

    let mut t = x;
    for _ in 0..8 {
        let error = bezier_axis(t, x1, x2) - x;
        if error.abs() < BEZIER_EPSILON {
            return bezier_axis(t, y1, y2);
        }
        let derivative = bezier_axis_derivative(t, x1, x2);
        if derivative.abs() < 1e-6 {
            break;
        }
        t = (t - error / derivative).clamp(0.0, 1.0);
    }

    // Robust fallback: x(t) is monotonic for valid CSS control points.
    let mut lo = 0.0;
    let mut hi = 1.0;
    for _ in 0..32 {
        let mid = 0.5 * (lo + hi);
        let error = bezier_axis(mid, x1, x2) - x;
        if error.abs() < BEZIER_EPSILON {
            t = mid;
            break;
        }
        if error < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
        t = mid;
    }
    bezier_axis(t, y1, y2)
}

/// Build a reusable CSS `cubic-bezier(x1, y1, x2, y2)` easing function.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 {
    move |delta| cubic_bezier_eval(delta, x1, y1, x2, y2)
}

/// The NeoTV standard curve: `cubic-bezier(.32,.72,0,1)`.
pub fn ease_standard(delta: f32) -> f32 {
    cubic_bezier_eval(delta, 0.32, 0.72, 0.0, 1.0)
}

/// Cubic ease-out, matching the existing `ui::ease_out` helper.
pub fn ease_out(delta: f32) -> f32 {
    let delta = delta.clamp(0.0, 1.0);
    1.0 - (1.0 - delta).powi(3)
}

/// Tauri home/hero curve: `cubic-bezier(.16,1,.3,1)` (expo-like ease-out).
pub fn ease_out_css(delta: f32) -> f32 {
    cubic_bezier_eval(delta, 0.16, 1.0, 0.3, 1.0)
}

/// Cubic ease-in.
pub fn ease_in(delta: f32) -> f32 {
    let delta = delta.clamp(0.0, 1.0);
    delta * delta * delta
}

/// Soft CSS `ease` curve: `cubic-bezier(.25,.1,.25,1)`.
pub fn ease_soft(delta: f32) -> f32 {
    cubic_bezier_eval(delta, 0.25, 0.1, 0.25, 1.0)
}

/// Breathing curve shared by skeletons and loading placeholders.
///
/// Returns a value in `[0.55, 1.0]`, low at both ends and peaking mid-cycle.
pub fn pulse_curve(delta: f32) -> f32 {
    let wave = (delta * std::f32::consts::TAU).cos();
    0.55 + 0.45 * (0.5 - 0.5 * wave)
}

/// Angle in degrees for a full 360° shimmer sweep. Periodic in `phase` so a
/// repeating animation loops without a visible jump.
pub fn shimmer_angle(phase: f32) -> f32 {
    90.0 + phase.rem_euclid(1.0) * 360.0
}

// ---------------------------------------------------------------------------
// Motion frames (pure math)
// ---------------------------------------------------------------------------

/// The visual values of an entrance at a given progress point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MotionFrame {
    /// Opacity multiplier, 0..1.
    pub opacity: f32,
    /// Distance in pixels from the final position (positive means offset down
    /// or to the right, depending on the caller's placement).
    pub travel: f32,
    /// Scale factor. GPUI 0.3 `Div`s cannot render transforms; SVG elements
    /// can consume this through [`Transformation`].
    pub scale: f32,
}

/// Dialog card entrance: fade + 8px rise + 0.98 → 1 scale over 320ms.
pub fn dialog_enter_frame(progress: f32) -> MotionFrame {
    let eased = ease_standard(progress);
    MotionFrame {
        opacity: eased,
        travel: (1.0 - eased) * DIALOG_TRAVEL,
        scale: DIALOG_SCALE_FROM + (1.0 - DIALOG_SCALE_FROM) * eased,
    }
}

/// Scrim fade: opacity only over 280ms on the standard curve.
pub fn scrim_enter_frame(progress: f32) -> MotionFrame {
    let eased = ease_standard(progress);
    MotionFrame {
        opacity: eased,
        travel: 0.0,
        scale: 1.0,
    }
}

/// Menu entrance: 4px rise + 0.97 → 1 scale over 90ms.
pub fn menu_enter_frame(progress: f32) -> MotionFrame {
    let eased = ease_standard(progress);
    MotionFrame {
        opacity: eased,
        travel: (1.0 - eased) * MENU_TRAVEL,
        scale: MENU_SCALE_FROM + (1.0 - MENU_SCALE_FROM) * eased,
    }
}

/// Menu exit: fade only over 140ms.
pub fn menu_exit_frame(progress: f32) -> MotionFrame {
    let eased = ease_standard(progress);
    MotionFrame {
        opacity: (1.0 - eased).clamp(0.0, 1.0),
        travel: 0.0,
        scale: 1.0,
    }
}

/// Bottom-sheet entrance: travel `distance` pixels up into place.
pub fn sheet_enter_frame(progress: f32, distance: f32) -> MotionFrame {
    let eased = ease_standard(progress);
    MotionFrame {
        opacity: eased,
        travel: (1.0 - eased) * distance,
        scale: 1.0,
    }
}

// ---------------------------------------------------------------------------
// Element animation helpers
// ---------------------------------------------------------------------------

/// General tween applied directly to `el`.
pub fn tween_element<E>(
    id: impl Into<ElementId>,
    el: E,
    duration_ms: u64,
    easing: impl Fn(f32) -> f32 + 'static,
    animator: impl Fn(E, f32) -> E + 'static,
) -> gpui::AnimationElement<E>
where
    E: IntoElement + 'static,
{
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(easing),
        animator,
    )
}

/// Directional tween: remount with a fresh id when `open` flips; animates
/// `0→1` when opening and `1→0` when closing using the same easing.
pub fn tween_direction<E>(
    id: impl Into<ElementId>,
    el: E,
    open: bool,
    duration_ms: u64,
    easing: impl Fn(f32) -> f32 + 'static,
    animator: impl Fn(E, f32) -> E + 'static,
) -> gpui::AnimationElement<E>
where
    E: IntoElement + 'static,
{
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(easing),
        move |el, delta| {
            let t = if open { delta } else { 1.0 - delta };
            animator(el, t)
        },
    )
}

/// Method-style access to the general tween helpers, preserving GPUI's
/// `ParentElement` chaining on the returned [`gpui::AnimationElement`].
pub trait TweenExt: IntoElement + Sized + 'static {
    /// Animate `self` with a duration/easing pair.
    fn tween_property(
        self,
        id: impl Into<ElementId>,
        duration_ms: u64,
        easing: impl Fn(f32) -> f32 + 'static,
        animator: impl Fn(Self, f32) -> Self + 'static,
    ) -> gpui::AnimationElement<Self> {
        tween_element(id, self, duration_ms, easing, animator)
    }

    /// Directional tween driven by an `open` boolean (use a fresh id when the
    /// boolean flips so GPUI restarts the animation from the opposite end).
    fn tween_direction(
        self,
        id: impl Into<ElementId>,
        open: bool,
        duration_ms: u64,
        easing: impl Fn(f32) -> f32 + 'static,
        animator: impl Fn(Self, f32) -> Self + 'static,
    ) -> gpui::AnimationElement<Self> {
        tween_direction(id, self, open, duration_ms, easing, animator)
    }
}

impl<E: IntoElement + 'static> TweenExt for E {}

/// Looping tween for ambient/continuous effects. `max_fps` caps redraws so
/// slow ambient loops do not repaint at full display refresh rate.
/// Looping tween applied to an element.
pub fn loop_tween_element<E>(
    id: impl Into<ElementId>,
    el: E,
    duration_ms: u64,
    max_fps: f32,
    easing: impl Fn(f32) -> f32 + 'static,
    animator: impl Fn(E, f32) -> E + 'static,
) -> gpui::AnimationElement<E>
where
    E: IntoElement + 'static,
{
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms))
            .repeat()
            .with_easing(easing)
            .with_max_fps(max_fps),
        animator,
    )
}

/// Fade an element in on mount using the standard curve.
pub fn fade_in(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(ease_standard),
        |el, delta| el.opacity(delta.clamp(0.0, 1.0)),
    )
}

/// Fade an element out over its lifetime. Mount this when an exit begins; the
/// element stays at opacity 0 once the oneshot finishes.
pub fn fade_out(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(ease_standard),
        |el, delta| el.opacity((1.0 - delta).clamp(0.0, 1.0)),
    )
}

/// Fade and rise an element by `offset` pixels on mount.
pub fn rise_in(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
    offset: f32,
) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(ease_standard),
        move |el, delta| {
            el.opacity(delta.clamp(0.0, 1.0))
                .top(px((1.0 - delta) * offset))
        },
    )
}

/// Like [`rise_in`], but the animation can be toggled without changing the
/// rendered element type or id. This keeps the child tree stable (no remount
/// and no lost scroll/focus state) when `enabled` flips. When disabled the
/// element is rendered at rest immediately.
pub fn rise_in_opt(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
    offset: f32,
    enabled: bool,
) -> impl IntoElement {
    let duration = if enabled {
        non_zero_ms(duration_ms)
    } else {
        Duration::from_millis(1)
    };
    el.with_animation(id, Animation::new(duration), move |el, delta| {
        if enabled {
            let eased = ease_standard(delta);
            el.opacity(eased.clamp(0.0, 1.0))
                .top(px((1.0 - eased) * offset))
        } else {
            el.opacity(1.0)
        }
    })
}

/// Fade and drift out on exit (dialogs, sheets, popovers). Keeps the element
/// mounted for the duration of the animation before the owner removes it.
pub fn rise_out(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
    offset: f32,
) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(ease_standard),
        move |el, delta| {
            let eased = ease_standard(delta);
            el.opacity((1.0 - eased).clamp(0.0, 1.0))
                .top(px(eased * offset))
        },
    )
}

/// Dialog exit: 170ms fade plus a small 6px settle, matching the Tauri
/// close-before-unmount timing.
pub fn dialog_exit(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
) -> impl IntoElement {
    rise_out(id, el, 170, 6.0)
}

/// Sheet exit for bottom/trailing sheets.
pub fn sheet_exit(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
) -> impl IntoElement {
    rise_out(id, el, 180, 10.0)
}

/// Toast entrance: a real-time spring settling from `0` to `1`, mapping the
/// spring position to opacity and a short upward travel.
pub fn toast_enter(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    distance: f32,
) -> impl IntoElement {
    animate_spring(
        id,
        el,
        SPRING_SNAPPY,
        Some(0.0),
        1.0,
        move |el, position| {
            let p = position.clamp(0.0, 1.0);
            el.opacity(p).top(px((1.0 - p) * distance))
        },
    )
}

/// Toast exit: quick fade and downward drift while the stack collapses.
pub fn toast_exit(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    distance: f32,
) -> impl IntoElement {
    rise_out(id, el, 170, distance)
}

/// Dialog card entrance: 320ms fade + 8px rise on the standard curve.
///
/// GPUI 0.3 `Div`s have no scale transform; the 0.98 → 1 scale is encoded in
/// [`dialog_enter_frame`] for SVG/other consumers.
pub fn dialog_enter(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
) -> impl IntoElement {
    el.with_animation(id, Animation::new(DUR_DIALOG), move |el, delta| {
        let frame = dialog_enter_frame(delta);
        el.opacity(frame.opacity.clamp(0.0, 1.0))
            .top(px(frame.travel))
    })
}

/// Scrim fade over 280ms (both directions; use this on mount for enter and
/// [`fade_out`] with `DUR_SCRIM_MS` for exit).
pub fn scrim_fade_in(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
) -> impl IntoElement {
    el.with_animation(id, Animation::new(DUR_SCRIM), move |el, delta| {
        el.opacity(scrim_enter_frame(delta).opacity.clamp(0.0, 1.0))
    })
}

/// Exit fade matching [`scrim_fade_in`].
pub fn scrim_fade_out(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
) -> impl IntoElement {
    fade_out(id, el, DUR_SCRIM_MS)
}

/// Menu entrance: 90ms fade + 4px rise on the standard curve. The 0.97 → 1
/// scale is present in [`menu_enter_frame`]; `Div` cannot scale in GPUI 0.3.
pub fn menu_enter(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
) -> impl IntoElement {
    el.with_animation(id, Animation::new(DUR_1), move |el, delta| {
        let frame = menu_enter_frame(delta);
        el.opacity(frame.opacity.clamp(0.0, 1.0))
            .top(px(frame.travel))
    })
}

/// Menu exit: 140ms fade on the standard curve.
pub fn menu_exit(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
) -> impl IntoElement {
    el.with_animation(id, Animation::new(DUR_2), move |el, delta| {
        el.opacity(menu_exit_frame(delta).opacity.clamp(0.0, 1.0))
    })
}

/// Slide a sheet up by `distance` pixels in 420ms on the standard curve.
pub fn slide_sheet(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    distance: f32,
) -> impl IntoElement {
    el.with_animation(id, Animation::new(DUR_SHEET), move |el, delta| {
        let frame = sheet_enter_frame(delta, distance);
        el.opacity(frame.opacity.clamp(0.0, 1.0))
            .top(px(frame.travel))
    })
}

/// Generic slide-in helper: fades in while travelling from `(dx, dy)` to rest.
pub fn slide_in(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
    dx: f32,
    dy: f32,
) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(ease_standard),
        move |el, delta| {
            el.opacity(delta.clamp(0.0, 1.0))
                .left(px((1.0 - delta) * dx))
                .top(px((1.0 - delta) * dy))
        },
    )
}

/// Continuously pulse opacity for skeletons and loading placeholders.
pub fn pulse(
    id: impl Into<ElementId>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms))
            .repeat()
            .with_easing(pulse_curve),
        |el, delta| el.opacity(delta.clamp(0.0, 1.0)),
    )
}

/// Fill for a shimmering skeleton surface at `phase` (0..1). The sheen rotates
/// seamlessly over one period, so pairing this with a repeating animation on a
/// placeholder produces a live shimmer without extra layers.
pub fn shimmer_fill(theme: &Theme, phase: f32) -> Background {
    let mut base = theme.fill;
    base.a = (base.a * 1.15).clamp(0.0, 1.0);
    let mut bright = theme.glass_highlight;
    bright.a = (bright.a * 2.4).clamp(0.0, 0.55);
    linear_gradient(
        shimmer_angle(phase),
        linear_color_stop(base, 0.0),
        linear_color_stop(bright, 1.0),
    )
}

/// Animate a placeholder's fill through a repeating shimmer sweep.
///
/// This replaces the element's background each frame, so use it on skeleton
/// blocks rather than on cards with their own backgrounds.
pub fn shimmer(
    theme: &Theme,
    id: impl Into<SharedString>,
    el: impl Styled + IntoElement + 'static,
    duration_ms: u64,
) -> impl IntoElement {
    let theme = theme.clone();
    let id = ElementId::Name(id.into());
    el.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).repeat(),
        move |el, delta| el.bg(shimmer_fill(&theme, delta)),
    )
}

/// Scale-and-fade helper for `Svg` elements (the only GPUI 0.3 element with a
/// render transform). For a menu icon use `from_scale = MENU_SCALE_FROM`; for
/// a dialog icon use `DIALOG_SCALE_FROM`.
pub fn scale_or_fade_svg(
    id: impl Into<ElementId>,
    svg: Svg,
    duration_ms: u64,
    from_scale: f32,
) -> impl IntoElement {
    svg.with_animation(
        id,
        Animation::new(non_zero_ms(duration_ms)).with_easing(ease_standard),
        move |svg, delta| {
            let delta = delta.clamp(0.0, 1.0);
            let scale = from_scale + (1.0 - from_scale) * delta;
            svg.with_transformation(Transformation::scale(size(scale, scale)).with_alpha(delta))
        },
    )
}

/// Continuously rotate an SVG icon (for spinners and refresh indicators).
pub fn spin_svg(id: impl Into<ElementId>, svg: Svg, period_ms: u64) -> impl IntoElement {
    svg.with_animation(
        id,
        Animation::new(non_zero_ms(period_ms)).repeat(),
        |this, delta| this.with_transformation(Transformation::rotate(percentage(delta))),
    )
}

/// A static `Transformation` for a pressed SVG icon (`0.97` when pressed).
pub fn press_scale_transformation(pressed: bool) -> Transformation {
    let scale = if pressed { PRESS_SCALE } else { 1.0 };
    Transformation::scale(size(scale, scale))
}

/// Add the design system's press feedback to an interactive element. GPUI
/// `Div`s cannot scale, so this uses the existing 0.86 opacity dim instead of
/// the Tauri 0.97 scale.
pub fn press_feedback<E>(el: E) -> impl IntoElement
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    el.motion_press(|style| style.opacity(PRESS_OPACITY))
}

// ---------------------------------------------------------------------------
// Animated hover / press transitions
// ---------------------------------------------------------------------------

thread_local! {
    static HOVER_STATES: RefCell<HashMap<ElementId, Rc<StdCell<bool>>>> =
        RefCell::new(HashMap::new());
}

fn hover_cell(id: &ElementId) -> Rc<StdCell<bool>> {
    HOVER_STATES.with(|states| {
        states
            .borrow_mut()
            .entry(id.clone())
            .or_insert_with(|| Rc::new(StdCell::new(false)))
            .clone()
    })
}

/// Animate any style change driven by pointer hover.
///
/// GPUI's built-in `.hover(|style| ...)` swaps styles instantly; this helper
/// keeps a per-id hover flag outside the element tree, refreshes the view on
/// enter/leave and retargets a spring so every hover transition eases in and
/// out (and reverses from its current velocity when the pointer leaves
/// mid-animation). `animator` receives `0.0` at rest and `1.0` fully hovered.
///
/// `id` must be stable and unique for this control; use the same id across
/// renders. List items should include their index/key.
pub fn hover_animate<E>(
    id: impl Into<ElementId>,
    el: E,
    config: SpringConfig,
    animator: impl Fn(Stateful<E>, f32) -> Stateful<E> + 'static,
) -> impl IntoElement
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    let key = id.into();
    let cell = hover_cell(&key);
    let hovered = cell.get();
    let listener = cell.clone();
    let hit_id = ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("hover-hit"));
    let interactive = el.id(hit_id).on_hover(move |is_hovered, window, _| {
        if listener.get() != *is_hovered {
            listener.set(*is_hovered);
            window.refresh();
        }
    });
    let target = if hovered { 1.0 } else { 0.0 };
    interactive.with_spring(
        key,
        SpringAnimation::new(config).to(target).with_epsilon(0.002),
        animator,
    )
}

/// Animated hover using the snappy spring preset.
pub fn hover_animate_default<E>(
    id: impl Into<ElementId>,
    el: E,
    animator: impl Fn(Stateful<E>, f32) -> Stateful<E> + 'static,
) -> impl IntoElement
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    hover_animate(id, el, SPRING_SNAPPY, animator)
}

/// Animate a background-color hover transition.
pub fn hover_bg<E>(id: impl Into<ElementId>, el: E, base: Hsla, hover: Hsla) -> impl IntoElement
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    hover_animate_default(id, el, move |el, t| el.bg(blend_hsla(base, hover, t)))
}

/// Animate a text-color hover transition.
pub fn hover_text<E>(id: impl Into<ElementId>, el: E, base: Hsla, hover: Hsla) -> impl IntoElement
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    hover_animate_default(id, el, move |el, t| {
        el.text_color(blend_hsla(base, hover, t))
    })
}

/// Animate a combined background + text-color hover transition.
pub fn hover_bg_text<E>(
    id: impl Into<ElementId>,
    el: E,
    base_bg: Hsla,
    hover_bg: Hsla,
    base_text: Hsla,
    hover_text: Hsla,
) -> impl IntoElement
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    hover_animate_default(id, el, move |el, t| {
        el.bg(blend_hsla(base_bg, hover_bg, t))
            .text_color(blend_hsla(base_text, hover_text, t))
    })
}

/// Animate an opacity hover transition.
pub fn hover_opacity<E>(id: impl Into<ElementId>, el: E, base: f32, hover: f32) -> impl IntoElement
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    hover_animate_default(id, el, move |el, t| el.opacity(base + (hover - base) * t))
}

fn hover_group_state_key(group: &SharedString) -> ElementId {
    ElementId::Name(SharedString::from(format!("hover-group:{group}")))
}

/// Register hover state on a group container. Pair with
/// [`group_hover_animate`] on descendants or [`MotionGroupHoverExt`] on
/// interactive children that should react to the parent's hover state.
///
/// Apply this at the end of the parent's builder chain, after its own
/// `.on_click` / `.child` calls.
pub fn hover_group_bind<E>(group: impl Into<SharedString>, el: E) -> impl IntoElement
where
    E: Element + InteractiveElement + 'static,
{
    let group = group.into();
    let key = hover_group_state_key(&group);
    let cell = hover_cell(&key);
    let listener = cell.clone();
    let hit_id = ElementId::Name(SharedString::from(format!("hover-group-hit:{group}")));
    el.id(hit_id).on_hover(move |is_hovered, window, _| {
        if listener.get() != *is_hovered {
            listener.set(*is_hovered);
            window.refresh();
        }
    })
}

/// Animate any styled element in response to a parent group's hover state.
///
/// Unlike [`MotionElement`] this works for non-interactive elements such as
/// SVG glyphs. Provide a stable `id` unique within the group.
pub fn group_hover_animate<E>(
    id: impl Into<ElementId>,
    group: impl Into<SharedString>,
    el: E,
    config: SpringConfig,
    animator: impl FnOnce(E, f32) -> E + 'static,
) -> impl IntoElement
where
    E: Styled + IntoElement + 'static,
{
    let group = group.into();
    let key = hover_group_state_key(&group);
    let target = if hover_cell(&key).get() { 1.0 } else { 0.0 };
    el.with_spring(
        id,
        SpringAnimation::new(config).to(target).with_epsilon(0.002),
        move |el, t| animator(el, t.clamp(0.0, 1.0)),
    )
}

/// Drop-in animated replacement for GPUI's instantaneous `.hover(...)` and
/// `.active(...)` styling.
///
/// GPUI swaps hover/active styles in a single frame and `Div` has no CSS
/// transitions. `motion_hover` / `motion_press` capture the style delta once,
/// keep a persistent trigger flag keyed by element id, and drive the delta
/// with a retargetable spring. Both methods can be chained in any order and
/// continue to allow `.on_click`, `.child`, `.active`, etc. because the
/// wrapper implements the same styling / interactivity / parenting traits.
///
/// Every property present in the trigger delta is interpolated from the
/// element's current style: solid backgrounds, text color, border color,
/// opacity, box shadows and positioned offsets. The trigger key defaults to
/// the call site (via `#[track_caller]`); for elements rendered in a loop use
/// [`MotionHoverExt::motion_hover_with_id`] /
/// [`MotionPressExt::motion_press_with_id`] with a per-item key.
fn motion_trigger_key(
    existing: Option<ElementId>,
    location: &'static std::panic::Location<'static>,
    role: &'static str,
) -> ElementId {
    let base = existing.unwrap_or_else(|| ElementId::CodeLocation(*location));
    ElementId::NamedChild(Arc::new(base), SharedString::from(format!("motion-{role}")))
}

pub trait MotionHoverExt: Sized {
    /// Animate a `.hover(...)` style delta with a spring.
    #[track_caller]
    fn motion_hover(self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> MotionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static,
    {
        let location = std::panic::Location::caller();
        let mut this = self;
        let key = motion_trigger_key(this.interactivity().element_id.clone(), location, "hover");
        this.motion_hover_with_id(key, f)
    }

    /// Animate a hover delta with an explicit stable key (for list items).
    fn motion_hover_with_id(
        self,
        id: impl Into<ElementId>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> MotionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static;
}

impl<E> MotionHoverExt for E
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn motion_hover_with_id(
        self,
        id: impl Into<ElementId>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> MotionElement<E> {
        let key: ElementId = id.into();
        let mut element = MotionElement::new(self, key.clone());
        element.set_hover(key, f);
        element
    }
}

/// Animate an interactive child's style in response to a parent group's hover
/// state (registered with [`hover_group_bind`]).
pub trait MotionGroupHoverExt: Sized {
    /// Animate a group-hover style delta with a spring.
    #[track_caller]
    fn motion_group_hover(
        self,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> MotionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static,
    {
        let location = std::panic::Location::caller();
        let mut this = self;
        let key = motion_trigger_key(
            this.interactivity().element_id.clone(),
            location,
            "group-hover",
        );
        this.motion_group_hover_with_id(key, group, f)
    }

    /// Animate a group-hover delta with an explicit stable key.
    fn motion_group_hover_with_id(
        self,
        id: impl Into<ElementId>,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> MotionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static;
}

impl<E> MotionGroupHoverExt for E
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn motion_group_hover_with_id(
        self,
        id: impl Into<ElementId>,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> MotionElement<E> {
        let mut element = MotionElement::new(self, id.into());
        element.group_hover = Some(f(StyleRefinement::default()));
        element.group_key = Some(hover_group_state_key(&group.into()));
        element
    }
}

/// Animate a `.active(...)` press state delta with a spring.
pub trait MotionPressExt: Sized {
    /// Animate a press delta with a spring.
    #[track_caller]
    fn motion_press(self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> MotionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static,
    {
        let location = std::panic::Location::caller();
        let mut this = self;
        let key = motion_trigger_key(this.interactivity().element_id.clone(), location, "press");
        this.motion_press_with_id(key, f)
    }

    /// Animate a press delta with an explicit stable key (for list items).
    fn motion_press_with_id(
        self,
        id: impl Into<ElementId>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> MotionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static;
}

impl<E> MotionPressExt for E
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn motion_press_with_id(
        self,
        id: impl Into<ElementId>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> MotionElement<E> {
        let key: ElementId = id.into();
        let mut element = MotionElement::new(self, key.clone());
        element.set_press(key, f);
        element
    }
}

/// Element wrapper that interpolates hover / press style deltas with a
/// retargetable spring while preserving the inner element's interactivity.
pub struct MotionElement<E> {
    inner: Option<Stateful<E>>,
    group_hover: Option<StyleRefinement>,
    group_key: Option<ElementId>,
    hover: Option<StyleRefinement>,
    hover_key: Option<ElementId>,
    /// Shared with the single hover listener so `bind_hover_group` and
    /// `.motion_hover(...)` can be layered in any order without adding a
    /// second GPUI `on_hover` callback (which panics).
    hover_cell: Rc<RefCell<Option<Rc<StdCell<bool>>>>>,
    hover_groups: Rc<RefCell<Vec<ElementId>>>,
    hover_listener_attached: bool,
    press: Option<StyleRefinement>,
    press_key: Option<ElementId>,
    base_key: ElementId,
    outer_id: ElementId,
    spring_id: ElementId,
    config: SpringConfig,
}

impl<E> MotionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn new(el: E, key: ElementId) -> Self {
        let hit_id = ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("hit"));
        let inner = el.id(hit_id);
        let outer_id = ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("motion"));
        let spring_id =
            ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("motion-spring"));
        Self {
            inner: Some(inner),
            group_hover: None,
            group_key: None,
            hover: None,
            hover_key: None,
            hover_cell: Rc::new(RefCell::new(None)),
            hover_groups: Rc::new(RefCell::new(Vec::new())),
            hover_listener_attached: false,
            press: None,
            press_key: None,
            base_key: key,
            outer_id,
            spring_id,
            config: SPRING_SNAPPY,
        }
    }

    fn hover_state_key(&self, key: &ElementId) -> ElementId {
        ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("hover-state"))
    }

    fn press_state_key(&self, key: &ElementId) -> ElementId {
        ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("press-state"))
    }

    fn attach_hover_listener(&mut self) {
        if self.hover_listener_attached
            || (self.hover_cell.borrow().is_none() && self.hover_groups.borrow().is_empty())
        {
            return;
        }
        self.hover_listener_attached = true;
        let own_cell = self.hover_cell.clone();
        let groups = self.hover_groups.clone();
        if let Some(inner) = self.inner.take() {
            self.inner = Some(inner.on_hover(move |is_hovered, window, _| {
                let mut changed = false;
                if let Some(cell) = own_cell.borrow().as_ref()
                    && cell.get() != *is_hovered
                {
                    cell.set(*is_hovered);
                    changed = true;
                }
                for key in groups.borrow().iter() {
                    let cell = hover_cell(key);
                    if cell.get() != *is_hovered {
                        cell.set(*is_hovered);
                        changed = true;
                    }
                }
                if changed {
                    window.refresh();
                }
            }));
        }
    }

    fn attach_press_listener(&mut self) {
        let Some(key) = self.press_key.clone() else {
            return;
        };
        let state_key = self.press_state_key(&key);
        let cell = hover_cell(&state_key);
        let down = cell.clone();
        let up = cell.clone();
        let up_out = cell;
        if let Some(inner) = self.inner.take() {
            self.inner = Some(
                inner
                    .on_mouse_down(MouseButton::Left, move |_, window, _| {
                        if !down.get() {
                            down.set(true);
                            window.refresh();
                        }
                    })
                    .on_mouse_up(MouseButton::Left, move |_, window, _| {
                        if up.get() {
                            up.set(false);
                            window.refresh();
                        }
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_, window, _| {
                        if up_out.get() {
                            up_out.set(false);
                            window.refresh();
                        }
                    }),
            );
        }
    }

    /// Add an animated hover delta to an existing motion wrapper.
    #[track_caller]
    pub fn motion_hover(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        let key = ElementId::NamedChild(
            Arc::new(self.base_key.clone()),
            SharedString::from("hover-state"),
        );
        self.set_hover(key, f);
        self
    }

    /// Add a keyed animated hover delta to an existing motion wrapper.
    pub fn motion_hover_with_id(
        mut self,
        id: impl Into<ElementId>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        self.set_hover(id.into(), f);
        self
    }

    fn set_hover(&mut self, key: ElementId, f: impl FnOnce(StyleRefinement) -> StyleRefinement) {
        self.hover = Some(f(StyleRefinement::default()));
        let state_key = self.hover_state_key(&key);
        *self.hover_cell.borrow_mut() = Some(hover_cell(&state_key));
        self.hover_key = Some(key);
        self.attach_hover_listener();
    }

    /// Register this element as the hover source for `group` (the equivalent
    /// of [`hover_group_bind`]) without adding a second `.on_hover` listener.
    /// Use this instead of [`hover_group_bind`] when the element already has
    /// `motion_hover` / `motion_press` / `motion_state` applied.
    pub fn bind_hover_group(mut self, group: impl Into<SharedString>) -> Self {
        let group: SharedString = group.into();
        let key = hover_group_state_key(&group);
        self.hover_groups.borrow_mut().push(key);
        self.attach_hover_listener();
        self
    }

    /// Add an animated press delta to an existing motion wrapper.
    #[track_caller]
    pub fn motion_press(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        let key = ElementId::NamedChild(
            Arc::new(self.base_key.clone()),
            SharedString::from("press-state"),
        );
        self.set_press(key, f);
        self
    }

    /// Add a keyed animated press delta to an existing motion wrapper.
    pub fn motion_press_with_id(
        mut self,
        id: impl Into<ElementId>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        self.set_press(id.into(), f);
        self
    }

    fn set_press(&mut self, key: ElementId, f: impl FnOnce(StyleRefinement) -> StyleRefinement) {
        self.press = Some(f(StyleRefinement::default()));
        self.press_key = Some(key);
        self.attach_press_listener();
    }

    /// Add an animated group-hover delta to an existing motion wrapper.
    #[track_caller]
    pub fn motion_group_hover(
        mut self,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        let key = ElementId::NamedChild(
            Arc::new(self.base_key.clone()),
            SharedString::from("group-hover-state"),
        );
        self.set_group_hover(key, group, f);
        self
    }

    /// Add a keyed animated group-hover delta to an existing motion wrapper.
    pub fn motion_group_hover_with_id(
        mut self,
        id: impl Into<ElementId>,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        self.set_group_hover(id.into(), group, f);
        self
    }

    fn set_group_hover(
        &mut self,
        _key: ElementId,
        group: impl Into<SharedString>,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) {
        self.group_hover = Some(f(StyleRefinement::default()));
        self.group_key = Some(hover_group_state_key(&group.into()));
    }

    /// Keep the inner element's identity in sync if the wrapper is reused.
    fn refresh_ids(&mut self) {
        let _ = &self.base_key;
    }
}

impl<E> Styled for MotionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner
            .as_mut()
            .expect("motion element consumed")
            .style()
    }
}

impl<E> InteractiveElement for MotionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner
            .as_mut()
            .expect("motion element consumed")
            .interactivity()
    }
}

impl<E> StatefulInteractiveElement for MotionElement<E> where
    E: Element + Styled + InteractiveElement + ParentElement + 'static
{
}

impl<E> ParentElement for MotionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner
            .as_mut()
            .expect("motion element consumed")
            .extend(elements)
    }
}

impl<E> Element for MotionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.outer_id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.refresh_ids();
        let inner = self.inner.take().expect("motion element consumed");
        let group_hover = self.group_hover.clone();
        let hover = self.hover.clone();
        let press = self.press.clone();
        let group_active = self
            .group_key
            .as_ref()
            .is_some_and(|key| hover_cell(key).get());
        let hovered = self
            .hover_key
            .as_ref()
            .is_some_and(|key| hover_cell(&self.hover_state_key(key)).get());
        let pressed = self
            .press_key
            .as_ref()
            .is_some_and(|key| hover_cell(&self.press_state_key(key)).get());
        let has_group = group_hover.is_some();
        let has_hover = hover.is_some();
        let has_press = press.is_some();
        // Triggers are ordered outer-to-inner: group hover, own hover, press.
        // Each active trigger advances the single spring by one phase so the
        // deltas compose without multiple nested springs.
        let group_slot = has_group.then_some(0_usize);
        let hover_slot = has_hover.then_some(usize::from(has_group));
        let press_slot = has_press.then_some(usize::from(has_group) + usize::from(has_hover));
        let target = f32::from(group_active) + f32::from(hovered) + f32::from(pressed);
        let spring_id = self.spring_id.clone();
        let config = self.config;
        let animated = inner.with_spring(
            spring_id,
            SpringAnimation::new(config).to(target).with_epsilon(0.002),
            move |mut el, t| {
                if let (Some(delta), Some(slot)) = (&group_hover, group_slot) {
                    apply_style_delta(el.style(), delta, t - slot as f32);
                }
                if let (Some(delta), Some(slot)) = (&hover, hover_slot) {
                    apply_style_delta(el.style(), delta, t - slot as f32);
                }
                if let (Some(delta), Some(slot)) = (&press, press_slot) {
                    apply_style_delta(el.style(), delta, t - slot as f32);
                }
                el
            },
        );
        let mut element = animated.into_any_element();
        let layout = element.request_layout(window, cx);
        (layout, element)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        element.prepaint(window, cx);
        let _ = (global_id, bounds);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        request_layout.paint(window, cx);
    }
}

/// Animate a boolean-driven style change (selected / checked / pinned tabs)
/// with a retargetable spring.
///
/// Style the element with its resting appearance, then pass the active-style
/// delta. Re-rendering with a new `active` value animates from the current
/// spring position instead of snapping.
pub trait MotionStateExt: Sized {
    /// Animate a state style delta with a spring.
    #[track_caller]
    fn motion_state(
        self,
        active: bool,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> StateTransitionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static,
    {
        let location = std::panic::Location::caller();
        let mut this = self;
        let key = motion_trigger_key(this.interactivity().element_id.clone(), location, "state");
        this.motion_state_with_id(key, active, f)
    }

    /// Animate a state style delta with an explicit stable key.
    fn motion_state_with_id(
        self,
        id: impl Into<ElementId>,
        active: bool,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> StateTransitionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static;
}

impl<E> MotionStateExt for E
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn motion_state_with_id(
        self,
        id: impl Into<ElementId>,
        active: bool,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> StateTransitionElement<E> {
        StateTransitionElement::new(self, id.into(), active, f(StyleRefinement::default()))
    }
}

/// Animate a style change driven by keyboard focus (`focus(...)` replacement).
pub trait MotionFocusExt: Sized {
    /// Animate a focus style delta whenever `focus_handle` gains or loses focus.
    #[track_caller]
    fn motion_focus(
        self,
        focus_handle: FocusHandle,
        f: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> StateTransitionElement<Self>
    where
        Self: Element + Styled + InteractiveElement + ParentElement + 'static,
    {
        let location = std::panic::Location::caller();
        let mut this = self;
        let key = motion_trigger_key(this.interactivity().element_id.clone(), location, "focus");
        let mut element =
            StateTransitionElement::new(this, key, false, f(StyleRefinement::default()));
        element.focus = Some(focus_handle);
        element
    }
}

impl<E> MotionFocusExt for E where E: Element + Styled + InteractiveElement + ParentElement + 'static
{}

/// Element wrapper driving an active-state style delta with a spring.
pub struct StateTransitionElement<E> {
    inner: Option<Stateful<E>>,
    delta: StyleRefinement,
    active: bool,
    focus: Option<FocusHandle>,
    outer_id: ElementId,
    spring_id: ElementId,
    config: SpringConfig,
}

impl<E> StateTransitionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn new(el: E, key: ElementId, active: bool, delta: StyleRefinement) -> Self {
        let hit_id = ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("hit"));
        let outer_id =
            ElementId::NamedChild(Arc::new(key.clone()), SharedString::from("state-motion"));
        let spring_id =
            ElementId::NamedChild(Arc::new(key), SharedString::from("state-motion-spring"));
        Self {
            inner: Some(el.id(hit_id)),
            delta,
            active,
            focus: None,
            outer_id,
            spring_id,
            config: SPRING_SNAPPY,
        }
    }
}

impl<E> Styled for StateTransitionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.as_mut().expect("state motion consumed").style()
    }
}

impl<E> InteractiveElement for StateTransitionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner
            .as_mut()
            .expect("state motion consumed")
            .interactivity()
    }
}

impl<E> StatefulInteractiveElement for StateTransitionElement<E> where
    E: Element + Styled + InteractiveElement + ParentElement + 'static
{
}

impl<E> ParentElement for StateTransitionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner
            .as_mut()
            .expect("state motion consumed")
            .extend(elements)
    }
}

impl<E> Element for StateTransitionElement<E>
where
    E: Element + Styled + InteractiveElement + ParentElement + 'static,
{
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.outer_id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let inner = self.inner.take().expect("state motion consumed");
        let delta = self.delta.clone();
        let active = self
            .focus
            .as_ref()
            .map(|focus| focus.is_focused(window))
            .unwrap_or(self.active);
        let target = if active { 1.0 } else { 0.0 };
        let animated = inner.with_spring(
            self.spring_id.clone(),
            SpringAnimation::new(self.config)
                .to(target)
                .with_epsilon(0.002),
            move |mut el, t| {
                apply_style_delta(el.style(), &delta, t.clamp(0.0, 1.0));
                el
            },
        );
        let mut element = animated.into_any_element();
        let layout = element.request_layout(window, cx);
        (layout, element)
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        request_layout.paint(window, cx);
    }
}

fn blend_pixels(current: Pixels, target: Pixels, t: f32) -> Pixels {
    px(f32::from(current) + (f32::from(target) - f32::from(current)) * t)
}

fn blend_absolute_length(
    current: Option<AbsoluteLength>,
    target: Option<AbsoluteLength>,
    p: f32,
) -> Option<AbsoluteLength> {
    match target? {
        AbsoluteLength::Pixels(tp) => {
            let cp = match current {
                Some(AbsoluteLength::Pixels(cp)) => cp,
                _ => px(0.0),
            };
            Some(AbsoluteLength::Pixels(blend_pixels(cp, tp, p)))
        }
        AbsoluteLength::Rems(tr) => {
            let cr = match current {
                Some(AbsoluteLength::Rems(cr)) => cr.0,
                _ => 0.0,
            };
            Some(AbsoluteLength::Rems(gpui::Rems(cr + (tr.0 - cr) * p)))
        }
    }
}

fn blend_definite_length(
    current: Option<gpui::DefiniteLength>,
    target: Option<gpui::DefiniteLength>,
    p: f32,
) -> Option<gpui::DefiniteLength> {
    match target? {
        gpui::DefiniteLength::Absolute(target_abs) => {
            let current_abs = match current {
                Some(gpui::DefiniteLength::Absolute(abs)) => Some(abs),
                _ => None,
            };
            blend_absolute_length(current_abs, Some(target_abs), p)
                .map(gpui::DefiniteLength::Absolute)
        }
        gpui::DefiniteLength::Fraction(tf) => {
            let cf = match current {
                Some(gpui::DefiniteLength::Fraction(cf)) => cf,
                _ => 0.0,
            };
            Some(gpui::DefiniteLength::Fraction(cf + (tf - cf) * p))
        }
    }
}

fn blend_length(current: Option<Length>, target: Option<Length>, p: f32) -> Option<Length> {
    match target? {
        Length::Auto => Some(Length::Auto),
        Length::Definite(target_len) => {
            let current_len = match current {
                Some(Length::Definite(len)) => Some(len),
                _ => None,
            };
            blend_definite_length(current_len, Some(target_len), p).map(Length::Definite)
        }
    }
}

fn apply_style_delta(style: &mut StyleRefinement, delta: &StyleRefinement, progress: f32) {
    let p = progress.clamp(0.0, 1.0);
    if p <= 0.00001 {
        return;
    }

    if let Some(target_fill) = &delta.background {
        if let Some(target_bg) = target_fill.color() {
            if let Some(target_solid) = target_bg.as_solid() {
                let current = style
                    .background
                    .as_ref()
                    .and_then(|fill| fill.color())
                    .and_then(|bg| bg.as_solid())
                    .unwrap_or_else(transparent_black);
                style.background = Some(Fill::from(blend_hsla(current, target_solid, p)));
            } else if p >= 0.999 {
                style.background = Some(target_fill.clone());
            }
        }
    }

    if let Some(target_color) = delta.text.color {
        if let Some(current) = style.text.color {
            style.text.color = Some(blend_hsla(current, target_color, p));
        } else {
            let mut color = target_color;
            color.a = (color.a * p).clamp(0.0, 1.0);
            style.text.color = Some(color);
        }
    }

    if let Some(target_opacity) = delta.opacity {
        let current = style.opacity.unwrap_or(1.0);
        style.opacity = Some((current + (target_opacity - current) * p).clamp(0.0, 1.0));
    }

    if let Some(target_border) = delta.border_color {
        let current = style.border_color.unwrap_or_else(transparent_black);
        style.border_color = Some(blend_hsla(current, target_border, p));
    }

    if let Some(target_shadows) = &delta.box_shadow {
        if !target_shadows.is_empty() {
            let current_shadows = style.box_shadow.get_or_insert_with(Vec::new);
            if current_shadows.is_empty() {
                *current_shadows = target_shadows
                    .iter()
                    .map(|shadow| {
                        let mut shadow = shadow.clone();
                        shadow.color.a = (shadow.color.a * p).clamp(0.0, 1.0);
                        shadow
                    })
                    .collect();
            } else if current_shadows.len() == target_shadows.len() {
                for (current, target) in current_shadows.iter_mut().zip(target_shadows) {
                    current.color = blend_hsla(current.color, target.color, p);
                    current.offset.x = blend_pixels(current.offset.x, target.offset.x, p);
                    current.offset.y = blend_pixels(current.offset.y, target.offset.y, p);
                    current.blur_radius = blend_pixels(current.blur_radius, target.blur_radius, p);
                    current.spread_radius =
                        blend_pixels(current.spread_radius, target.spread_radius, p);
                }
            } else {
                *current_shadows = target_shadows
                    .iter()
                    .map(|shadow| {
                        let mut shadow = shadow.clone();
                        shadow.color.a = (shadow.color.a * p).clamp(0.0, 1.0);
                        shadow
                    })
                    .collect();
            }
        }
    }

    if delta.inset.top.is_some() {
        style.inset.top = blend_length(style.inset.top, delta.inset.top, p);
    }
    if delta.inset.right.is_some() {
        style.inset.right = blend_length(style.inset.right, delta.inset.right, p);
    }
    if delta.inset.bottom.is_some() {
        style.inset.bottom = blend_length(style.inset.bottom, delta.inset.bottom, p);
    }
    if delta.inset.left.is_some() {
        style.inset.left = blend_length(style.inset.left, delta.inset.left, p);
    }

    if delta.size.width.is_some() {
        style.size.width = blend_length(style.size.width, delta.size.width, p);
    }
    if delta.size.height.is_some() {
        style.size.height = blend_length(style.size.height, delta.size.height, p);
    }
    if delta.min_size.width.is_some() {
        style.min_size.width = blend_length(style.min_size.width, delta.min_size.width, p);
    }
    if delta.min_size.height.is_some() {
        style.min_size.height = blend_length(style.min_size.height, delta.min_size.height, p);
    }
    if delta.max_size.width.is_some() {
        style.max_size.width = blend_length(style.max_size.width, delta.max_size.width, p);
    }
    if delta.max_size.height.is_some() {
        style.max_size.height = blend_length(style.max_size.height, delta.max_size.height, p);
    }

    if delta.margin.top.is_some() {
        style.margin.top = blend_length(style.margin.top, delta.margin.top, p);
    }
    if delta.margin.right.is_some() {
        style.margin.right = blend_length(style.margin.right, delta.margin.right, p);
    }
    if delta.margin.bottom.is_some() {
        style.margin.bottom = blend_length(style.margin.bottom, delta.margin.bottom, p);
    }
    if delta.margin.left.is_some() {
        style.margin.left = blend_length(style.margin.left, delta.margin.left, p);
    }

    if delta.padding.top.is_some() {
        style.padding.top = blend_definite_length(style.padding.top, delta.padding.top, p);
    }
    if delta.padding.right.is_some() {
        style.padding.right = blend_definite_length(style.padding.right, delta.padding.right, p);
    }
    if delta.padding.bottom.is_some() {
        style.padding.bottom = blend_definite_length(style.padding.bottom, delta.padding.bottom, p);
    }
    if delta.padding.left.is_some() {
        style.padding.left = blend_definite_length(style.padding.left, delta.padding.left, p);
    }

    if delta.border_widths.top.is_some() {
        style.border_widths.top =
            blend_absolute_length(style.border_widths.top, delta.border_widths.top, p);
    }
    if delta.border_widths.right.is_some() {
        style.border_widths.right =
            blend_absolute_length(style.border_widths.right, delta.border_widths.right, p);
    }
    if delta.border_widths.bottom.is_some() {
        style.border_widths.bottom =
            blend_absolute_length(style.border_widths.bottom, delta.border_widths.bottom, p);
    }
    if delta.border_widths.left.is_some() {
        style.border_widths.left =
            blend_absolute_length(style.border_widths.left, delta.border_widths.left, p);
    }

    if delta.corner_radii.top_left.is_some() {
        style.corner_radii.top_left =
            blend_absolute_length(style.corner_radii.top_left, delta.corner_radii.top_left, p);
    }
    if delta.corner_radii.top_right.is_some() {
        style.corner_radii.top_right =
            blend_absolute_length(style.corner_radii.top_right, delta.corner_radii.top_right, p);
    }
    if delta.corner_radii.bottom_right.is_some() {
        style.corner_radii.bottom_right = blend_absolute_length(
            style.corner_radii.bottom_right,
            delta.corner_radii.bottom_right,
            p,
        );
    }
    if delta.corner_radii.bottom_left.is_some() {
        style.corner_radii.bottom_left =
            blend_absolute_length(style.corner_radii.bottom_left, delta.corner_radii.bottom_left, p);
    }

    if let Some(target_bg) = delta.text.background_color {
        let current = style
            .text
            .background_color
            .unwrap_or_else(transparent_black);
        style.text.background_color = Some(blend_hsla(current, target_bg, p));
    }

    if let Some(target_weight) = delta.text.font_weight {
        let current_weight = style.text.font_weight.unwrap_or(gpui::FontWeight(400.0)).0;
        style.text.font_weight = Some(gpui::FontWeight(
            current_weight + (target_weight.0 - current_weight) * p,
        ));
    }

    if let Some(target_size) = delta.text.font_size {
        style.text.font_size = blend_absolute_length(style.text.font_size, Some(target_size), p);
    }

    if let Some(target_line_height) = delta.text.line_height {
        style.text.line_height =
            blend_definite_length(style.text.line_height, Some(target_line_height), p);
    }
}

// ---------------------------------------------------------------------------
// Springs
// ---------------------------------------------------------------------------

/// Snappy spring, matching the switch knob (near-critical damping).
pub const SPRING_SNAPPY: SpringConfig = SpringConfig::new(500.0, 44.0, 1.0);
/// Smooth spring, matching the segmented control thumb.
pub const SPRING_SMOOTH: SpringConfig = SpringConfig::new(360.0, 36.0, 1.0);
/// Bouncy spring with a gentle overshoot for playful pops (0.86 → 1.05 → 1).
pub const SPRING_BOUNCY: SpringConfig = SpringConfig::new(420.0, 26.0, 1.0);

/// Critically damped springs tuned to settle in roughly the CSS duration
/// tokens (150/240/320/460/620ms), used by home shelf/hero transitions.
pub const SPRING_150: SpringConfig = SpringConfig::new(3600.0, 120.0, 1.0);
pub const SPRING_240: SpringConfig = SpringConfig::new(1600.0, 80.0, 1.0);
pub const SPRING_320: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);
pub const SPRING_460: SpringConfig = SpringConfig::new(400.0, 40.0, 1.0);
pub const SPRING_620: SpringConfig = SpringConfig::new(240.0, 31.0, 1.0);

/// NeoTV's tuned spring presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpringPreset {
    /// Fast and crisp, almost critically damped.
    #[default]
    Snappy,
    /// Calm and smooth, critically-ish damped.
    Smooth,
    /// Under-damped with a visible overshoot.
    Bouncy,
}

impl SpringPreset {
    /// Returns the physical configuration for this preset.
    pub const fn config(self) -> SpringConfig {
        match self {
            SpringPreset::Snappy => SPRING_SNAPPY,
            SpringPreset::Smooth => SPRING_SMOOTH,
            SpringPreset::Bouncy => SPRING_BOUNCY,
        }
    }
}

/// Shorthand for [`SPRING_SNAPPY`].
pub const fn spring_snappy() -> SpringConfig {
    SPRING_SNAPPY
}

/// Shorthand for [`SPRING_SMOOTH`].
pub const fn spring_smooth() -> SpringConfig {
    SPRING_SMOOTH
}

/// Shorthand for [`SPRING_BOUNCY`].
pub const fn spring_bouncy() -> SpringConfig {
    SPRING_BOUNCY
}

/// Settling tolerance used by [`animate_spring`] and [`spring_curve`].
pub const SPRING_EPSILON: f32 = 0.001;

/// Sample a spring as a duration/easing pair for use with GPUI's
/// `Animation::with_easing`. Note that retargeting a sampled spring restarts
/// it; use [`animate_spring`] when velocity-preserving retargets matter.
pub fn spring_curve(config: SpringConfig) -> (Duration, impl Fn(f32) -> f32) {
    gpui::sampled_easing(config, SPRING_EPSILON)
}

/// Generic scalar spring animation over any element.
///
/// `target` is in the scalar coordinate consumed by `animator` (for example a
/// left/top pixel value, a width, or an opacity 0..1). When `initial` is
/// `Some(value)`, a newly mounted spring starts there and animates to `target`;
/// when `None`, it starts at `target` (the right choice for selection thumbs
/// that should animate only on retarget). The element id preserves position
/// and velocity across target changes.
pub fn animate_spring<E>(
    id: impl Into<ElementId>,
    el: E,
    config: SpringConfig,
    initial: Option<f32>,
    target: f32,
    animator: impl FnOnce(E, f32) -> E + 'static,
) -> impl IntoElement
where
    E: Styled + IntoElement + 'static,
{
    let mut animation = gpui::SpringAnimation::new(config)
        .to(target)
        .with_epsilon(SPRING_EPSILON);
    if let Some(initial) = initial {
        animation = animation.from(initial);
    }
    el.with_spring(id, animation, animator)
}

/// Spring-animate an element's left offset in pixels.
pub fn spring_slide_x<E>(
    id: impl Into<ElementId>,
    el: E,
    config: SpringConfig,
    initial: Option<f32>,
    target: f32,
) -> impl IntoElement
where
    E: Styled + IntoElement + 'static,
{
    animate_spring(id, el, config, initial, target, |el, x| el.left(px(x)))
}

/// Spring-animate an element's top offset in pixels.
pub fn spring_slide_y<E>(
    id: impl Into<ElementId>,
    el: E,
    config: SpringConfig,
    initial: Option<f32>,
    target: f32,
) -> impl IntoElement
where
    E: Styled + IntoElement + 'static,
{
    animate_spring(id, el, config, initial, target, |el, y| el.top(px(y)))
}

/// Animate any styled element property driven by a boolean state change.
///
/// The element keeps a stable id, so toggling `active` retargets the spring
/// from its current velocity instead of snapping or remounting. Useful for
/// SVG icons (`text_color`, scale via `Transformation`) and other non-
/// interactive elements whose state changes need a transition.
pub fn animate_bool<E>(
    id: impl Into<ElementId>,
    active: bool,
    el: E,
    config: SpringConfig,
    animator: impl Fn(E, f32) -> E + 'static,
) -> impl IntoElement
where
    E: Styled + IntoElement + 'static,
{
    let target = if active { 1.0 } else { 0.0 };
    el.with_spring(
        id,
        SpringAnimation::new(config).to(target).with_epsilon(0.002),
        move |el, t| animator(el, t.clamp(0.0, 1.0)),
    )
}

/// Spring-animate an element's opacity to a target value. When `target`
/// changes each frame (e.g. scroll edge fades) the spring retargets smoothly.
pub fn opacity_spring<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    el: E,
    config: SpringConfig,
    target: f32,
) -> impl IntoElement {
    animate_spring(id, el, config, None, target, |el, value| {
        el.opacity(value.clamp(0.0, 1.0))
    })
}

/// Fade-and-rise entrance using the expo-like CSS ease-out curve.
pub fn rise_in_css<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    el: E,
    duration_ms: u64,
    offset: f32,
) -> impl IntoElement {
    tween_element(id, el, duration_ms, ease_out_css, move |el, delta| {
        el.opacity(delta.clamp(0.0, 1.0))
            .top(px((1.0 - delta) * offset))
    })
}

/// Fade entrance using the expo-like CSS ease-out curve.
pub fn fade_in_css<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    el: E,
    duration_ms: u64,
) -> impl IntoElement {
    tween_element(id, el, duration_ms, ease_out_css, |el, delta| {
        el.opacity(delta.clamp(0.0, 1.0))
    })
}

/// Apply an SVG scale transformation (centralised so screens never construct
/// raw `gpui::Transformation` values).
pub fn svg_scaled(svg: Svg, scale: f32) -> Svg {
    svg.with_transformation(Transformation::scale(size(scale, scale)))
}

/// Apply an SVG alpha transformation.
pub fn svg_alpha(svg: Svg, alpha: f32) -> Svg {
    svg.with_transformation(Transformation::alpha(alpha.clamp(0.0, 1.0)))
}

/// Apply an SVG translation transformation in pixels.
pub fn svg_translated(svg: Svg, x: f32, y: f32) -> Svg {
    svg.with_transformation(Transformation::translate(gpui::point(px(x), px(y))))
}

/// Apply an SVG rotation (fraction of a full turn).
pub fn svg_rotated(svg: Svg, turns: f32) -> Svg {
    svg.with_transformation(Transformation::rotate(percentage(turns)))
}

/// Group-hover SVG scale transition (rest scale → hover scale).
pub fn group_hover_svg_scale(
    id: impl Into<ElementId>,
    group: impl Into<SharedString>,
    svg: Svg,
    config: SpringConfig,
    rest_scale: f32,
    hover_scale: f32,
) -> impl IntoElement {
    group_hover_animate(id, group, svg, config, move |svg, p| {
        svg_scaled(svg, rest_scale + (hover_scale - rest_scale) * p)
    })
}

/// Group-hover SVG horizontal slide transition in pixels.
pub fn group_hover_svg_translate_x(
    id: impl Into<ElementId>,
    group: impl Into<SharedString>,
    svg: Svg,
    config: SpringConfig,
    distance: f32,
) -> impl IntoElement {
    group_hover_animate(id, group, svg, config, move |svg, p| {
        svg_translated(svg, distance * p, 0.0)
    })
}

/// Spring-animate an SVG icon's scale (`1.0` is its natural size).
pub fn svg_scale_spring(
    id: impl Into<ElementId>,
    svg: Svg,
    config: SpringConfig,
    initial: Option<f32>,
    target: f32,
) -> impl IntoElement {
    animate_spring(id, svg, config, initial, target, |el, s| {
        el.with_transformation(Transformation::scale(size(s, s)))
    })
}

/// A one-shot playful pop (remount with a new id to replay).
pub fn svg_pop(id: impl Into<ElementId>, svg: Svg, config: SpringConfig) -> impl IntoElement {
    animate_spring(id, svg, config, Some(0.72), 1.0, |el, s| {
        el.with_transformation(Transformation::scale(size(s, s)).with_alpha(s.clamp(0.0, 1.0)))
    })
}

/// Spring-animate an SVG icon's horizontal translation in pixels.
pub fn svg_translate_x_spring(
    id: impl Into<ElementId>,
    svg: Svg,
    config: SpringConfig,
    initial: Option<f32>,
    target: f32,
) -> impl IntoElement {
    animate_spring(id, svg, config, initial, target, |el, x| {
        el.with_transformation(Transformation::translate(gpui::point(px(x), px(0.0))))
    })
}

/// Convenience animator that maps a spring's scalar position to opacity
/// (clamped 0..1) and an optional vertical settle offset. Useful as:
///
/// ```ignore
/// animate_spring(id, el, spring_smooth(), Some(0.0), 1.0, move |el, p| {
///     spring_opacity_frame(el, p, 8.0)
/// })
/// ```
pub fn spring_opacity_frame<E: Styled>(el: E, position: f32, travel: f32) -> E {
    el.opacity(position.clamp(0.0, 1.0))
        .top(px((1.0 - position) * travel))
}

// ---------------------------------------------------------------------------
// Liquid glass
// ---------------------------------------------------------------------------

/// Surface tiers from the material spec. Each maps to a fill/border/shadow
/// recipe derived from the active [`Theme`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassTier {
    /// Floating controls and secondary chrome capsules.
    Regular,
    /// Elevated floating cards and toasts.
    Strong,
    /// Popover and context menus (uses `menu_bg`).
    Menu,
    /// The desktop sidebar panel.
    Sidebar,
    /// The floating bottom tab bar capsule.
    TabBar,
}

fn alpha_mul(mut color: Hsla, multiplier: f32) -> Hsla {
    color.a = (color.a * multiplier).clamp(0.0, 1.0);
    color
}

/// Blend two HSLA colors. Intended for theme tokens that already share a hue
/// (glass fills); components are interpolated linearly and clamped.
pub fn blend_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    Hsla {
        h: (a.h + (b.h - a.h) * t).clamp(0.0, 1.0),
        s: (a.s + (b.s - a.s) * t).clamp(0.0, 1.0),
        l: (a.l + (b.l - a.l) * t).clamp(0.0, 1.0),
        a: (a.a + (b.a - a.a) * t).clamp(0.0, 1.0),
    }
}

/// Glass fill for a tier, derived from the theme's glass tokens.
pub fn glass_fill(theme: &Theme, tier: GlassTier) -> Hsla {
    match tier {
        GlassTier::Regular => theme.glass,
        GlassTier::Strong => theme.glass_strong,
        GlassTier::Menu => theme.menu_bg,
        GlassTier::Sidebar => blend_hsla(theme.glass, theme.glass_strong, 0.30),
        GlassTier::TabBar => blend_hsla(theme.glass, theme.glass_strong, 0.55),
    }
}

/// Hairline glass border for a tier (from `glass_line`).
pub fn glass_border(theme: &Theme, tier: GlassTier) -> Hsla {
    let multiplier = match tier {
        GlassTier::Regular => 1.0,
        GlassTier::Strong => 1.15,
        GlassTier::Menu => 1.10,
        GlassTier::Sidebar => 1.05,
        GlassTier::TabBar => 1.15,
    };
    alpha_mul(theme.glass_line, multiplier)
}

/// Specular highlight color for a tier (from `glass_highlight`).
pub fn glass_highlight(theme: &Theme, tier: GlassTier) -> Hsla {
    let multiplier = match tier {
        GlassTier::Regular => 1.0,
        GlassTier::Strong => 1.15,
        GlassTier::Menu => 1.0,
        GlassTier::Sidebar => 1.10,
        GlassTier::TabBar => 1.20,
    };
    alpha_mul(theme.glass_highlight, multiplier)
}

/// Standard corner radius for a glass tier.
pub fn glass_radius(theme: &Theme, tier: GlassTier) -> Pixels {
    match tier {
        GlassTier::Regular | GlassTier::Strong => theme.s(16.0),
        GlassTier::Menu => theme.s(12.0),
        GlassTier::Sidebar => theme.s(18.0),
        GlassTier::TabBar => theme.s(999.0),
    }
}

/// Soft outer shadow + inset specular line for a glass tier.
///
/// The first layer is always the 1px inset highlight; the remaining layers
/// are soft outer shadows tuned per tier. All radii are scaled by the theme's
/// UI scale.
pub fn glass_shadow(theme: &Theme, tier: GlassTier) -> Vec<BoxShadow> {
    let highlight = glass_highlight(theme, tier);
    let inset = BoxShadow::new(px(0.0), px(1.0), highlight).inset();

    let shadow = theme.glass_shadow;
    let (soft_alpha, medium_alpha) = match tier {
        GlassTier::Regular => (1.0, 1.0),
        GlassTier::Strong => (1.10, 1.15),
        GlassTier::Menu => (1.10, 1.20),
        GlassTier::Sidebar => (1.05, 1.10),
        GlassTier::TabBar => (1.05, 1.10),
    };
    let soft = alpha_mul(shadow, soft_alpha);
    let medium = alpha_mul(shadow, medium_alpha);

    match tier {
        GlassTier::Regular => vec![
            inset,
            BoxShadow::new(px(0.0), theme.s(6.0), soft).blur_radius(theme.s(20.0)),
        ],
        GlassTier::Strong => vec![
            inset,
            BoxShadow::new(px(0.0), theme.s(8.0), soft).blur_radius(theme.s(24.0)),
            BoxShadow::new(px(0.0), theme.s(24.0), medium).blur_radius(theme.s(48.0)),
        ],
        GlassTier::Menu => vec![
            inset,
            BoxShadow::new(px(0.0), theme.s(8.0), soft).blur_radius(theme.s(24.0)),
            BoxShadow::new(px(0.0), theme.s(24.0), medium).blur_radius(theme.s(48.0)),
        ],
        GlassTier::Sidebar => vec![
            inset,
            BoxShadow::new(px(0.0), theme.s(10.0), soft).blur_radius(theme.s(40.0)),
            BoxShadow::new(px(0.0), theme.s(2.0), medium).blur_radius(theme.s(10.0)),
        ],
        GlassTier::TabBar => vec![
            inset,
            BoxShadow::new(px(0.0), theme.s(8.0), soft).blur_radius(theme.s(28.0)),
        ],
    }
}

/// Optional top sheen: a transparent-to-highlight vertical gradient that gives
/// a glass surface its specular crown. Place it as the first child of a
/// relative, rounded surface.
pub fn glass_specular_overlay(theme: &Theme, tier: GlassTier) -> Div {
    let radius = glass_radius(theme, tier);
    let top = glass_highlight(theme, tier);
    let mut clear = top;
    clear.a = 0.0;

    div()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .right(px(0.0))
        .h(relative(0.45))
        .rounded_t(radius)
        .bg(linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(clear, 1.0),
        ))
}

/// Apply a glass tier's fill, hairline border and shadow (including the inset
/// specular line) to any styled element. The caller keeps control of radius and
/// size.
pub fn apply_glass_layers<T: Styled>(el: T, theme: &Theme, tier: GlassTier) -> T {
    el.bg(glass_fill(theme, tier))
        .border_1()
        .border_color(glass_border(theme, tier))
        .shadow(glass_shadow(theme, tier))
}

/// Build a complete glass surface: rounded, filled, bordered, shadowed and
/// topped with the specular sheen. Add content with `.child(...)`; content
/// paints above the sheen.
pub fn glass_surface(theme: &Theme, tier: GlassTier) -> Div {
    let base = div().relative().rounded(glass_radius(theme, tier));
    apply_glass_layers(base, theme, tier).child(glass_specular_overlay(theme, tier))
}

// ---------------------------------------------------------------------------
// Magnetic hover
// ---------------------------------------------------------------------------

/// Options for a subtle magnetic/parallax hover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MagneticOptions {
    /// Maximum travel along each axis at the element's edge, in pixels.
    pub max_offset: f32,
    /// Global multiplier on the travel (1.0 = full `max_offset`).
    pub strength: f32,
    /// Whether [`magnetic_hover`] applies a soft shadow that lifts with depth.
    pub shadow: bool,
    /// Base shadow color (its alpha is modulated by hover depth).
    pub shadow_color: Hsla,
    /// Resting vertical shadow offset in pixels.
    pub shadow_y: f32,
    /// Resting shadow blur radius in pixels.
    pub shadow_radius: f32,
}

impl Default for MagneticOptions {
    fn default() -> Self {
        Self {
            max_offset: 6.0,
            strength: 1.0,
            shadow: true,
            shadow_color: gpui::hsla(0.0, 0.0, 0.0, 0.32),
            shadow_y: 10.0,
            shadow_radius: 24.0,
        }
    }
}

impl MagneticOptions {
    /// Create default options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the maximum travel per axis.
    pub fn with_max_offset(mut self, max_offset: f32) -> Self {
        self.max_offset = max_offset;
        self
    }

    /// Set the global strength multiplier.
    pub fn with_strength(mut self, strength: f32) -> Self {
        self.strength = strength;
        self
    }

    /// Enable the lifting shadow with an explicit color and resting geometry.
    pub fn with_shadow(mut self, color: Hsla, y: f32, radius: f32) -> Self {
        self.shadow = true;
        self.shadow_color = color;
        self.shadow_y = y;
        self.shadow_radius = radius;
        self
    }

    /// Disable the shadow layer.
    pub fn without_shadow(mut self) -> Self {
        self.shadow = false;
        self
    }
}

/// Computed parallax offset from the pointer's position inside an element.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MagneticOffset {
    /// Horizontal offset in pixels (positive follows the pointer right).
    pub x: f32,
    /// Vertical offset in pixels (positive follows the pointer down).
    pub y: f32,
    /// Normalized radial distance from the center, 0 at rest and 1 at a corner.
    pub depth: f32,
}

impl MagneticOffset {
    /// Build the lifting shadow layers for this offset.
    pub fn shadow_layers(&self, options: &MagneticOptions) -> Vec<BoxShadow> {
        let depth = self.depth.clamp(0.0, 1.0);
        let mut color = options.shadow_color;
        color.a = (color.a * (0.35 + 0.65 * depth)).clamp(0.0, 1.0);
        let y = options.shadow_y + depth * 6.0;
        let blur = options.shadow_radius + depth * 14.0;
        vec![BoxShadow::new(px(0.0), px(y), color).blur_radius(px(blur))]
    }
}

/// Pure magnetic offset math over raw pixel values.
///
/// The pointer position is clamped to the element's bounds so moving outside
/// (before the leave event fires) never over-drives the offset. Degenerate
/// zero-sized bounds return the resting offset.
pub fn magnetic_offset_f32(
    pointer_x: f32,
    pointer_y: f32,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    options: &MagneticOptions,
) -> MagneticOffset {
    if !(width > 0.0 && height > 0.0) {
        return MagneticOffset::default();
    }
    let nx = (((pointer_x - left) / width) * 2.0 - 1.0).clamp(-1.0, 1.0);
    let ny = (((pointer_y - top) / height) * 2.0 - 1.0).clamp(-1.0, 1.0);
    let travel = options.max_offset * options.strength;
    let depth = ((nx * nx + ny * ny) * 0.5).sqrt().clamp(0.0, 1.0);
    MagneticOffset {
        x: nx * travel,
        y: ny * travel,
        depth,
    }
}

/// Magnetic offset from GPUI geometry types.
pub fn magnetic_offset(
    pointer: Point<Pixels>,
    bounds: Bounds<Pixels>,
    options: &MagneticOptions,
) -> MagneticOffset {
    magnetic_offset_f32(
        f32::from(pointer.x),
        f32::from(pointer.y),
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
        options,
    )
}

/// Persistent state for [`magnetic_hover`].
///
/// Create this once (for example as a field on the view that renders the
/// magnetic card) and clone it into the builder on every render. The event
/// listeners write the latest offset here and refresh the window; the next
/// render reads it back through [`Self::get`]. Creating a fresh state inside
/// `render` each frame would reset the parallax on every pointer move.
#[derive(Clone, Debug)]
pub struct MagneticState {
    offset: Rc<StdCell<MagneticOffset>>,
}

impl Default for MagneticState {
    fn default() -> Self {
        Self::new()
    }
}

impl MagneticState {
    /// Create a resting magnetic state.
    pub fn new() -> Self {
        Self {
            offset: Rc::new(StdCell::new(MagneticOffset::default())),
        }
    }

    /// Read the current offset.
    pub fn get(&self) -> MagneticOffset {
        self.offset.get()
    }

    /// Store a new offset, ignoring non-finite values.
    pub fn set(&self, offset: MagneticOffset) {
        if offset.x.is_finite() && offset.y.is_finite() && offset.depth.is_finite() {
            self.offset.set(offset);
        }
    }

    /// Reset to the resting offset.
    pub fn reset(&self) {
        self.offset.set(MagneticOffset::default());
    }

    /// True when the element is deflected from rest.
    pub fn is_active(&self) -> bool {
        let offset = self.get();
        offset.x.abs() > 0.001 || offset.y.abs() > 0.001
    }
}

/// Builder-style magnetic hover wrapper.
///
/// Wraps `el` in a relative container that captures its own bounds via a
/// background `canvas`, listens for `on_mouse_move` / `on_mouse_exit`, updates
/// `state` and refreshes the window. The element is offset with relative
/// `left`/`top` (layout-stable) and, when enabled in `options`, gets a soft
/// shadow that lifts with pointer depth.
///
/// The caller must keep the `MagneticState` alive across renders (see
/// [`MagneticState`]). Pass `el` a sized/rounded child when using the shadow so
/// the shadow follows the card's actual corners.
pub fn magnetic_hover<E>(
    id: impl Into<ElementId>,
    state: &MagneticState,
    options: MagneticOptions,
    el: E,
) -> impl IntoElement
where
    E: Styled + IntoElement + 'static,
{
    let offset = state.get();
    let mut inner = el.left(px(offset.x)).top(px(offset.y));
    if options.shadow {
        inner = inner.shadow(offset.shadow_layers(&options));
    }

    let bounds_cell: Rc<StdCell<Option<Bounds<Pixels>>>> = Rc::new(StdCell::new(None));
    let move_cell = bounds_cell.clone();
    let exit_cell = bounds_cell.clone();
    let move_state = state.clone();
    let exit_state = state.clone();

    div()
        .id(id)
        .relative()
        .on_mouse_move(move |event: &MouseMoveEvent, window, _cx| {
            let Some(bounds) = move_cell.get() else {
                return;
            };
            let next = magnetic_offset(event.position, bounds, &options);
            let previous = move_state.get();
            if (next.x - previous.x).abs() > 0.01
                || (next.y - previous.y).abs() > 0.01
                || (next.depth - previous.depth).abs() > 0.005
            {
                move_state.set(next);
                window.refresh();
            }
        })
        .on_mouse_exit(move |_event: &MouseExitEvent, window, _cx| {
            let _ = exit_cell.get();
            if exit_state.is_active() {
                exit_state.reset();
                window.refresh();
            }
        })
        .child(
            canvas(
                {
                    let bounds_cell = bounds_cell.clone();
                    move |bounds, _, _| {
                        bounds_cell.set(Some(bounds));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(inner)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    fn approx(a: f32, b: f32, tolerance: f32) {
        assert!(
            (a - b).abs() <= tolerance,
            "expected {a} to be within {tolerance} of {b}"
        );
    }

    #[test]
    fn duration_tokens_match_design_spec() {
        assert_eq!(DUR_1_MS, 90);
        assert_eq!(DUR_2_MS, 140);
        assert_eq!(DUR_3_MS, 240);
        assert_eq!(DUR_DIALOG_MS, 320);
        assert_eq!(DUR_SCRIM_MS, 280);
        assert_eq!(DUR_SHEET_MS, 420);
        assert_eq!(DUR_REDUCED_MS, 180);
        assert_eq!(DUR_1, Duration::from_millis(90));
        assert_eq!(DUR_2, Duration::from_millis(140));
        assert_eq!(DUR_3, Duration::from_millis(240));
        assert_eq!(DUR_DIALOG, Duration::from_millis(320));
    }

    #[test]
    fn cubic_bezier_identity_is_linear() {
        let linear = cubic_bezier(0.0, 0.0, 1.0, 1.0);
        for i in 0..=20 {
            let x = i as f32 / 20.0;
            approx(linear(x), x, 0.002);
        }
    }

    #[test]
    fn cubic_bezier_clamps_out_of_range_inputs() {
        let curve = cubic_bezier(0.32, 0.72, 0.0, 1.0);
        assert_eq!(curve(-1.0), 0.0);
        assert_eq!(curve(0.0), 0.0);
        assert_eq!(curve(1.0), 1.0);
        assert_eq!(curve(2.0), 1.0);
    }

    #[test]
    fn standard_curve_is_monotonic_and_front_loaded() {
        let mut previous = 0.0;
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            let y = ease_standard(x);
            assert!(
                y >= previous - 1e-4,
                "curve dipped at {x}: {y} < {previous}"
            );
            assert!((0.0..=1.0).contains(&y));
            previous = y;
        }
        assert!(ease_standard(0.5) > 0.7);
        assert!(ease_standard(0.25) > 0.25);
        approx(ease_standard(0.0), 0.0, 1e-6);
        approx(ease_standard(1.0), 1.0, 1e-6);
    }

    #[test]
    fn auxiliary_curves_have_expected_shape() {
        for curve in [ease_out as fn(f32) -> f32, ease_in, ease_soft] {
            approx(curve(0.0), 0.0, 1e-6);
            approx(curve(1.0), 1.0, 1e-6);
        }
        assert!(ease_out(0.5) > 0.5);
        approx(ease_out(0.5), 0.875, 1e-6);
        assert!(ease_in(0.5) < 0.5);
        approx(ease_in(0.5), 0.125, 1e-6);
        assert!(ease_soft(0.5) > 0.5);
        // Monotonic and smooth across the full range.
        let mut previous = 0.0;
        for i in 0..=40 {
            let value = ease_soft(i as f32 / 40.0);
            assert!(value >= previous - 1e-4);
            previous = value;
        }
    }

    #[test]
    fn pulse_curve_breathes_between_bounds() {
        approx(pulse_curve(0.0), 0.55, 1e-5);
        approx(pulse_curve(0.5), 1.0, 1e-5);
        approx(pulse_curve(1.0), 0.55, 1e-5);
        for i in 0..=50 {
            let value = pulse_curve(i as f32 / 50.0);
            assert!((0.55..=1.0).contains(&value));
        }
    }

    #[test]
    fn dialog_menu_and_scrim_frames_match_tokens() {
        let dialog_start = dialog_enter_frame(0.0);
        approx(dialog_start.opacity, 0.0, 1e-6);
        approx(dialog_start.travel, 8.0, 1e-5);
        approx(dialog_start.scale, 0.98, 1e-5);
        let dialog_end = dialog_enter_frame(1.0);
        approx(dialog_end.opacity, 1.0, 1e-6);
        approx(dialog_end.travel, 0.0, 1e-5);
        approx(dialog_end.scale, 1.0, 1e-5);

        let menu_start = menu_enter_frame(0.0);
        approx(menu_start.travel, 4.0, 1e-5);
        approx(menu_start.scale, 0.97, 1e-5);
        let menu_end = menu_enter_frame(1.0);
        approx(menu_end.opacity, 1.0, 1e-6);
        approx(menu_end.travel, 0.0, 1e-5);
        approx(menu_end.scale, 1.0, 1e-5);

        let exit_start = menu_exit_frame(0.0);
        approx(exit_start.opacity, 1.0, 1e-6);
        let exit_end = menu_exit_frame(1.0);
        approx(exit_end.opacity, 0.0, 1e-6);

        approx(scrim_enter_frame(0.0).opacity, 0.0, 1e-6);
        approx(scrim_enter_frame(1.0).opacity, 1.0, 1e-6);

        let sheet_start = sheet_enter_frame(0.0, 420.0);
        approx(sheet_start.travel, 420.0, 1e-4);
        approx(sheet_start.opacity, 0.0, 1e-6);
        let sheet_end = sheet_enter_frame(1.0, 420.0);
        approx(sheet_end.travel, 0.0, 1e-4);
        approx(sheet_end.opacity, 1.0, 1e-6);

        // Frames are monotonic in the expected directions.
        assert!(dialog_enter_frame(0.3).travel > dialog_enter_frame(0.7).travel);
        assert!(menu_enter_frame(0.3).scale < menu_enter_frame(0.7).scale);
        assert!(sheet_enter_frame(0.3, 100.0).travel > sheet_enter_frame(0.7, 100.0).travel);
    }

    #[test]
    fn spring_presets_are_tuned() {
        let (snappy_omega, snappy_zeta) = SPRING_SNAPPY.canonical();
        let (smooth_omega, smooth_zeta) = SPRING_SMOOTH.canonical();
        let (bouncy_omega, bouncy_zeta) = SPRING_BOUNCY.canonical();

        assert!(snappy_omega > smooth_omega);
        assert!(snappy_zeta > 0.9 && snappy_zeta < 1.0);
        assert!(smooth_zeta > 0.9 && smooth_zeta < 1.0);
        assert!(bouncy_zeta > 0.5 && bouncy_zeta < 0.9);
        assert!(bouncy_zeta < snappy_zeta);
        assert!(bouncy_omega > 0.0);

        assert_eq!(SpringPreset::Snappy.config(), SPRING_SNAPPY);
        assert_eq!(SpringPreset::Smooth.config(), SPRING_SMOOTH);
        assert_eq!(SpringPreset::Bouncy.config(), SPRING_BOUNCY);
        assert_eq!(spring_snappy(), SPRING_SNAPPY);
        assert_eq!(spring_smooth(), SPRING_SMOOTH);
        assert_eq!(spring_bouncy(), SPRING_BOUNCY);
    }

    #[test]
    fn sampled_spring_curve_settles_and_bouncy_overshoots() {
        let (duration, easing) = spring_curve(SPRING_BOUNCY);
        assert!(duration > Duration::from_millis(100));
        approx(easing(0.0), 0.0, 1e-4);
        approx(easing(1.0), 1.0, 1e-4);
        let mut max = 0.0_f32;
        for i in 0..=200 {
            max = max.max(easing(i as f32 / 200.0));
        }
        assert!(
            max > 1.01,
            "bouncy spring should overshoot, peaked at {max}"
        );

        let (_, smooth_easing) = spring_curve(SPRING_SMOOTH);
        let mut smooth_max = 0.0_f32;
        for i in 0..=200 {
            smooth_max = smooth_max.max(smooth_easing(i as f32 / 200.0));
        }
        assert!(
            smooth_max < 1.02,
            "smooth spring should barely overshoot, peaked at {smooth_max}"
        );
    }

    #[test]
    fn magnetic_offset_maps_pointer_to_parallax() {
        let options = MagneticOptions::new()
            .with_max_offset(10.0)
            .with_strength(1.0)
            .without_shadow();

        let center = magnetic_offset_f32(50.0, 50.0, 0.0, 0.0, 100.0, 100.0, &options);
        approx(center.x, 0.0, 1e-5);
        approx(center.y, 0.0, 1e-5);
        approx(center.depth, 0.0, 1e-5);

        let right = magnetic_offset_f32(100.0, 50.0, 0.0, 0.0, 100.0, 100.0, &options);
        approx(right.x, 10.0, 1e-5);
        approx(right.y, 0.0, 1e-5);
        approx(right.depth, (0.5_f32).sqrt(), 1e-4);

        let top_left = magnetic_offset_f32(0.0, 0.0, 0.0, 0.0, 100.0, 100.0, &options);
        approx(top_left.x, -10.0, 1e-5);
        approx(top_left.y, -10.0, 1e-5);
        approx(top_left.depth, 1.0, 1e-5);

        // Outside the bounds clamps instead of extrapolating.
        let clamped = magnetic_offset_f32(250.0, -120.0, 0.0, 0.0, 100.0, 100.0, &options);
        approx(clamped.x, 10.0, 1e-5);
        approx(clamped.y, -10.0, 1e-5);
        approx(clamped.depth, 1.0, 1e-5);

        // Strength scales travel.
        let half = options.with_strength(0.5);
        let half_right = magnetic_offset_f32(100.0, 50.0, 0.0, 0.0, 100.0, 100.0, &half);
        approx(half_right.x, 5.0, 1e-5);

        // Degenerate bounds stay at rest.
        let degenerate = magnetic_offset_f32(10.0, 10.0, 0.0, 0.0, 0.0, 100.0, &options);
        assert_eq!(degenerate, MagneticOffset::default());
    }

    #[test]
    fn magnetic_state_and_shadow_layers() {
        let state = MagneticState::new();
        assert_eq!(state.get(), MagneticOffset::default());
        assert!(!state.is_active());

        let offset = MagneticOffset {
            x: 4.0,
            y: -2.0,
            depth: 0.75,
        };
        state.set(offset);
        assert_eq!(state.get(), offset);
        assert!(state.is_active());

        // Non-finite values are ignored.
        state.set(MagneticOffset {
            x: f32::NAN,
            y: 0.0,
            depth: 0.0,
        });
        assert_eq!(state.get(), offset);

        state.reset();
        assert_eq!(state.get(), MagneticOffset::default());
        assert!(!state.is_active());

        let options = MagneticOptions::new();
        let resting = MagneticOffset::default().shadow_layers(&options);
        let deflected = offset.shadow_layers(&options);
        assert_eq!(resting.len(), 1);
        assert!(deflected[0].color.a > resting[0].color.a);
        assert!(f32::from(deflected[0].blur_radius) > f32::from(resting[0].blur_radius));
        assert!(f32::from(deflected[0].offset.y) > f32::from(resting[0].offset.y));
    }

    #[test]
    fn glass_tiers_derive_from_theme() {
        let dark = Theme::dark(1.0);
        assert_eq!(glass_fill(&dark, GlassTier::Regular), dark.glass);
        assert_eq!(glass_fill(&dark, GlassTier::Strong), dark.glass_strong);
        assert_eq!(glass_fill(&dark, GlassTier::Menu), dark.menu_bg);
        assert_eq!(
            glass_fill(&dark, GlassTier::Sidebar),
            blend_hsla(dark.glass, dark.glass_strong, 0.30)
        );
        assert_eq!(
            glass_fill(&dark, GlassTier::TabBar),
            blend_hsla(dark.glass, dark.glass_strong, 0.55)
        );

        let light = Theme::light(1.0);
        assert_eq!(glass_fill(&light, GlassTier::Menu), light.menu_bg);
        assert!(glass_border(&light, GlassTier::Strong).a >= light.glass_line.a);
        assert!(glass_highlight(&light, GlassTier::TabBar).a >= light.glass_highlight.a);

        for theme in [&dark, &light] {
            for tier in [
                GlassTier::Regular,
                GlassTier::Strong,
                GlassTier::Menu,
                GlassTier::Sidebar,
                GlassTier::TabBar,
            ] {
                let shadows = glass_shadow(theme, tier);
                assert!(shadows.len() >= 2);
                assert!(shadows[0].inset, "first glass shadow is the inset specular");
                for shadow in &shadows {
                    assert!(shadow.color.a >= 0.0 && shadow.color.a <= 1.0);
                }
                let fill = glass_fill(theme, tier);
                assert!(fill.a > 0.0 && fill.a <= 1.0);
                let border = glass_border(theme, tier);
                assert!(border.a > 0.0 && border.a <= 1.0);
                assert!(f32::from(glass_radius(theme, tier)) > 0.0);
            }
        }
    }

    #[test]
    fn glass_radius_scales_with_theme() {
        let normal = Theme::dark(1.0);
        let scaled = Theme::dark(1.25);
        approx(
            f32::from(glass_radius(&scaled, GlassTier::Menu)),
            f32::from(glass_radius(&normal, GlassTier::Menu)) * 1.25,
            0.01,
        );
        assert!(
            f32::from(glass_radius(&normal, GlassTier::Sidebar))
                > f32::from(glass_radius(&normal, GlassTier::Menu))
        );
    }

    #[test]
    fn blend_hsla_hits_midpoint_and_clamps() {
        let a = gpui::hsla(0.1, 0.2, 0.3, 0.4);
        let b = gpui::hsla(0.3, 0.6, 0.7, 0.8);
        let mid = blend_hsla(a, b, 0.5);
        approx(mid.h, 0.2, 1e-6);
        approx(mid.s, 0.4, 1e-6);
        approx(mid.l, 0.5, 1e-6);
        approx(mid.a, 0.6, 1e-6);
        assert_eq!(blend_hsla(a, b, -1.0), a);
        assert_eq!(blend_hsla(a, b, 2.0), b);
    }

    #[test]
    fn shimmer_angle_is_periodic() {
        approx(shimmer_angle(0.0), 90.0, 1e-5);
        approx(shimmer_angle(0.25), 180.0, 1e-5);
        approx(shimmer_angle(0.5), 270.0, 1e-5);
        approx(shimmer_angle(1.0), 90.0, 1e-5);
        approx(shimmer_angle(0.25), shimmer_angle(1.25), 1e-3);
        approx(shimmer_angle(-0.25), shimmer_angle(0.75), 1e-3);
    }

    #[test]
    fn style_delta_interpolates_all_supported_properties() {
        use gpui::Styled;

        let a = gpui::hsla(0.1, 0.2, 0.3, 1.0);
        let b = gpui::hsla(0.5, 0.6, 0.7, 1.0);
        let mut base = StyleRefinement::default();
        base = base
            .bg(a)
            .text_color(a)
            .opacity(0.4)
            .top(px(0.0))
            .font_weight(gpui::FontWeight(400.0))
            .rounded(px(0.0));
        let delta = StyleRefinement::default()
            .bg(b)
            .text_color(b)
            .opacity(1.0)
            .top(px(10.0))
            .font_weight(gpui::FontWeight(600.0))
            .rounded(px(12.0));

        apply_style_delta(&mut base, &delta, 0.5);

        let bg = base
            .background
            .as_ref()
            .and_then(|fill| fill.color())
            .and_then(|color| color.as_solid())
            .expect("solid hover background");
        let expected = blend_hsla(a, b, 0.5);
        approx(bg.h, expected.h, 1e-5);
        approx(bg.s, expected.s, 1e-5);
        approx(bg.l, expected.l, 1e-5);
        approx(bg.a, expected.a, 1e-5);
        let text = base.text.color.expect("text color");
        approx(text.h, expected.h, 1e-5);
        approx(base.opacity.unwrap_or(1.0), 0.7, 1e-5);
        let top = match base.inset.top {
            Some(Length::Definite(gpui::DefiniteLength::Absolute(AbsoluteLength::Pixels(p)))) => {
                f32::from(p)
            }
            other => panic!("unexpected top: {other:?}"),
        };
        approx(top, 5.0, 1e-3);
        approx(base.text.font_weight.unwrap_or_default().0, 500.0, 1e-3);
        let radius = match base.corner_radii.top_left {
            Some(AbsoluteLength::Pixels(p)) => f32::from(p),
            other => panic!("unexpected radius: {other:?}"),
        };
        approx(radius, 6.0, 1e-3);
    }

    #[test]
    fn style_delta_at_rest_is_a_noop() {
        use gpui::Styled;
        let a = gpui::hsla(0.2, 0.3, 0.4, 1.0);
        let b = gpui::hsla(0.7, 0.8, 0.9, 1.0);
        let mut base = StyleRefinement::default();
        base = base.bg(a).opacity(0.5);
        let delta = StyleRefinement::default().bg(b).opacity(1.0);
        let before = base.background.clone();
        apply_style_delta(&mut base, &delta, 0.0);
        assert_eq!(base.background, before);
        approx(base.opacity.unwrap_or(1.0), 0.5, 1e-5);
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;

    #[test]
    fn style_delta_preserves_unmentioned_layout_properties() {
        let mut base = StyleRefinement::default();
        base.size.width = Some(Length::Definite(px(42.0).into()));
        base.size.height = Some(Length::Definite(px(24.0).into()));
        base.padding.left = Some(px(12.0).into());
        base.corner_radii.top_left = Some(px(999.0).into());
        base.opacity = Some(0.0);

        let mut delta = StyleRefinement::default();
        delta.opacity = Some(1.0);
        delta.background = Some(Fill::from(gpui::rgb(0xff9f0a)));

        apply_style_delta(&mut base, &delta, 0.5);

        assert!(base.size.width.is_some(), "width must survive an opacity delta");
        assert!(base.size.height.is_some(), "height must survive an opacity delta");
        assert!(base.padding.left.is_some(), "padding must survive a delta");
        assert!(base.corner_radii.top_left.is_some(), "radius must survive a delta");
        assert!(base.background.is_some(), "delta background is applied");
        let opacity = base.opacity.unwrap();
        assert!((opacity - 0.5).abs() < 0.001, "opacity blends from base to delta");
    }

    #[test]
    fn style_delta_leaves_dimensions_alone_when_only_colors_change() {
        let mut base = StyleRefinement::default();
        base.size.width = Some(Length::Definite(px(18.0).into()));
        base.corner_radii.bottom_right = Some(px(6.0).into());

        let mut delta = StyleRefinement::default();
        delta.text.color = Some(gpui::rgb(0xffffff).into());

        apply_style_delta(&mut base, &delta, 1.0);

        assert!(base.size.width.is_some());
        assert!(base.corner_radii.bottom_right.is_some());
    }
}
