//! Modular UI components.
//!
//! Each control is a struct that implements [`gpui::RenderOnce`] and
//! [`gpui::IntoElement`] (via `#[derive(IntoElement)]`), owns its visual
//! recipe, and consumes the generic animation/effects library in
//! [`super::effects`]. Components also implement [`gpui::Styled`], so callers
//! can layer layout/spacing overrides onto them and apply any
//! `Styled + IntoElement` effect (`fade_in`, `rise_in`, `tween_element`,
//! `animate_spring`, …) to the component itself.
//!
//! Interactive state (hover, press, selected, focus, switches, segment
//! thumbs) is wired inside the component so every screen shares one
//! implementation instead of rebuilding `div` recipes at the call site.

use std::rc::Rc;

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, CursorStyle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Refineable, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, StyleRefinement, Window, div, px, relative,
};

use super::effects::{
    self, MotionHoverExt, MotionPressExt, MotionStateExt, animate_spring, spring_snappy,
    spring_smooth,
};
use super::icons::Icon;
use crate::theme::Theme;

/// Estimate the width of a short control label (CJK glyphs are ~1em, ASCII ~0.56em).
pub fn estimate_label_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|ch| {
            if ch.is_ascii() {
                font_size * 0.56
            } else {
                font_size
            }
        })
        .sum()
}

/// Apply a component's external `StyleRefinement` on top of its internal base
/// style. External overrides win, matching GPUI's fluent builder behaviour.
fn refine_style<E: Styled>(el: &mut E, style: &StyleRefinement) {
    el.style().refine(style);
}

/// A single option for [`Segmented`].
#[derive(Clone)]
pub struct SegmentedOption<T> {
    pub value: T,
    pub label: String,
}

// ---------------------------------------------------------------------------
// Switch
// ---------------------------------------------------------------------------

/// Animated pill switch. Knob travel and state colour are spring driven.
#[derive(IntoElement)]
pub struct Switch {
    theme: Theme,
    id: SharedString,
    checked: bool,
    label: SharedString,
    on_toggle: Rc<dyn Fn(bool, &mut Window, &mut App)>,
    style: StyleRefinement,
}

impl Switch {
    pub fn new(
        theme: &Theme,
        id: impl Into<SharedString>,
        checked: bool,
        label: impl Into<SharedString>,
        on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            theme: theme.clone(),
            id: id.into(),
            checked,
            label: label.into(),
            on_toggle: Rc::new(on_toggle),
            style: StyleRefinement::default(),
        }
    }

    #[allow(dead_code)]
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    #[allow(dead_code)]
    pub fn on_toggle(mut self, on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Rc::new(on_toggle);
        self
    }
}

impl Styled for Switch {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Switch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            theme,
            id,
            checked,
            label,
            on_toggle,
            style,
        } = self;
        let knob_id = SharedString::from(format!("{id}-knob"));
        let off_shadow = vec![
            BoxShadow::new(px(0.0), px(1.0), super::ha(0x000000, 0.15))
                .blur_radius(theme.s(2.0))
                .inset(),
        ];
        let mut el = div()
            .id(id.clone())
            .relative()
            .flex()
            .flex_none()
            .h(theme.s(24.0))
            .w(theme.s(42.0))
            .rounded_full()
            .bg(theme.fill_3)
            .shadow(off_shadow)
            .cursor(CursorStyle::PointingHand)
            .aria_label(label);
        refine_style(&mut el, &style);
        let el = el
            .motion_state_with_id(
                SharedString::from(format!("{id}-checked")),
                checked,
                move |s| {
                    s.bg(theme.accent).shadow(vec![
                        BoxShadow::new(px(0.0), px(1.0), super::ha(0xffffff, 0.30)).inset(),
                    ])
                },
            )
            .motion_press_with_id(SharedString::from(format!("{id}-press")), |s| {
                s.opacity(0.9)
            });
        let target = if checked {
            20.0 * theme.scale
        } else {
            2.0 * theme.scale
        };
        let knob = div()
            .absolute()
            .top(theme.s(2.0))
            .size(theme.s(20.0))
            .rounded_full()
            .bg(gpui::white())
            .shadow(vec![
                BoxShadow::new(px(0.0), px(1.0), super::ha(0x000000, 0.35))
                    .blur_radius(theme.s(4.0)),
            ]);
        let knob = animate_spring(
            knob_id,
            knob,
            spring_snappy(),
            None,
            target,
            move |el, left| el.left(px(left)),
        );
        el.child(knob)
            .on_click(move |_, window, cx| on_toggle(!checked, window, cx))
    }
}

// ---------------------------------------------------------------------------
// Segmented control
// ---------------------------------------------------------------------------

