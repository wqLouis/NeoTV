//! Poster tile: 2:3 artwork, 12px radius, borderless; the rating rides on the
//! artwork as a 50% black badge, the caption stays two lines.

use gpui::{
    AnyElement, Context, CursorStyle, FontFeatures, FontWeight, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::app::{MenuCommand, MenuEntry, NeoApp};
use crate::components::cached_image::want_image;
use crate::screens::home::support::{SPRING_150, box_shadow_scaled, elevation_float, with_alpha};
use crate::ui::MotionPressExt;
use crate::ui::effects::group_hover_animate;

pub struct PosterData {
    pub key: String,
    pub title: String,
    pub art: String,
    pub rating: String,
    pub caption: String,
    pub referer: Option<String>,
    pub context_menu: Option<Vec<MenuEntry>>,
}

impl NeoApp {
    pub fn poster_card(
        &mut self,
        data: PosterData,
        width: f32,
        on_click: impl Fn(&mut NeoApp, &mut Context<NeoApp>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let art_h = width * 1.5;
        let referer = data.referer.clone();
        want_image(&self.images, cx, &data.art, referer.as_deref());
        let radius = theme.s(12.0);
        let image = {
            let store = self.images.read(cx);
            crate::components::cached_image::cover_image(&theme, &store, &data.art, Some(radius))
        };
        let key = SharedString::from(format!("poster-{}", data.key));
        let group_name = SharedString::from(format!("poster-group-{}", data.key));
        let hover_group = group_name.clone();
        let art_spring_id = SharedString::from(format!("poster-art-{}", data.key));
        let press_id = SharedString::from(format!("poster-press-{}", data.key));
        let lift = -2.0 * theme.scale;
        let float_shadow = elevation_float(&theme);
        let outline = if theme.dark {
            with_alpha(crate::ui::hx(0xffffff), 0.10)
        } else {
            with_alpha(crate::ui::hx(0x000000), 0.10)
        };
        let rating = data.rating.clone();
        let title = data.title.clone();
        let caption = data.caption.clone();
        let menu = data.context_menu.clone();
        let aria_label = [
            data.title.clone(),
            if data.rating.is_empty() {
                String::new()
            } else {
                format!("豆瓣 {} 分", data.rating)
            },
            data.caption.clone(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("，");

        let mut art = div()
            .relative()
            .w(px(width))
            .h(px(art_h))
            .rounded(radius)
            .overflow_hidden()
            .bg(theme.fill_2)
            .child(image)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .border_1()
                    .border_color(outline),
            );
        if !rating.is_empty() {
            art = art.child(
                div()
                    .absolute()
                    .top(theme.s(6.0))
                    .right(theme.s(6.0))
                    .px(theme.s(6.0))
                    .py(theme.s(3.0))
                    .rounded(theme.s(6.0))
                    .bg(crate::ui::ha(0x000000, 0.58))
                    .text_size(theme.footnote())
                    .line_height(relative(1.0))
                    .font_features(FontFeatures(std::sync::Arc::new(vec![(
                        "tnum".to_owned(),
                        1,
                    )])))
                    .font_weight(FontWeight(600.0))
                    .text_color(crate::ui::ha(0xffffff, 0.95))
                    .child(rating),
            );
        }
        // Artwork lift + float shadow, 150ms standard, mirroring
        // `transition-[translate,box-shadow] duration-(--dur-2)`.
        let art = group_hover_animate(art_spring_id, hover_group, art, SPRING_150, move |el, p| {
            el.top(px(lift * p))
                .shadow(box_shadow_scaled(&float_shadow, p))
        });

        let mut caption_col = div()
            .flex()
            .flex_col()
            .mt(theme.s(6.0))
            .px(theme.s(1.0))
            .w(px(width))
            .child(
                div()
                    .text_size(theme.body())
                    .line_height(relative(1.35))
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label)
                    .truncate()
                    .child(title),
            );
        if !caption.is_empty() {
            caption_col = caption_col.child(
                div()
                    .mt(theme.s(3.0))
                    .text_size(theme.footnote())
                    .line_height(relative(1.35))
                    .text_color(theme.label_3)
                    .truncate()
                    .child(caption),
            );
        }

        let mut card = div()
            .id(key)
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .cursor(CursorStyle::PointingHand)
            .rounded(radius)
            .aria_label(aria_label)
            .child(art)
            .child(caption_col)
            .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)));
        if let Some(menu) = menu {
            if !menu.is_empty() {
                card = card.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        let x = f32::from(event.position.x);
                        let y = f32::from(event.position.y);
                        this.menu_at(x, y, menu.clone());
                        cx.notify();
                    }),
                );
            }
        }
        let card = card.motion_press_with_id(press_id, |s| s.opacity(0.86));
        card.bind_hover_group(group_name).into_any_element()
    }
}

