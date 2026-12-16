//! The application shell: floating glass sidebar, top toolbar, compact bottom
//! tab bar. Mirrors the Svelte layout's materials and geometry.

use gpui::{
    AnyElement, Context, FontWeight, Hsla, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::app::{LibraryTab, NeoApp, Route};
use crate::ui::icons::Icon;
use crate::ui::{MotionFocusExt, MotionHoverExt, MotionPressExt, MotionStateExt, TweenExt};

impl NeoApp {
    pub fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let route = self.route;
        let lib_tab = self.library.tab;
        let window_maximized = self.window_maximized;
        let pins = self.pins();
        let resume = self
            .library
            .history
            .iter()
            .find(|h| h.source != "bangumi")
            .cloned();

        let sidebar_open = self.sidebar_open;
        let sidebar_anim_id = SharedString::from(format!(
            "sidebar-{}-{}",
            if sidebar_open { "open" } else { "closed" },
            self.sidebar_anim_gen
        ));
        let full_w = 232.0 * theme.scale;
        let edge_gap = 8.0 * theme.scale;
        let mut panel = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .min_w(px(0.0))
            .h(px((self.height - 16.0 * theme.scale).max(120.0)))
            .my(theme.s(8.0))
            .rounded(theme.s(18.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone())
                    .blur_radius(px(0.0))
                    .inset(),
                gpui::BoxShadow::new(px(0.0), px(10.0), theme.glass_shadow.clone())
                    .blur_radius(theme.s(40.0)),
            ])
            .overflow_hidden()
            .tween_direction(
                sidebar_anim_id,
                sidebar_open,
                240,
                crate::ui::ease_standard,
                move |el, t| {
                    el.w(px(full_w * t))
                        .ml(px(edge_gap * t))
                        .mr(px(edge_gap * t))
                        .opacity(t.clamp(0.0, 1.0))
                },
            );

        // Traffic lights strip (Windows/Linux custom chrome parity with Tauri).
        let show_lights = !self.settings.use_system_decorations
            && cfg!(any(target_os = "linux", target_os = "windows"));
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .h(theme.s(if show_lights { 44.0 } else { 10.0 }))
                .px(theme.s(16.0))
                .flex_none()
                .children(show_lights.then(|| traffic_lights(&theme, window_maximized, cx)))
                .child(div().id("sidebar-drag").flex_1().h_full().on_mouse_down(
                    gpui::MouseButton::Left,
                    |_, window, _| {
                        window.start_window_move();
                    },
                )),
        );

        let mut nav = div()
            .id("sidebar-nav")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(theme.s(10.0))
            .pt(theme.s(4.0))
            .pb(theme.s(12.0));

        nav = nav.child(section_label(&theme, "发现"));
        for (label, icon, target) in [
            ("首页", Icon::House, Route::Home),
            ("浏览", Icon::Compass, Route::Browse),
            ("搜索", Icon::Search, Route::Search),
        ] {
            let active = route == target;
            let item_id = SharedString::from(format!("nav-{}", label));
            let icon_from = theme.label_3;
            let icon_to = theme.accent_text;
            let icon_el = crate::ui::effects::animate_bool(
                SharedString::from(format!("{item_id}-icon")),
                active,
                icon.el(16.0 * theme.scale, icon_from, active),
                crate::ui::effects::spring_snappy(),
                move |el, t| el.text_color(crate::ui::effects::blend_hsla(icon_from, icon_to, t)),
            );
            let item = div()
                .id(item_id.clone())
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .h(theme.s(32.0))
                .px(theme.s(10.0))
                .rounded(theme.s(8.0))
                .text_size(theme.body())
                .cursor_pointer()
                .bg(theme.hx_transparent())
                .text_color(theme.label_2)
                .motion_state_with_id(
                    SharedString::from(format!("{item_id}-active")),
                    active,
                    move |s| {
                        s.bg(theme.accent_soft)
                            .text_color(theme.accent_text)
                            .font_weight(FontWeight(500.0))
                    },
                )
                .motion_hover_with_id(SharedString::from(format!("{item_id}-hover")), move |s| {
                    if active {
                        s
                    } else {
                        s.bg(theme.fill).text_color(theme.label)
                    }
                })
                .motion_press_with_id(SharedString::from(format!("{item_id}-press")), |s| {
                    s.opacity(0.86)
                })
                .child(icon_el)
                .child(div().truncate().child(label.to_owned()))
                .on_click(cx.listener(move |this, _, _, cx| this.navigate(target, cx)));
            nav = nav.child(item);
        }

        nav = nav.child(div().h(theme.s(16.0)));
        nav = nav.child(section_label(&theme, "片库"));
        for (label, icon, tab) in [
            ("收藏", Icon::Heart, LibraryTab::Favourites),
            ("历史", Icon::History, LibraryTab::History),
            ("下载", Icon::Download, LibraryTab::Downloads),
        ] {
            let active = route == Route::Library && lib_tab == tab;
            let item_id = SharedString::from(format!("nav-lib-{}", label));
            let icon_from = theme.label_3;
            let icon_to = theme.accent_text;
            let icon_el = crate::ui::effects::animate_bool(
                SharedString::from(format!("{item_id}-icon")),
                active,
                icon.el(16.0 * theme.scale, icon_from, active),
                crate::ui::effects::spring_snappy(),
                move |el, t| el.text_color(crate::ui::effects::blend_hsla(icon_from, icon_to, t)),
            );
            let item = div()
                .id(item_id.clone())
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .h(theme.s(32.0))
                .px(theme.s(10.0))
                .rounded(theme.s(8.0))
                .text_size(theme.body())
                .cursor_pointer()
                .bg(theme.hx_transparent())
                .text_color(theme.label_2)
                .motion_state_with_id(
                    SharedString::from(format!("{item_id}-active")),
                    active,
                    move |s| {
                        s.bg(theme.accent_soft)
                            .text_color(theme.accent_text)
                            .font_weight(FontWeight(500.0))
                    },
                )
                .motion_hover_with_id(SharedString::from(format!("{item_id}-hover")), move |s| {
                    if active {
                        s
                    } else {
                        s.bg(theme.fill).text_color(theme.label)
                    }
                })
                .motion_press_with_id(SharedString::from(format!("{item_id}-press")), |s| {
                    s.opacity(0.86)
                })
                .child(icon_el)
                .child(div().truncate().child(label.to_owned()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.library.tab = tab;
                    this.navigate(Route::Library, cx);
                }));
            nav = nav.child(item);
        }

        if !pins.is_empty() {
            nav = nav.child(div().h(theme.s(16.0)));
            nav = nav.child(section_label(&theme, "筛选"));
            for pin in pins {
                let query = pin.query.clone();
                let id = pin.id.clone();
                let label = pin.label.clone();
                let active = route == Route::Browse && self.browse_query_string() == pin.query;
                let pin_id = SharedString::from(format!("pin-{id}"));
                let icon_from = theme.label_3;
                let icon_to = theme.accent_text;
                let pin_icon = crate::ui::effects::animate_bool(
                    SharedString::from(format!("{pin_id}-icon")),
                    active,
                    Icon::Filter.el(16.0 * theme.scale, icon_from, active),
                    crate::ui::effects::spring_snappy(),
                    move |el, t| {
                        el.text_color(crate::ui::effects::blend_hsla(icon_from, icon_to, t))
                    },
                );
                nav = nav.child(
                    div()
                        .id(pin_id.clone())
                        .flex()
                        .items_center()
                        .gap(theme.s(8.0))
                        .h(theme.s(32.0))
                        .px(theme.s(10.0))
                        .rounded(theme.s(8.0))
                        .text_size(theme.body())
                        .cursor_pointer()
                        .motion_press_with_id(SharedString::from(format!("{pin_id}-press")), |s| {
                            s.opacity(0.86)
                        })
                        .text_color(theme.label_2)
                        .bg(theme.hx_transparent())
                        .motion_state_with_id(
                            SharedString::from(format!("{pin_id}-active")),
                            active,
                            move |s| s.bg(theme.accent_soft).text_color(theme.accent_text),
                        )
                        .child(pin_icon)
                        .child(div().flex_1().truncate().child(label.clone()))
                        .child(
                            div()
                                .id(SharedString::from(format!("pin-x-{}", id)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(theme.s(20.0))
                                .rounded(theme.s(6.0))
                                .text_color(theme.label_3)
                                .cursor_pointer()
                                .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let mut pins = this.pins();
                                    pins.retain(|p| p.id != id);
                                    this.user.pins.save(pins);
                                    cx.stop_propagation();
                                    cx.notify();
                                }))
                                .child(Icon::Close.el(10.0 * theme.scale, theme.label_3, false)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_browse_query(&query, cx);
                        })),
                );
            }
        }

        panel = panel.child(nav);

        // Bottom: resume card + settings link
        let mut footer = div()
            .flex()
            .flex_col()
            .gap(theme.s(6.0))
            .px(theme.s(10.0))
            .pb(theme.s(12.0))
            .flex_none();
        if let Some(item) = resume {
            let history_item = item.clone();
            footer = footer.child(
                div()
                    .id("sidebar-resume")
                    .flex()
                    .items_center()
                    .gap(theme.s(8.0))
                    .p(theme.s(8.0))
                    .rounded(theme.s(12.0))
                    .border_1()
                    .border_color(theme.sep)
                    .bg(theme.fill)
                    .cursor_pointer()
                    .motion_hover(|s| s.bg(theme.fill_2))
                    .motion_press(|s| s.opacity(0.86))
                    .child(
                        div()
                            .w(theme.s(28.0))
                            .h(theme.s(42.0))
                            .rounded(theme.s(4.0))
                            .bg(theme.fill_2)
                            .child(self.image_element_rounded(
                                item.cover.as_deref().unwrap_or(""),
                                Some("https://movie.douban.com/"),
                                Some(theme.s(4.0)),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_size(theme.caption())
                                    .text_color(theme.label_3)
                                    .truncate()
                                    .child(format!(
                                        "继续观看{}{}",
                                        item.episode
                                            .as_deref()
                                            .map(|e| format!(" · {e}"))
                                            .unwrap_or_default(),
                                        item.position
                                            .filter(|p| *p >= 3.0)
                                            .map(|p| format!(
                                                " · {}",
                                                crate::api::format_playback_time(p)
                                            ))
                                            .unwrap_or_default()
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(theme.footnote())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label)
                                    .truncate()
                                    .child(item.title.clone()),
                            ),
                    )
                    .child(Icon::Play.el(11.0 * theme.scale, theme.label_3, true))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_player_from_history(history_item.clone(), cx);
                    })),
            );
        }
        let settings_active = route == Route::Settings;
        let icon_from = theme.label_3;
        let icon_to = theme.accent_text;
        let settings_icon = crate::ui::effects::animate_bool(
            "nav-settings-icon",
            settings_active,
            Icon::Settings.el(16.0 * theme.scale, icon_from, settings_active),
            crate::ui::effects::spring_snappy(),
            move |el, t| el.text_color(crate::ui::effects::blend_hsla(icon_from, icon_to, t)),
        );
        let settings_item = div()
            .id("nav-settings")
            .flex()
            .items_center()
            .gap(theme.s(8.0))
            .h(theme.s(32.0))
            .px(theme.s(10.0))
            .rounded(theme.s(8.0))
            .text_size(theme.body())
            .cursor_pointer()
            .bg(theme.hx_transparent())
            .text_color(theme.label_2)
            .motion_state_with_id("nav-settings-active", settings_active, move |s| {
                s.bg(theme.accent_soft)
                    .text_color(theme.accent_text)
                    .font_weight(FontWeight(500.0))
            })
            .motion_hover_with_id("nav-settings-hover", move |s| {
                if settings_active {
                    s
                } else {
                    s.bg(theme.fill).text_color(theme.label)
                }
            })
            .motion_press_with_id("nav-settings-press", |s| s.opacity(0.86))
            .child(settings_icon)
            .child("设置")
            .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Settings, cx)));
        footer = footer.child(settings_item);
        panel = panel.child(footer);

        panel.into_any_element()
    }

    pub fn render_toolbar(
        &mut self,
        narrow: bool,
        _sidebar_visible: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let can_back = !self.nav_back.is_empty();
        let can_forward = !self.nav_forward.is_empty();

        let mut bar = div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .h(theme.s(56.0))
            .flex()
            .items_center()
            .gap(theme.s(10.0))
            .px(theme.s(8.0))
            .occlude();

        let mut left = div().flex().items_center().gap(theme.s(8.0));
        if !narrow {
            left = left.child(
                div()
                    .id("sidebar-toggle")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(28.0))
                    .rounded_full()
                    .bg(theme.glass)
                    .border_1()
                    .border_color(theme.glass_line)
                    .text_color(theme.label_2)
                    .cursor_pointer()
                    .motion_hover(|s| s.text_color(theme.label).bg(theme.glass_strong))
                    .motion_press(|s| s.opacity(0.85))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
                    .child(Icon::SidebarSimple.el(16.0 * theme.scale, theme.label_2, false)),
            );
        }
        if !narrow && self.width >= 1024.0 {
            let mut hist = div()
                .flex()
                .items_center()
                .h(theme.s(28.0))
                .rounded_full()
                .bg(theme.glass)
                .border_1()
                .border_color(theme.glass_line);
            let back_from = theme.label_4;
            let back_to = theme.label_2;
            let back_icon = crate::ui::effects::animate_bool(
                "nav-back-icon",
                can_back,
                Icon::CaretLeft.el(13.0 * theme.scale, back_from, false),
                crate::ui::effects::spring_snappy(),
                move |el, t| el.text_color(crate::ui::effects::blend_hsla(back_from, back_to, t)),
            );
            hist = hist.child(
                div()
                    .id("nav-back")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(theme.s(28.0))
                    .h_full()
                    .rounded_l_full()
                    .cursor_pointer()
                    .text_color(theme.label_4)
                    .motion_state_with_id("nav-back-enabled", can_back, move |s| {
                        s.text_color(theme.label_2)
                    })
                    .motion_press_with_id("nav-back-press", |s| s.opacity(0.85))
                    .motion_hover_with_id("nav-back-hover", move |s| s.bg(theme.fill_2))
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)))
                    .child(back_icon),
            );
            hist = hist.child(div().w(px(1.0)).h(theme.s(20.0)).bg(theme.sep));
            let forward_from = theme.label_4;
            let forward_to = theme.label_2;
            let forward_icon = crate::ui::effects::animate_bool(
                "nav-forward-icon",
                can_forward,
                Icon::CaretRight.el(13.0 * theme.scale, forward_from, false),
                crate::ui::effects::spring_snappy(),
                move |el, t| {
                    el.text_color(crate::ui::effects::blend_hsla(forward_from, forward_to, t))
                },
            );
            hist = hist.child(
                div()
                    .id("nav-forward")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(theme.s(28.0))
                    .h_full()
                    .rounded_r_full()
                    .cursor_pointer()
                    .text_color(theme.label_4)
                    .motion_state_with_id("nav-forward-enabled", can_forward, move |s| {
                        s.text_color(theme.label_2)
                    })
                    .motion_press_with_id("nav-forward-press", |s| s.opacity(0.85))
                    .motion_hover_with_id("nav-forward-hover", move |s| s.bg(theme.fill_2))
                    .on_click(cx.listener(|this, _, _, cx| this.go_forward(cx)))
                    .child(forward_icon),
            );
            left = left.child(hist);
        }
        bar = bar.child(left);
        bar = bar.child(div().id("toolbar-drag").flex_1().h_full().on_mouse_down(
            gpui::MouseButton::Left,
            |_, window, _| {
                window.start_window_move();
            },
        ));

        let mut right = div().flex().items_center().gap(theme.s(6.0));
        if !narrow {
            right = right.child(self.search_field(false, cx));
        } else {
            right = right.child(
                div()
                    .id("mobile-search-toggle")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(36.0))
                    .rounded_full()
                    .bg(theme.glass)
                    .border_1()
                    .border_color(theme.glass_line)
                    .cursor_pointer()
                    .motion_press(|s| s.opacity(0.85))
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Search, cx)))
                    .child(Icon::Search.el(18.0 * theme.scale, theme.label_2, false)),
            );
        }
        let settings_size = if narrow { 36.0 } else { 28.0 };
        let settings_icon = if narrow { 18.0 } else { 16.0 };
        right = right.child(
            div()
                .id("toolbar-settings")
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(settings_size))
                .rounded_full()
                .bg(theme.glass)
                .border_1()
                .border_color(theme.glass_line)
                .text_color(theme.label_2)
                .cursor_pointer()
                .motion_state_with_id(
                    "toolbar-settings-active",
                    self.route == Route::Settings,
                    move |s| s.text_color(theme.label),
                )
                .motion_hover_with_id("toolbar-settings-hover", move |s| {
                    s.bg(theme.glass_strong).text_color(theme.label)
                })
                .motion_press_with_id("toolbar-settings-press", |s| s.opacity(0.85))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Settings, cx)))
                .child({
                    let active = self.route == Route::Settings;
                    let icon_from = theme.label_2;
                    let icon_to = theme.label;
                    crate::ui::effects::animate_bool(
                        "toolbar-settings-icon",
                        active,
                        Icon::Settings.el(settings_icon * theme.scale, icon_from, true),
                        crate::ui::effects::spring_snappy(),
                        move |el, t| {
                            el.text_color(crate::ui::effects::blend_hsla(icon_from, icon_to, t))
                        },
                    )
                }),
        );
        bar = bar.child(right);
        bar.into_any_element()
    }

    /// Toolbar and page search capsule. `large` is the 36px page variant.
    pub fn search_field(&mut self, large: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let height = if large { 36.0 } else { 28.0 };
        let value = if large {
            self.search.query.clone()
        } else {
            self.toolbar_search.read(cx).value().to_owned()
        };
        let clear_target = if large {
            self.search_input.clone()
        } else {
            self.toolbar_search.clone()
        };
        let input_focus = clear_target.read(cx).focus_handle_clone();

        if large {
            let placeholder = if self.search.tab_anime {
                "番剧名，中文或日文"
            } else {
                "片名、剧名或关键词"
            };
            let right_pad = theme.s(if value.is_empty() { 10.0 } else { 31.0 });
            self.search_input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, cx);
                input.set_right_pad(right_pad);
            });
        } else {
            let right_pad = theme.s(if value.is_empty() { 10.0 } else { 27.0 });
            self.toolbar_search
                .update(cx, |input, _cx| input.set_right_pad(right_pad));
        }

        let mut field = div()
            .id(if large {
                "search-field-large"
            } else {
                "search-field-small"
            })
            .relative()
            .flex()
            .items_center()
            .h(theme.s(height))
            .rounded_full()
            .bg(theme.fill)
            .border_1()
            .border_color(theme.sep_strong)
            .track_focus(&input_focus)
            .motion_hover(|s| s.bg(theme.fill_2))
            .motion_focus(input_focus.clone(), |s| {
                s.bg(theme.bg_elev).border_color(theme.accent).shadow(vec![
                    gpui::BoxShadow::new(px(0.0), px(0.0), theme.accent_soft)
                        .blur_radius(px(0.0))
                        .spread_radius(theme.s(3.0)),
                ])
            });
        field = if large {
            field.w_full().max_w(theme.s(512.0))
        } else {
            field.w(theme.s(190.0))
        };
        field
            .child(
                div()
                    .absolute()
                    .left(if large { theme.s(10.0) } else { theme.s(7.0) })
                    .top(theme.s(if large { 11.0 } else { 8.0 }))
                    .child(Icon::Search.el(
                        (if large { 14.0 } else { 12.0 }) * theme.scale,
                        theme.label_3,
                        false,
                    )),
            )
            .child(if large {
                self.search_input.clone().into_any_element()
            } else {
                self.toolbar_search.clone().into_any_element()
            })
            .children((!value.is_empty()).then(|| {
                div()
                    .id(if large { "search-clear-large" } else { "search-clear-small" })
                    .absolute()
                    .right(if large { theme.s(9.0) } else { theme.s(5.0) })
                    .top(if large { theme.s(9.0) } else { theme.s(5.0) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(18.0))
                    .rounded_full()
                    .bg(theme.fill_3)
                    .text_color(theme.label_2)
                    .motion_hover(|s| s.text_color(theme.label))
                    .motion_press(|s| s.opacity(0.85))
                    .cursor_pointer()
                    .aria_label("清除搜索")
                    .on_click(move |_, window, cx| {
                        let _ = clear_target.update(cx, |input, cx| input.clear(window, cx));
                        let handle = clear_target.read(cx).focus_handle_clone();
                        handle.focus(window, cx);
                    })
                    .child(Icon::Close.el(8.0 * theme.scale, theme.label_2, false))
            }))
            .into_any_element()
    }

    pub fn render_tab_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let route = self.route;
        let tabs = [
            ("首页", Icon::House, Route::Home),
            ("浏览", Icon::Compass, Route::Browse),
            ("搜索", Icon::Search, Route::Search),
            ("片库", Icon::Heart, Route::Library),
        ];
        let active_index = tabs.iter().position(|(_, _, target)| *target == route);
        let scale = theme.scale;
        let gap = 4.0 * scale;
        let pad = 6.0 * scale;
        // Match the Svelte compact nav: width min(34rem, calc(100% - 1.5rem)).
        let capsule_w = (self.width - 24.0 * scale).clamp(260.0 * scale, 544.0 * scale);
        let tab_w = ((capsule_w - 2.0 * pad - 2.0 - gap * 3.0) / 4.0).max(44.0 * scale);
        let mut capsule = div()
            .relative()
            .flex()
            .items_center()
            .gap(theme.s(4.0))
            .p(theme.s(6.0))
            .w(px(capsule_w))
            .rounded_full()
            .bg(theme.glass_strong)
            .border_1()
            .border_color(crate::ui::effects::glass_border(
                &theme,
                crate::ui::effects::GlassTier::TabBar,
            ))
            .shadow(crate::ui::effects::glass_shadow(
                &theme,
                crate::ui::effects::GlassTier::TabBar,
            ))
            .occlude();
        // Specular crown from the shared liquid-glass recipe.
        let mut sheen_overlay = crate::ui::effects::glass_specular_overlay(
            &theme,
            crate::ui::effects::GlassTier::TabBar,
        );
        sheen_overlay = sheen_overlay.h(relative(0.56));
        capsule = capsule.child(sheen_overlay);
        // Sliding selection plate, matching the compact nav's animated pill.
        let pill_base = div()
            .absolute()
            .top(px(pad))
            .bottom(px(pad))
            .left(px(pad))
            .w(px(tab_w))
            .rounded_full()
            .bg(theme.fill_3)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(1.0), crate::ui::ha(0x000000, 0.24))
                    .blur_radius(theme.s(3.0)),
                gpui::BoxShadow::new(px(0.0), px(1.0), crate::ui::ha(0xffffff, 0.18)).inset(),
            ]);
        let pill_target = active_index.map(|i| i as f32).unwrap_or(-1.0);
        let pill = crate::ui::effects::animate_spring(
            SharedString::from("tab-bar-pill"),
            pill_base,
            crate::ui::effects::spring_snappy(),
            None,
            pill_target,
            move |el, position| {
                let left = pad + position.clamp(0.0, 3.0) * (tab_w + gap);
                el.left(px(left)).opacity((position + 1.0).clamp(0.0, 1.0))
            },
        );
        capsule = capsule.child(pill);
        for (index, (label, icon, target)) in tabs.into_iter().enumerate() {
            let active = active_index == Some(index);
            let tab_id = SharedString::from(format!("tab-{index}"));
            let icon_from = theme.label_2;
            let icon_to = theme.accent_text;
            let icon_el = crate::ui::effects::animate_bool(
                SharedString::from(format!("{tab_id}-icon")),
                active,
                icon.el(20.0 * scale, icon_from, active),
                crate::ui::effects::spring_snappy(),
                move |el, t| el.text_color(crate::ui::effects::blend_hsla(icon_from, icon_to, t)),
            );
            capsule = capsule.child(
                div()
                    .id(tab_id.clone())
                    .relative()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(3.0))
                    .flex_1()
                    .min_w(px(0.0))
                    .h(theme.s(48.0))
                    .rounded_full()
                    .cursor_pointer()
                    .text_color(theme.label_2)
                    .motion_state_with_id(
                        SharedString::from(format!("{tab_id}-active")),
                        active,
                        move |s| s.text_color(theme.label),
                    )
                    .motion_hover_with_id(SharedString::from(format!("{tab_id}-hover")), move |s| {
                        if active { s } else { s.text_color(theme.label) }
                    })
                    .motion_press_with_id(SharedString::from(format!("{tab_id}-press")), |s| {
                        s.opacity(0.86)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.navigate(target, cx)))
                    .child(icon_el)
                    .child(
                        div()
                            .text_size(theme.caption())
                            .font_weight(FontWeight(500.0))
                            .child(label),
                    ),
            );
        }
        div()
            .absolute()
            .bottom(theme.s(14.0))
            .left(px(0.0))
            .right(px(0.0))
            .flex()
            .justify_center()
            .child(capsule)
            .into_any_element()
    }
}