/// A cleaner segmented control where each segment paints its own thumb behind
/// its label. Every segment is given the same width (the widest label plus the
/// standard horizontal padding) so the thumb lines up with the labels even when
/// the option labels differ in length.
#[derive(IntoElement)]
pub struct Segmented<T>
where
    T: Clone + PartialEq + 'static,
{
    theme: Theme,
    id: SharedString,
    options: Vec<SegmentedOption<T>>,
    value: T,
    on_change: Rc<dyn Fn(T, &mut Window, &mut App)>,
    fill: bool,
    style: StyleRefinement,
}

impl<T> Segmented<T>
where
    T: Clone + PartialEq + 'static,
{
    pub fn new(
        theme: &Theme,
        id: impl Into<SharedString>,
        options: Vec<SegmentedOption<T>>,
        value: T,
        on_change: impl Fn(T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            theme: theme.clone(),
            id: id.into(),
            options,
            value,
            on_change: Rc::new(on_change),
            fill: false,
            style: StyleRefinement::default(),
        }
    }

    /// Stretch the control to the full width of its parent, dividing the width
    /// evenly between the options (the Svelte `w-full` segmented control).
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
}

impl<T> Styled for Segmented<T>
where
    T: Clone + PartialEq + 'static,
{
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<T> RenderOnce for Segmented<T>
where
    T: Clone + PartialEq + 'static,
{
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            theme,
            id,
            options,
            value,
            on_change,
            fill,
            style,
        } = self;
        let selected_index = options.iter().position(|o| o.value == value).unwrap_or(0);
        let count_f = options.len().max(1) as f32;

        let font_size = f32::from(theme.footnote());
        let max_label = options
            .iter()
            .map(|option| estimate_label_width(&option.label, font_size))
            .fold(0.0_f32, f32::max);
        let cell_w = max_label + 24.0 * theme.scale;
        let row_w = cell_w * count_f;

        let mut thumb_base = div()
            .absolute()
            .top(px(0.0))
            .bottom(px(0.0))
            .left(px(0.0))
            .rounded_full()
            .bg(theme.seg_thumb)
            .shadow(vec![
                BoxShadow::new(px(0.0), px(1.0), super::ha(0x000000, 0.30))
                    .blur_radius(theme.s(3.0)),
                BoxShadow::new(px(0.0), px(1.0), super::ha(0xffffff, 0.2)).inset(),
            ]);
        if fill {
            thumb_base = thumb_base.w(relative(1.0 / count_f));
        } else {
            thumb_base = thumb_base.w(px(cell_w));
        }
        let thumb = animate_spring(
            SharedString::from(format!("{id}-thumb")),
            thumb_base,
            spring_smooth(),
            None,
            selected_index as f32,
            move |el, position| {
                let clamped = position.clamp(0.0, count_f - 1.0);
                if fill {
                    el.left(relative(clamped / count_f))
                } else {
                    el.left(px(clamped * cell_w))
                }
            },
        )
        .into_any_element();

        let mut row = div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(theme.s(28.0))
            .child(thumb);
        row = if fill {
            row.w_full()
        } else {
            row.w(px(row_w))
        };
        for (index, option) in options.into_iter().enumerate() {
            let active = index == selected_index;
            let value_clone = option.value.clone();
            let on_change = on_change.clone();
            let label = option.label.clone();
            let btn = div()
                .id(SharedString::from(format!("{id}-{index}")))
                .relative()
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .items_center()
                .justify_center()
                .h_full()
                .rounded_full()
                .text_size(theme.footnote())
                .font_weight(FontWeight(500.0))
                .cursor(CursorStyle::PointingHand)
                .whitespace_nowrap()
                .on_click(move |_, window, cx| {
                    if !active {
                        on_change(value_clone.clone(), window, cx);
                    }
                });
            let btn = btn
                .text_color(theme.label_2)
                .motion_state_with_id(
                    SharedString::from(format!("{id}-segment-active-{index}")),
                    active,
                    move |s| s.text_color(theme.label),
                )
                .motion_hover_with_id(
                    SharedString::from(format!("{id}-segment-hover-{index}")),
                    move |s| {
                        if active {
                            s
                        } else {
                            s.text_color(theme.label)
                        }
                    },
                )
                .motion_press_with_id(
                    SharedString::from(format!("{id}-segment-press-{index}")),
                    |s| s.opacity(0.86),
                );
            row = row.child(btn.child(label));
        }
        let mut outer = div()
            .flex()
            .items_center()
            .p(theme.s(3.0))
            .rounded_full()
            .bg(theme.fill)
            .shadow(vec![
                BoxShadow::new(px(0.0), px(1.0), super::ha(0x000000, 0.12))
                    .blur_radius(theme.s(2.0))
                    .inset(),
            ]);
        if fill {
            outer = outer.w_full();
        }
        refine_style(&mut outer, &style);
        outer.child(row)
    }
}

