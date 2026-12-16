//! Home billboard: the one cinematic surface, spending a poster's colour over
//! the whole panel behind a scrim, with the title, meta, actions and a hand of
//! up-next posters.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, BoxShadow, Context, CursorStyle, FontFeatures, FontWeight, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
    svg,
};

use crate::app::NeoApp;
use crate::components::cached_image::{cover_image, want_image};
use crate::screens::home::support::{
    self, SPRING_150, SPRING_320, SPRING_460, SPRING_620, brightness, elevation_float,
    elevation_panel, glass_shadow,
};
use crate::theme::Theme;
use crate::ui::effects::{animate_spring, group_hover_svg_translate_x};
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionPressExt};

pub struct BillboardData {
    pub id: String,
    pub title: String,
    pub cover: String,
    pub score_label: String,
    pub meta: String,
    pub credits: String,
    pub info_line: String,
    pub up_next: Vec<(String, String, String)>,
    pub favourited: bool,
    pub extra_label: Option<String>,
    pub referer: Option<String>,
}

const SQUARES_FOUR_REGULAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="currentColor"><rect width="256" height="256" fill="none"/><path d="M104,40H56A16,16,0,0,0,40,56v48a16,16,0,0,0,16,16h48a16,16,0,0,0,16-16V56A16,16,0,0,0,104,40Zm0,64H56V56h48v48Zm96-64H152a16,16,0,0,0-16,16v48a16,16,0,0,0,16,16h48a16,16,0,0,0,16-16V56A16,16,0,0,0,200,40Zm0,64H152V56h48v48Zm-96,32H56a16,16,0,0,0-16,16v48a16,16,0,0,0,16,16h48a16,16,0,0,0,16-16V152A16,16,0,0,0,104,136Zm0,64H56V152h48v48Zm96-64H152a16,16,0,0,0-16,16v48a16,16,0,0,0,16,16h48a16,16,0,0,0,16-16V152A16,16,0,0,0,200,136Zm0,64H152V152h48v48Z"/></svg>"##;

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_shadows(base: &[BoxShadow], hover: &[BoxShadow], t: f32) -> Vec<BoxShadow> {
    base.iter()
        .zip(hover.iter())
        .map(|(a, b)| {
            let mut out = a.clone();
            out.color.a = lerp(a.color.a, b.color.a, t);
            out.offset.x = px(lerp(f32::from(a.offset.x), f32::from(b.offset.x), t));
            out.offset.y = px(lerp(f32::from(a.offset.y), f32::from(b.offset.y), t));
            out.blur_radius = px(lerp(f32::from(a.blur_radius), f32::from(b.blur_radius), t));
            out.spread_radius = px(lerp(
                f32::from(a.spread_radius),
                f32::from(b.spread_radius),
                t,
            ));
            out
        })
        .collect()
}