fn section_label(theme: &crate::theme::Theme, label: &str) -> impl IntoElement {
    div()
        .mb(theme.s(4.0))
        .px(theme.s(8.0))
        .text_size(theme.footnote())
        .font_weight(FontWeight(600.0))
        .text_color(theme.label_3)
        .child(label.to_owned())
}

const LIGHT_CLOSE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none"><path d="M3.2 3.2l5.6 5.6M8.8 3.2l-5.6 5.6" stroke="#000" stroke-width="1.5" stroke-linecap="round"/></svg>"##;
const LIGHT_MIN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none"><path d="M2.6 6h6.8" stroke="#000" stroke-width="1.5" stroke-linecap="round"/></svg>"##;
const LIGHT_ZOOM_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none"><path d="M3 9V6.2M3 9h2.8M9 3V5.8M9 3H6.2" stroke="#000" stroke-width="1.4" stroke-linecap="round"/></svg>"##;

fn traffic_light_glyph(
    svg: &'static str,
    color: Hsla,
    group: &'static str,
    scale: f32,
) -> impl IntoElement {
    let glyph = gpui::svg()
        .data(svg.as_bytes())
        .size(px(7.0 * scale))
        .text_color(color)
        .opacity(0.0);
    crate::ui::effects::group_hover_animate(
        SharedString::from(format!("traffic-glyph-{group}")),
        group,
        glyph,
        crate::ui::effects::SPRING_SNAPPY,
        move |el, t| el.opacity(t),
    )
}