// ---------------------------------------------------------------------------
// Chip
// ---------------------------------------------------------------------------

/// Pill filter chip. Can be made clickable with the builder [`Chip::on_click`].
#[derive(IntoElement)]
pub struct Chip {
    theme: Theme,
    id: SharedString,
    label: SharedString,
    selected: bool,
    md: bool,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    style: StyleRefinement,
}

impl Chip {
    pub fn new(
        theme: &Theme,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        selected: bool,
        md: bool,
    ) -> Self {
        Self {
            theme: theme.clone(),
            id: id.into(),
            label: label.into(),
            selected,
            md,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn on_click(
        mut self,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(listener));
        self
    }
}

impl Styled for Chip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Chip {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            theme,
            id,
            label,
            selected,
            md,
            on_click,
            style,
        } = self;
        let height = if md { 36.0 } else { 28.0 };
        let pad = if md { 14.0 } else { 12.0 };
        let text = if md { 12.5 } else { 11.0 };
        let unselected_bg = {
            let mut c = theme.fill;
            c.a *= 0.6;
            c
        };
        let mut el = div()
            .id(id.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(theme.s(4.0))
            .h(theme.s(height))
            .px(theme.s(pad))
            .rounded_full()
            .border_1()
            .border_color(theme.sep)
            .bg(unselected_bg)
            .text_size(theme.s(text))
            .font_weight(FontWeight(500.0))
            .text_color(theme.label_2)
            .cursor(CursorStyle::PointingHand)
            .whitespace_nowrap();
        refine_style(&mut el, &style);
        let el = el
            .motion_state_with_id(
                SharedString::from(format!("{id}-selected")),
                selected,
                move |s| {
                    s.border_color(gpui::transparent_black())
                        .bg(theme.label)
                        .text_color(theme.bg)
                },
            )
            .motion_hover_with_id(
                SharedString::from(format!("{id}-hover")),
                move |s| {
                    if selected {
                        s
                    } else {
                        s.bg(theme.fill_2).text_color(theme.label)
                    }
                },
            )
            .motion_press_with_id(SharedString::from(format!("{id}-press")), |s| {
                s.opacity(0.86)
            });
        let el = el.child(label);
        let el = if let Some(on_click) = on_click {
            el.on_click(move |event, window, cx| on_click(event, window, cx))
        } else {
            el
        };
        el
    }
}

// ---------------------------------------------------------------------------
// Spinner
// ---------------------------------------------------------------------------

/// Rotating loading spinner using the shared SVG motion helper.
#[derive(IntoElement)]
pub struct Spinner {
    theme: Theme,
    size: f32,
    style: StyleRefinement,
}