impl NeoApp {
    pub fn billboard(
        &mut self,
        data: BillboardData,
        on_play: impl Fn(&mut NeoApp, &mut Context<NeoApp>) + 'static,
        on_fav: impl Fn(&mut NeoApp, &mut Context<NeoApp>) + 'static,
        on_extra: Option<Box<dyn Fn(&mut NeoApp, &mut Context<NeoApp>)>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let low_perf = self.settings.lean_effects();
        let on_play = Rc::new(on_play);
        let referer = data.referer.clone();
        want_image(&self.images, cx, &data.cover, referer.as_deref());
        for (_, _, cover) in &data.up_next {
            want_image(&self.images, cx, cover, referer.as_deref());
        }

        let is_phone = self.width < 640.0;
        let is_lg = self.width >= 1024.0;
        let is_xl = self.width >= 1280.0;
        let panel_h = if is_xl {
            384.0
        } else if is_phone {
            208.0
        } else {
            240.0
        };
        let poster_w_small = if self.width >= 1024.0 {
            176.0
        } else if self.width >= 640.0 {
            144.0
        } else {
            128.0
        };
        let poster_h_small = poster_w_small * 1.5;
        let panel_radius = theme.s(if is_lg { 22.0 } else { 20.0 });

        let fan_card = if is_xl {
            (self.width * 0.08).clamp(72.0, 96.0) * theme.scale
        } else {
            (self.width * 0.046).clamp(56.0, 80.0) * theme.scale
        };
        let fan_overlap = fan_card * 0.26;
        let fan_count = data.up_next.len().max(1) as f32;
        let fan_w = fan_card * fan_count - fan_overlap * (fan_count - 1.0);

        let mut panel = div()
            .id("home-billboard-panel")
            .relative()
            .flex()
            .flex_col()
            .justify_center()
            .w_full()
            .max_w(theme.s(1184.0))
            .mx_auto()
            .self_center()
            .rounded(panel_radius)
            .bg(theme.bg_elev)
            .shadow(elevation_panel(&theme))
            .overflow_hidden();
        if is_xl {
            panel = panel.h(theme.s(panel_h));
        } else {
            panel = panel.min_h(theme.s(panel_h));
        }

        // The hero stays a clean card: solid surface, poster card, copy and
        // fan — no blurred ambient wash or gradient fade behind the content.

        let title_fs = if self.width >= 1536.0 {
            48.0
        } else if self.width >= 1280.0 {
            44.0
        } else if self.width >= 1024.0 {
            40.0
        } else if self.width >= 640.0 {
            34.0
        } else {
            28.0
        };
        let tnum = FontFeatures(std::sync::Arc::new(vec![("tnum".to_owned(), 1)]));

        let mut copy_block = div().relative().flex().flex_col().min_w(px(0.0)).child(
            div()
                .text_size(theme.s(title_fs))
                .line_height(relative(1.06))
                .font_weight(FontWeight(700.0))
                .text_color(theme.label)
                .child(data.title.clone()),
        );
        let mut meta_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(theme.s(12.0))
            .gap_y(theme.s(4.0))
            .mt(theme.s(10.0));
        if !data.score_label.is_empty() {
            meta_row = meta_row.child(
                div()
                    .text_size(theme.subhead())
                    .line_height(relative(1.38))
                    .font_features(tnum.clone())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.accent_text)
                    .child(data.score_label.clone()),
            );
        }
        if !data.meta.is_empty() {
            meta_row = meta_row.child(
                div()
                    .text_size(theme.subhead())
                    .line_height(relative(1.38))
                    .text_color(theme.label_2)
                    .child(data.meta.clone()),
            );
        }
        copy_block = copy_block.child(meta_row);
        if !data.credits.is_empty() {
            copy_block = copy_block.child(
                div()
                    .mt(theme.s(6.0))
                    .max_w(theme.subhead() * 23.0)
                    .text_size(theme.subhead())
                    .line_height(relative(1.38))
                    .text_color(theme.label_3)
                    .truncate()
                    .child(data.credits.clone()),
            );
        }
        if !data.info_line.is_empty() {
            copy_block = copy_block.child(
                div()
                    .mt(theme.s(2.0))
                    .max_w(theme.footnote() * 23.0)
                    .text_size(theme.footnote())
                    .line_height(relative(1.34))
                    .text_color(theme.label_3)
                    .truncate()
                    .child(data.info_line.clone()),
            );
        }
        let copy_block = support::rise_in_css(
            SharedString::from(format!("billboard-copy-{}", data.id)),
            copy_block,
            320,
            6.0,
        );

        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.s(8.0))
            .mt(theme.s(16.0));
        let play_button = on_play.clone();
        let accent_hover = brightness(theme.accent, 1.05);
        let play_group = SharedString::from("billboard-play-group");
        let play_scale = theme.scale;
        let play_icon = Icon::Play.el(13.0 * theme.scale, theme.accent_label, true);
        let play_icon = group_hover_svg_translate_x(
            "billboard-play-icon",
            play_group.clone(),
            play_icon,
            SPRING_150,
            2.0 * play_scale,
        );
        let play = div()
            .id("billboard-play")
            .flex()
            .items_center()
            .gap(theme.s(6.0))
            .h(theme.s(36.0))
            .px(theme.s(18.0))
            .rounded_full()
            .bg(theme.accent)
            .text_color(theme.accent_label)
            .text_size(theme.body())
            .line_height(relative(1.45))
            .font_weight(FontWeight(600.0))
            .shadow(vec![
                BoxShadow::new(px(0.0), px(1.0), crate::ui::ha(0xffffff, 0.4)).inset(),
                BoxShadow::new(px(0.0), px(4.0), crate::ui::ha(0x000000, 0.55))
                    .blur_radius(theme.s(14.0))
                    .spread_radius(px(-6.0 * theme.scale)),
            ])
            .cursor(CursorStyle::PointingHand)
            .on_click(cx.listener(move |this, _, _, cx| play_button(this, cx)))
            .child(play_icon)
            .child("立即播放")
            .motion_hover_with_id("billboard-play-hover", move |s| s.bg(accent_hover))
            .motion_press_with_id("billboard-play-press", |s| s.opacity(0.86));
        actions = actions.child(play.bind_hover_group(play_group));

        let fav_label = if data.favourited {
            "已收藏"
        } else {
            "收藏"
        };
        let fav = div()
            .id("billboard-fav")
            .flex()
            .items_center()
            .gap(theme.s(6.0))
            .h(theme.s(36.0))
            .px(theme.s(14.0))
            .rounded_full()
            .bg(theme.glass)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(glass_shadow(&theme))
            .text_size(theme.body())
            .line_height(relative(1.45))
            .font_weight(FontWeight(500.0))
            .text_color(theme.label)
            .cursor(CursorStyle::PointingHand)
            .on_click(cx.listener(move |this, _, _, cx| on_fav(this, cx)))
            .child(Icon::Heart.el(
                14.0 * theme.scale,
                if data.favourited {
                    theme.accent_text
                } else {
                    theme.label
                },
                data.favourited,
            ))
            .child(fav_label)
            .motion_press_with_id("billboard-fav-press", |s| s.opacity(0.86));
        actions = actions.child(fav);

        if let (Some(label), Some(on_extra)) = (data.extra_label.clone(), on_extra) {
            let extra_icon = svg()
                .data(SQUARES_FOUR_REGULAR.as_bytes())
                .size(px(13.0 * theme.scale))
                .text_color(theme.label);
            let extra = div()
                .id("billboard-extra")
                .flex()
                .items_center()
                .gap(theme.s(6.0))
                .h(theme.s(36.0))
                .px(theme.s(14.0))
                .rounded(theme.s(8.0))
                .bg(theme.glass)
                .border_1()
                .border_color(theme.glass_line)
                .shadow(glass_shadow(&theme))
                .text_size(theme.body())
                .line_height(relative(1.45))
                .font_weight(FontWeight(500.0))
                .text_color(theme.label)
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |this, _, _, cx| on_extra(this, cx)))
                .child(extra_icon)
                .child(label)
                .motion_press_with_id("billboard-extra-press", |s| s.opacity(0.86));
            actions = actions.child(extra);
        }

        let (body_pad, body_gap) = if is_xl {
            (24.0, 32.0)
        } else if is_phone {
            (16.0, 20.0)
        } else if is_lg {
            (32.0, 32.0)
        } else {
            (24.0, 24.0)
        };
        let mut body = div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .gap(theme.s(body_gap));
        if is_xl {
            body = body.size_full();
        }
        if body_pad > 0.0 {
            body = body.p(theme.s(body_pad));
        }

        if !is_phone {
            let play_poster = on_play.clone();
            let poster_radius = Some(theme.s(if is_xl { 16.0 } else { 12.0 }));
            let scale_cell = Rc::new(Cell::new(1.0));
            let poster_data = {
                let store = self.images.read(cx);
                store.get(&data.cover)
            };
            let poster_visual: AnyElement = if let Some(image_data) = poster_data {
                let holder = Rc::new(RefCell::new(Some(image_data)));
                let paint = div().size_full().child(support::scaled_cover_paint(
                    holder,
                    poster_radius.unwrap_or(panel_radius),
                    scale_cell.clone(),
                ));
                let target = if low_perf {
                    0.0
                } else {
                    support::hover_target("billboard-poster")
                };
                let cell = scale_cell.clone();
                animate_spring(
                    SharedString::from("billboard-poster-scale"),
                    paint,
                    SPRING_320,
                    None,
                    target,
                    move |el, p| {
                        cell.set(1.0 + 0.02 * p.clamp(0.0, 1.0));
                        el
                    },
                )
                .into_any_element()
            } else {
                let store = self.images.read(cx);
                cover_image(&theme, &store, &data.cover, poster_radius)
            };
            let (poster_w, poster_h) = if is_xl {
                ((panel_h - 48.0) * 2.0 / 3.0, panel_h - 48.0)
            } else {
                (poster_w_small, poster_h_small)
            };
            let poster = div()
                .id("billboard-poster")
                .relative()
                .flex()
                .flex_none()
                .w(theme.s(poster_w))
                .h(theme.s(poster_h))
                .rounded(theme.s(if is_xl { 16.0 } else { 12.0 }))
                .overflow_hidden()
                .bg(theme.fill_2)
                .cursor(CursorStyle::PointingHand)
                .shadow(elevation_float(&theme))
                .on_click(cx.listener(move |this, _, _, cx| play_poster(this, cx)))
                .on_hover(|hovered, _, cx| {
                    support::set_hovered("billboard-poster", *hovered, cx)
                })
                .on_mouse_exit(|_, _, cx| support::set_hovered("billboard-poster", false, cx))
                .child(poster_visual);
            body = body.child(poster);
        }

        let right_pad = if is_xl {
            let edge = (self.width * 0.022).clamp(16.0, 36.0);
            edge + fan_w / theme.scale + 24.0
        } else {
            0.0
        };
        let mut copy_col = div().relative().flex().flex_col().flex_1().min_w(px(0.0));
        if is_xl {
            copy_col = copy_col
                .pt(theme.s(32.0))
                .pb(theme.s(32.0))
                .pr(px(right_pad * theme.scale));
        }
        copy_col = copy_col.child(copy_block).child(actions);

        let mut fan = if !data.up_next.is_empty() {
            Some(self.billboard_fan(
                &theme,
                &data.up_next,
                fan_card,
                fan_overlap,
                referer.as_deref(),
                cx,
            ))
        } else {
            None
        };
        if !is_xl {
            if let Some(fan) = fan.take() {
                copy_col = copy_col.child(fan.mt(theme.s(18.4)).mb(theme.s(5.6)));
            }
        }
        body = body.child(copy_col);
        panel = panel.child(body);

        if is_xl {
            if let Some(fan) = fan.take() {
                let edge = (self.width * 0.022).clamp(16.0, 36.0) * theme.scale;
                panel = panel.child(
                    div()
                        .absolute()
                        .right(px(edge))
                        .top(px(0.0))
                        .bottom(px(0.0))
                        .flex()
                        .items_center()
                        .child(fan),
                );
            }
        }
        panel.into_any_element()
    }

    fn billboard_fan(
        &mut self,
        theme: &Theme,
        items: &[(String, String, String)],
        fan_card: f32,
        fan_overlap: f32,
        referer: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut fan = div().flex().items_center();
        let current_hover = support::fan_hovered();
        for (index, (id, _title, cover)) in items.iter().enumerate() {
            want_image(&self.images, cx, cover, referer);
            let thumb = {
                let store = self.images.read(cx);
                cover_image(theme, &store, cover, Some(theme.s(9.0)))
            };
            let promote_id = id.clone();
            let base_lift = match index {
                0 => 0.8,
                1 => -4.8,
                _ => 1.6,
            } * theme.scale;
            let base_shadow = vec![
                BoxShadow::new(px(0.0), px(0.0), crate::ui::ha(0xffffff, 0.09))
                    .spread_radius(px(1.0)),
                BoxShadow::new(px(0.0), theme.s(10.0), crate::ui::ha(0x000000, 0.72))
                    .blur_radius(theme.s(24.0))
                    .spread_radius(theme.s(-10.0)),
            ];
            let hover_shadow = vec![
                BoxShadow::new(px(0.0), px(0.0), crate::ui::ha(0xffffff, 0.16))
                    .spread_radius(px(1.0)),
                BoxShadow::new(px(0.0), theme.s(16.0), crate::ui::ha(0x000000, 0.80))
                    .blur_radius(theme.s(30.0))
                    .spread_radius(theme.s(-12.0)),
            ];
            let target = if current_hover.as_deref() == Some(id.as_str()) {
                1.0
            } else if current_hover.is_some() {
                -1.0
            } else {
                0.0
            };
            let hover_key = id.clone();
            let leave_key = id.clone();
            let mut item = div()
                .id(SharedString::from(format!("fan-{id}")))
                .relative()
                .w(px(fan_card))
                .h(px(fan_card * 1.5))
                .rounded(theme.s(9.0))
                .overflow_hidden()
                .bg(theme.fill_2)
                .cursor(CursorStyle::PointingHand)
                .on_hover(move |hovered, _, cx| {
                    if *hovered {
                        support::set_fan_hovered(Some(&hover_key), cx);
                    } else {
                        support::clear_fan_hovered_if(&leave_key, cx);
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let id = promote_id.clone();
                    this.promote_billboard(id, cx);
                }))
                .child(thumb);
            if index > 0 {
                item = item.ml(px(-fan_overlap));
            }
            let hover_lift = -9.6 * theme.scale;
            let item = animate_spring(
                SharedString::from(format!("fan-spring-{id}")),
                item,
                SPRING_320,
                None,
                target,
                move |el, raw| {
                    let p = raw.clamp(-1.0, 1.0);
                    let hover = if p > 0.0 { p } else { 0.0 };
                    let dim = if p < 0.0 { -p } else { 0.0 };
                    let lift = lerp(base_lift, hover_lift, hover);
                    el.top(px(lift))
                        .opacity(1.0 - 0.55 * dim)
                        .shadow(lerp_shadows(&base_shadow, &hover_shadow, hover))
                },
            );
            fan = fan.child(item);
        }
        fan
    }

    fn promote_billboard(&mut self, id: String, cx: &mut Context<Self>) {
        match self.home.kind {
            crate::app::HomeKind::Anime => {
                if let Ok(parsed) = id.parse::<u32>() {
                    self.home.anime_featured_id = Some(parsed);
                }
            }
            _ => self.home.featured_id = Some(id),
        }
        cx.notify();
    }
}