fn traffic_lights(
    theme: &crate::theme::Theme,
    maximized: bool,
    cx: &mut Context<NeoApp>,
) -> impl IntoElement {
    let close_normal = crate::ui::hx(0xff5f57);
    let close_hover = crate::ui::hx(0xff6e66);
    let min_normal = crate::ui::hx(0xfebc2e);
    let min_hover = crate::ui::hx(0xfec84a);
    let zoom_normal = crate::ui::hx(0x28c840);
    let zoom_hover = crate::ui::hx(0x3bd156);
    div()
        .flex()
        .items_center()
        .gap(theme.s(8.0))
        .child(
            div()
                .id("light-close")
                .group("light-close")
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(12.0))
                .rounded_full()
                .bg(close_normal)
                .cursor_pointer()
                .motion_hover(move |s| s.bg(close_hover))
                .motion_press(|s| s.opacity(0.85))
                .aria_label("关闭窗口")
                .on_click(|_, window, _| window.remove_window())
                .child(traffic_light_glyph(
                    LIGHT_CLOSE_SVG,
                    crate::ui::hx(0x4c0000),
                    "light-close",
                    theme.scale,
                ))
                .bind_hover_group("light-close"),
        )
        .child(
            div()
                .id("light-min")
                .group("light-min")
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(12.0))
                .rounded_full()
                .bg(min_normal)
                .cursor_pointer()
                .motion_hover(move |s| s.bg(min_hover))
                .motion_press(|s| s.opacity(0.85))
                .aria_label("最小化窗口")
                .on_click(|_, window, _| window.minimize_window())
                .child(traffic_light_glyph(
                    LIGHT_MIN_SVG,
                    crate::ui::hx(0x5a3a00),
                    "light-min",
                    theme.scale,
                ))
                .bind_hover_group("light-min"),
        )
        .child(
            div()
                .id("light-zoom")
                .group("light-zoom")
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(12.0))
                .rounded_full()
                .bg(zoom_normal)
                .cursor_pointer()
                .motion_hover(move |s| s.bg(zoom_hover))
                .motion_press(|s| s.opacity(0.85))
                .aria_label(if maximized {
                    "还原窗口"
                } else {
                    "最大化窗口"
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    window.zoom_window();
                    this.window_maximized = !this.window_maximized;
                    cx.notify();
                }))
                .child(traffic_light_glyph(
                    LIGHT_ZOOM_SVG,
                    crate::ui::hx(0x0a4300),
                    "light-zoom",
                    theme.scale,
                ))
                .bind_hover_group("light-zoom"),
        )
}

impl crate::theme::Theme {
    pub fn hx_transparent(&self) -> Hsla {
        let mut c: Hsla = gpui::rgb(0x000000).into();
        c.a = 0.0;
        c
    }
}