pub fn subject_menu_douban(
    subject: &crate::api::DoubanSubject,
    favourited: bool,
) -> Vec<MenuEntry> {
    vec![
        MenuEntry {
            label: "立即播放".to_owned(),
            checked: None,
            danger: false,
            shortcut: None,
            command: MenuCommand::OpenSubject(Box::new(subject.clone())),
        },
        MenuEntry {
            label: "下载".to_owned(),
            checked: None,
            danger: false,
            shortcut: None,
            command: MenuCommand::DownloadTitle {
                title: subject.title.clone(),
                cover: subject.cover.clone(),
            },
        },
        MenuEntry {
            label: if favourited {
                "移出收藏"
            } else {
                "加入收藏"
            }
            .to_owned(),
            checked: Some(favourited),
            danger: false,
            shortcut: None,
            command: MenuCommand::ToggleFavourite {
                id: subject.id.clone(),
                source: "douban".to_owned(),
                title: subject.title.clone(),
                cover: subject.cover.clone(),
            },
        },
        MenuEntry {
            label: "复制片名".to_owned(),
            checked: None,
            danger: false,
            shortcut: None,
            command: MenuCommand::CopyTitle(subject.title.clone()),
        },
    ]
}

pub fn subject_menu_anime(
    subject: &crate::api::anime::BangumiSubject,
    favourited: bool,
) -> Vec<MenuEntry> {
    vec![
        MenuEntry {
            label: "立即播放".to_owned(),
            checked: None,
            danger: false,
            shortcut: None,
            command: MenuCommand::OpenAnime(subject.id),
        },
        MenuEntry {
            label: if favourited {
                "移出收藏"
            } else {
                "加入收藏"
            }
            .to_owned(),
            checked: Some(favourited),
            danger: false,
            shortcut: None,
            command: MenuCommand::ToggleFavourite {
                id: subject.id.to_string(),
                source: "bangumi".to_owned(),
                title: subject.title.clone(),
                cover: subject.cover.clone(),
            },
        },
        MenuEntry {
            label: "复制片名".to_owned(),
            checked: None,
            danger: false,
            shortcut: None,
            command: MenuCommand::CopyTitle(subject.title.clone()),
        },
    ]
}

pub fn grid_columns(width: f32) -> usize {
    if width >= 1536.0 {
        7
    } else if width >= 1280.0 {
        6
    } else if width >= 1024.0 {
        5
    } else if width >= 640.0 {
        4
    } else {
        3
    }
}

pub fn grid_card_width(available: f32, columns: usize, gap: f32) -> f32 {
    /* Leave a sub-pixel of slack: GPUI's flex-wrap can push a column onto the
    next row when the computed widths land exactly on the container edge. */
    (((available - gap * (columns.saturating_sub(1) as f32)) / columns as f32) - 0.25)
        .floor()
        .max(80.0)
}

/// 片库 favorites: `grid-cols-3 sm:grid-cols-4 md:grid-cols-5`.
pub fn library_grid_columns(width: f32) -> usize {
    if width >= 768.0 {
        5
    } else if width >= 640.0 {
        4
    } else {
        3
    }
}

/// 搜索 → 番剧: `grid-cols-3 sm:grid-cols-4`.
pub fn search_anime_grid_columns(width: f32) -> usize {
    if width >= 640.0 { 4 } else { 3 }
}
