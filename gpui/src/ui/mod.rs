//! Design-system primitives, rebuilt as modular GPUI components.
//!
//! Geometry, type ramp and colours mirror `DESIGN.md` and the original Svelte
//! primitives. Reusable controls live in [`components`] as structs that
//! implement `RenderOnce` + `IntoElement` + `Styled` and consume the general
//! animation/effects library in [`effects`].
//!
//! The free functions at the bottom are thin constructors kept for the call
//! sites that predate the struct components; new code can construct the
//! structs directly (`Switch::new(...)`, `Segmented::new(...)`, …).

pub mod components;
pub mod effects;
pub mod icons;

use gpui::{AnyElement, App, SharedString, Window};

use crate::theme::Theme;

pub use components::{
    Chip, EmptyState, PageTitle, Segmented, SegmentedOption, SettingsGroup, SettingsRow, Spinner,
    Switch, estimate_label_width,
};
pub use effects::{
    MotionFocusExt, MotionGroupHoverExt, MotionHoverExt, MotionPressExt, MotionStateExt, TweenExt,
};
// Keep the historical shorthand paths (`crate::ui::fade_in`, `pulse`, …) working
// now that every animation helper lives in `ui::effects`.
pub use effects::*;
use icons::Icon;

pub fn hx(hex: u32) -> gpui::Hsla {
    gpui::rgb(hex).into()
}

pub fn ha(hex: u32, alpha: f32) -> gpui::Hsla {
    let mut c: gpui::Hsla = gpui::rgb(hex).into();
    c.a = alpha;
    c
}

pub fn chip(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    md: bool,
) -> Chip {
    Chip::new(theme, id, label, selected, md)
}

pub fn segmented<T: Clone + PartialEq + 'static>(
    theme: &Theme,
    id: impl Into<SharedString>,
    options: Vec<SegmentedOption<T>>,
    value: T,
    on_change: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Segmented<T> {
    Segmented::new(theme, id, options, value, on_change)
}

pub fn switch(
    theme: &Theme,
    id: impl Into<SharedString>,
    checked: bool,
    label: impl Into<SharedString>,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Switch {
    Switch::new(theme, id, checked, label, on_toggle)
}

pub fn spinner(theme: &Theme, size: f32) -> Spinner {
    Spinner::new(theme, size)
}

pub fn empty_state(
    theme: &Theme,
    icon: Option<Icon>,
    title: &str,
    description: Option<&str>,
) -> EmptyState {
    EmptyState::new(theme, icon, title, description.map(str::to_owned))
}

pub fn page_title(theme: &Theme, title: &str, subtitle: Option<&str>) -> PageTitle {
    PageTitle::new(theme, title, subtitle.map(str::to_owned))
}

pub fn settings_group(theme: &Theme, title: &str, children: Vec<AnyElement>) -> SettingsGroup {
    SettingsGroup::new(theme, title, children)
}

pub fn settings_row(
    theme: &Theme,
    label: &str,
    description: Option<&str>,
    trailing: Option<AnyElement>,
) -> SettingsRow {
    SettingsRow::new(theme, label, description.map(str::to_owned), trailing)
}