impl Spinner {
    pub fn new(theme: &Theme, size: f32) -> Self {
        Self {
            theme: theme.clone(),
            size,
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for Spinner {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Spinner {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut el = div().size(px(self.size)).child(effects::spin_svg(
            "spinner-rotation",
            Icon::Spinner.el(self.size, self.theme.label_2, false),
            1000,
        ));
        refine_style(&mut el, &self.style);
        el
    }
}

// ---------------------------------------------------------------------------
// Empty state
// ---------------------------------------------------------------------------

/// Centered empty/error state with optional glyph and extra children.
#[derive(IntoElement)]
pub struct EmptyState {
    theme: Theme,
    icon: Option<Icon>,
    title: SharedString,
    description: Option<SharedString>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl EmptyState {
    pub fn new(
        theme: &Theme,
        icon: Option<Icon>,
        title: impl Into<SharedString>,
        description: Option<impl Into<SharedString>>,
    ) -> Self {
        Self {
            theme: theme.clone(),
            icon,
            title: title.into(),
            description: description.map(Into::into),
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    /// Append an arbitrary child (e.g. a retry button) to the empty state.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl Styled for EmptyState {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            theme,
            icon,
            title,
            description,
            children,
            style,
        } = self;
        let mut root = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(theme.s(24.0))
            .py(theme.s(64.0))
            .text_center();
        refine_style(&mut root, &style);
        if let Some(icon) = icon {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(48.0))
                    .mb(theme.s(12.0))
                    .rounded_full()
                    .bg(theme.fill_2)
                    .child(icon.el(22.0 * theme.scale, theme.label_2, false)),
            );
        }
        root = root.child(
            div()
                .text_size(theme.headline())
                .font_weight(FontWeight(600.0))
                .text_color(theme.label)
                .child(title),
        );
        if let Some(desc) = description {
            root = root.child(
                div()
                    .mt(theme.s(4.0))
                    .max_w(theme.s(320.0))
                    .text_size(theme.subhead())
                    .line_height(relative(1.625))
                    .text_color(theme.label_2)
                    .child(desc),
            );
        }
        root.children(children)
    }
}

// ---------------------------------------------------------------------------
// Page title
// ---------------------------------------------------------------------------

/// Page header: title-1 line plus optional subtitle.
#[derive(IntoElement)]
pub struct PageTitle {
    theme: Theme,
    title: SharedString,
    subtitle: Option<SharedString>,
    style: StyleRefinement,
}

impl PageTitle {
    pub fn new(
        theme: &Theme,
        title: impl Into<SharedString>,
        subtitle: Option<impl Into<SharedString>>,
    ) -> Self {
        Self {
            theme: theme.clone(),
            title: title.into(),
            subtitle: subtitle.map(Into::into),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for PageTitle {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for PageTitle {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            theme,
            title,
            subtitle,
            style,
        } = self;
        let mut el = div().flex().flex_col().child(
            div()
                .text_size(theme.title_1())
                .line_height(relative(1.18))
                .font_weight(FontWeight(700.0))
                .text_color(theme.label)
                .child(title),
        );
        if let Some(subtitle) = subtitle {
            el = el.child(
                div()
                    .mt(theme.s(2.0))
                    .text_size(theme.footnote())
                    .text_color(theme.label_3)
                    .child(subtitle),
            );
        }
        refine_style(&mut el, &style);
        el
    }
}

// ---------------------------------------------------------------------------
// Settings group / row
// ---------------------------------------------------------------------------

/// Rounded card framing a page's settings groups.
#[derive(IntoElement)]
pub struct SettingsGroup {
    theme: Theme,
    title: SharedString,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl SettingsGroup {
    pub fn new(theme: &Theme, title: impl Into<SharedString>, children: Vec<AnyElement>) -> Self {
        Self {
            theme: theme.clone(),
            title: title.into(),
            children,
            style: StyleRefinement::default(),
        }
    }

    #[allow(dead_code)]
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl Styled for SettingsGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SettingsGroup {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            theme,
            title,
            children,
            style,
        } = self;
        let mut bg = theme.bg_elev;
        bg.a = 0.4;
        let mut border = theme.sep;
        border.a *= 0.6;
        let mut list = div()
            .flex()
            .flex_col()
            .rounded(theme.s(16.0))
            .border_1()
            .border_color(border)
            .bg(bg);
        for (index, child) in children.into_iter().enumerate() {
            if index == 0 {
                list = list.child(child);
            } else {
                list = list.child(div().border_t_1().border_color(border).child(child));
            }
        }
        let mut el = div()
            .flex()
            .flex_col()
            .mb(theme.s(20.0))
            .child(
                div()
                    .mb(theme.s(6.0))
                    .px(theme.s(4.0))
                    .text_size(theme.footnote())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.label_3)
                    .child(title),
            )
            .child(list);
        refine_style(&mut el, &style);
        el
    }
}

/// A settings row with label, optional description and trailing control.
#[derive(IntoElement)]
pub struct SettingsRow {
    theme: Theme,
    label: SharedString,
    description: Option<SharedString>,
    trailing: Option<AnyElement>,
    style: StyleRefinement,
}

impl SettingsRow {
    pub fn new(
        theme: &Theme,
        label: impl Into<SharedString>,
        description: Option<impl Into<SharedString>>,
        trailing: Option<AnyElement>,
    ) -> Self {
        Self {
            theme: theme.clone(),
            label: label.into(),
            description: description.map(Into::into),
            trailing,
            style: StyleRefinement::default(),
        }
    }

    #[allow(dead_code)]
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }
}

impl Styled for SettingsRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SettingsRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            theme,
            label,
            description,
            trailing,
            style,
        } = self;
        let mut root = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.s(16.0))
            .min_h(theme.s(44.0))
            .px(theme.s(16.0))
            .py(theme.s(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_size(theme.body())
                            .text_color(theme.label)
                            .child(label),
                    )
                    .children(description.map(|desc| {
                        div()
                            .mt(theme.s(2.0))
                            .truncate()
                            .text_size(theme.footnote())
                            .line_height(relative(1.3))
                            .text_color(theme.label_3)
                            .child(desc)
                    })),
            );
        if let Some(trailing) = trailing {
            root = root.child(div().flex_none().ml_auto().child(trailing));
        }
        refine_style(&mut root, &style);
        root
    }
}

