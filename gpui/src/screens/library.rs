//! 片库：收藏、观看历史、离线下载。

use std::time::Duration;

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::api;
use crate::app::{LibraryTab, MenuCommand, MenuEntry, NeoApp, Route};
use crate::components::poster::{PosterData, grid_card_width, library_grid_columns};
use crate::state::{ModalAction, ModalInfo};
use crate::ui::SegmentedOption;
use crate::ui::icons::Icon;
use crate::ui::{MotionGroupHoverExt, MotionHoverExt, MotionPressExt};

impl NeoApp {
    pub fn refresh_downloads(&mut self, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let items = api::list_downloads().await;
            let folder = api::download_folder();
            let _ = entity.update(cx, |app, cx| {
                let mut items = items;
                items.sort_by(|a, b| {
                    let run_a = api::is_download_running(a);
                    let run_b = api::is_download_running(b);
                    run_b.cmp(&run_a).then(b.created_at.cmp(&a.created_at))
                });
                app.library.downloads_running = items.iter().any(api::is_download_running);
                app.library.downloads = items;
                app.library.downloads_loaded = true;
                app.library.downloads_dir = folder.path;
                app.library.downloads_custom = folder.custom;
                cx.notify();
            });
        })
        .detach();
    }

    /// Polls the download list once a second while 下载 is the active tab, like
    /// the Svelte DownloadsList; leaving the tab stops the loop.
    pub fn ensure_downloads_poll(&mut self, cx: &mut Context<Self>) {
        if self.library.downloads_polling {
            return;
        }
        self.library.downloads_polling = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1000))
                    .await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.route == Route::Library && app.library.tab == LibraryTab::Downloads {
                            app.refresh_downloads(cx);
                            true
                        } else {
                            app.library.downloads_polling = false;
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn render_library(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let tab = self.library.tab;
        let entity = cx.entity();
        let subtitle = match tab {
            LibraryTab::Downloads => "下载到本机的影片，断网也能看",
            LibraryTab::History => "看过的进度，只保存在这台设备",
            LibraryTab::Favourites => "收藏的条目，只保存在这台设备",
        };
        let header = div()
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(theme.s(12.0))
            .mb(theme.s(16.0))
            .child(crate::ui::page_title(&theme, "片库", Some(subtitle)))
            .child(crate::ui::segmented(
                &theme,
                "library-tab",
                vec![
                    SegmentedOption {
                        value: LibraryTab::Favourites,
                        label: "收藏".to_owned(),
                    },
                    SegmentedOption {
                        value: LibraryTab::History,
                        label: "历史".to_owned(),
                    },
                    SegmentedOption {
                        value: LibraryTab::Downloads,
                        label: "下载".to_owned(),
                    },
                ],
                tab,
                move |value, _, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.library.tab = value;
                        if value == LibraryTab::Downloads {
                            this.refresh_downloads(cx);
                        }
                        this.refresh_user_data();
                        cx.notify();
                    });
                },
            ));
        let mut page = div().flex().flex_col().w_full().child(header);

        match tab {
            LibraryTab::Downloads => {
                self.ensure_downloads_poll(cx);
                if !self.library.downloads_loaded {
                    self.refresh_downloads(cx);
                }
                page = page.child(self.render_downloads_list(cx));
            }
            LibraryTab::Favourites => {
                let items = self.user.favourites();
                if items.is_empty() {
                    let entity = cx.entity();
                    let mut empty = crate::ui::empty_state(
                        &theme,
                        Some(Icon::Heart),
                        "还没有收藏",
                        Some("在任意影片的片源面板里点一下心形，它就会出现在这里。"),
                    );
                    empty = empty.child(
                        div()
                            .id("library-empty-browse")
                            .mt(theme.s(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(theme.s(32.0))
                            .px(theme.s(14.0))
                            .rounded(theme.s(8.0))
                            .bg(theme.accent)
                            .text_color(theme.accent_label)
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(500.0))
                            .cursor(CursorStyle::PointingHand)
                            .motion_press(|s| s.opacity(0.86))
                            .on_click(move |_, _, app| {
                                let _ =
                                    entity.update(app, |this, cx| this.navigate(Route::Browse, cx));
                            })
                            .child("去浏览"),
                    );
                    page = page.child(empty);
                } else {
                    let columns = library_grid_columns(self.width);
                    let gap = 12.0 * theme.scale;
                    let card_w =
                        grid_card_width(self.page_inner_width(Route::Library), columns, gap);
                    let mut grid = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_x(px(gap))
                        .gap_y(theme.s(20.0))
                        .mt(theme.s(8.0));
                    for item in items {
                        let source_name = api::api_site_name(&item.source);
                        let cover = item.cover.clone().unwrap_or_default();
                        let subject = api::DoubanSubject {
                            id: item.id.clone(),
                            title: item.title.clone(),
                            cover: cover.clone(),
                            cover_url: item.cover.clone(),
                            types: None,
                            ..Default::default()
                        };
                        let is_anime = item.source == "bangumi";
                        let _entity = cx.entity();
                        let item_remove = item.clone();
                        let menu = vec![
                            MenuEntry {
                                label: "打开片源".to_owned(),
                                checked: None,
                                danger: false,
                                shortcut: None,
                                command: if is_anime {
                                    MenuCommand::OpenAnime(item.id.parse().unwrap_or(0))
                                } else {
                                    MenuCommand::OpenSubject(Box::new(subject.clone()))
                                },
                            },
                            MenuEntry {
                                label: "移出收藏".to_owned(),
                                checked: None,
                                danger: true,
                                shortcut: None,
                                command: MenuCommand::RemoveFavourite(
                                    item.id.clone(),
                                    item.source.clone(),
                                ),
                            },
                        ];
                        let card = self.poster_card(
                            PosterData {
                                key: format!("fav-{}-{}", item.id, item.source),
                                title: item.title.clone(),
                                art: cover,
                                rating: String::new(),
                                caption: source_name,
                                referer: if is_anime {
                                    None
                                } else {
                                    Some("https://movie.douban.com/".to_owned())
                                },
                                context_menu: Some(menu),
                            },
                            card_w,
                            move |this, cx| {
                                if is_anime {
                                    if let Ok(id) = item_remove.id.parse::<u32>() {
                                        this.open_anime_overlay_by_id(
                                            id,
                                            item_remove.title.clone(),
                                            item_remove.cover.clone(),
                                            cx,
                                        );
                                    }
                                } else {
                                    let subject = subject.clone();
                                    this.open_source_overlay(subject, cx);
                                }
                            },
                            cx,
                        );
                        let group_name =
                            SharedString::from(format!("fav-card-{}-{}", item.id, item.source));
                        let remove_entity = cx.entity();
                        let remove_id = item.id.clone();
                        let remove_source = item.source.clone();
                        let remove_name = item.title.clone();
                        grid = grid.child(crate::ui::effects::hover_group_bind(
                            group_name.clone(),
                            div()
                                .relative()
                                .group(group_name.clone())
                                .child(card)
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "fav-remove-{}-{}",
                                            item.id, item.source
                                        )))
                                        .absolute()
                                        .top(theme.s(6.0))
                                        .left(theme.s(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(theme.s(28.0))
                                        .rounded_full()
                                        .bg(theme.glass)
                                        .border_1()
                                        .border_color(theme.glass_line)
                                        .text_color(theme.label)
                                        .opacity(0.0)
                                        .motion_group_hover_with_id(
                                            SharedString::from(format!(
                                                "fav-remove-group-{group_name}"
                                            )),
                                            group_name.clone(),
                                            move |s| s.opacity(1.0),
                                        )
                                        .motion_hover_with_id(
                                            SharedString::from(format!(
                                                "fav-remove-hover-{group_name}"
                                            )),
                                            move |s| s.bg(theme.bad).text_color(gpui::white()),
                                        )
                                        .cursor(CursorStyle::PointingHand)
                                        .motion_press_with_id(
                                            SharedString::from(format!(
                                                "fav-remove-press-{group_name}"
                                            )),
                                            |s| s.opacity(0.86),
                                        )
                                        .on_click(move |_, _, app| {
                                            let id = remove_id.clone();
                                            let source = remove_source.clone();
                                            let title = remove_name.clone();
                                            let _ = remove_entity.update(app, |this, cx| {
                                                this.user
                                                    .storage
                                                    .favourites_remove(&id, &source, None);
                                                this.refresh_user_data();
                                                this.toast_success("已从收藏移出", cx);
                                                let _ = title;
                                            });
                                        })
                                        .child(Icon::Close.el(
                                            12.0 * theme.scale,
                                            theme.label,
                                            true,
                                        )),
                                ),
                        ));
                    }
                    page = page.child(grid);
                }
            }
            LibraryTab::History => {
                let items = self.user.history();
                if items.is_empty() {
                    let entity = cx.entity();
                    let mut empty = crate::ui::empty_state(
                        &theme,
                        Some(Icon::History),
                        "还没有观看记录",
                        Some("开始播放后，进度会自动记在这里，下次接着看。"),
                    );
                    empty = empty.child(
                        div()
                            .id("library-empty-home")
                            .mt(theme.s(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(theme.s(32.0))
                            .px(theme.s(14.0))
                            .rounded(theme.s(8.0))
                            .bg(theme.accent)
                            .text_color(theme.accent_label)
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(500.0))
                            .cursor(CursorStyle::PointingHand)
                            .motion_press(|s| s.opacity(0.86))
                            .on_click(move |_, _, app| {
                                let _ =
                                    entity.update(app, |this, cx| this.navigate(Route::Home, cx));
                            })
                            .child("去发现"),
                    );
                    page = page.child(empty);
                } else {
                    let entity = cx.entity();
                    page = page.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(theme.s(4.0))
                            .pb(theme.s(8.0))
                            .child(
                                div()
                                    .text_size(theme.footnote())
                                    .text_color(theme.label_3)
                                    .child(format!("{} 条记录", items.len())),
                            )
                            .child(
                                div()
                                    .id("history-clear")
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(4.0))
                                    .h(theme.s(28.0))
                                    .px(theme.s(12.0))
                                    .rounded_full()
                                    .text_size(theme.footnote())
                                    .text_color(theme.label_2)
                                    .cursor(CursorStyle::PointingHand)
                                    .motion_press(|s| s.opacity(0.86))
                                    .motion_hover(|s| s.text_color(theme.label))
                                    .on_click(move |_, _, app| {
                                        let _ = entity.update(app, |this, cx| {
                                            this.show_modal(
                                                ModalInfo {
                                                    title: "清空观看记录".to_owned(),
                                                    content: format!(
                                                        "将删除全部 {} 条观看记录，无法恢复。",
                                                        this.user.history().len()
                                                    ),
                                                    confirm_text: Some("清空记录".to_owned()),
                                                    cancel_text: Some("取消".to_owned()),
                                                    action: ModalAction::ClearHistory,
                                                },
                                                cx,
                                            );
                                        });
                                    })
                                    .child(Icon::Trash.el(12.0 * theme.scale, theme.label_3, false))
                                    .child("清空"),
                            ),
                    );
                    let mut list = div().flex().flex_col().gap(theme.s(8.0));
                    for item in items {
                        let pct = item
                            .position
                            .zip(item.duration)
                            .filter(|(pos, dur)| *pos > 0.0 && *dur > 0.0)
                            .map(|(pos, dur)| ((pos / dur) * 100.0).clamp(0.0, 100.0).round());
                        let progress_label = match (item.position, item.duration, pct) {
                            (Some(pos), Some(dur), Some(pct)) if pos >= 1.0 && dur > 0.0 => {
                                if pct >= 96.0 {
                                    "已看完".to_owned()
                                } else {
                                    format!(
                                        "看到 {} / {}",
                                        api::format_playback_time(pos),
                                        api::format_playback_time(dur)
                                    )
                                }
                            }
                            (Some(pos), _, _) if pos >= 1.0 => {
                                format!("看到 {}", api::format_playback_time(pos))
                            }
                            _ => String::new(),
                        };
                        let meta = [
                            item.episode.clone().unwrap_or_default(),
                            progress_label,
                            api::api_site_name(&item.source),
                        ]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                        let cover = item.cover.clone().unwrap_or_default();
                        let mut cover_el = div()
                            .w(theme.s(44.0))
                            .h(theme.s(66.0))
                            .flex_none()
                            .rounded(theme.s(7.0))
                            .border_1()
                            .border_color(theme.sep)
                            .bg(theme.fill_2);
                        if !cover.is_empty() {
                            cover_el = cover_el.child(self.image_element_rounded(
                                &cover,
                                if item.source == "bangumi" {
                                    None
                                } else {
                                    Some("https://movie.douban.com/")
                                },
                                Some(theme.s(7.0)),
                                cx,
                            ));
                        }
                        let remove_item = item.clone();
                        let entity_remove = cx.entity();
                        let group_name = SharedString::from(format!(
                            "hist-card-{}-{}-{}",
                            item.id,
                            item.source,
                            item.episode.clone().unwrap_or_default()
                        ));
                        let mut text_col = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_size(theme.body())
                                    .font_weight(FontWeight(600.0))
                                    .text_color(theme.label)
                                    .truncate()
                                    .child(item.title.clone()),
                            )
                            .child(
                                div()
                                    .mt(theme.s(2.0))
                                    .text_size(theme.footnote())
                                    .text_color(theme.label_3)
                                    .truncate()
                                    .child(if meta.is_empty() {
                                        "已观看".to_owned()
                                    } else {
                                        meta
                                    }),
                            );
                        if let Some(pct) = pct {
                            text_col = text_col.child(
                                div()
                                    .mt(theme.s(6.0))
                                    .w_full()
                                    .max_w(theme.s(224.0))
                                    .h(theme.s(4.0))
                                    .rounded_full()
                                    .bg(theme.fill_2)
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative((pct / 100.0) as f32))
                                            .rounded_full()
                                            .bg(theme.accent),
                                    ),
                            );
                        }
                        let mut row_bg = theme.bg_elev;
                        row_bg.a = 0.7;
                        let mut border = theme.sep;
                        border.a *= 0.6;
                        let play_entity = cx.entity();
                        let play_for_inner = item.clone();
                        let play_button_entity = cx.entity();
                        let play_button_item = item.clone();
                        let row_id = SharedString::from(format!(
                            "hist-row-{}-{}-{}",
                            item.id,
                            item.source,
                            item.episode.clone().unwrap_or_default()
                        ));
                        let rows = div()
                            .id(row_id.clone())
                            .group(group_name.clone())
                            .flex()
                            .items_center()
                            .gap(theme.s(8.0))
                            .p(theme.s(8.0))
                            .rounded(theme.s(12.0))
                            .border_1()
                            .border_color(border)
                            .bg(row_bg)
                            .motion_hover_with_id(
                                SharedString::from(format!("{row_id}-hover")),
                                move |s| s.bg(theme.bg_elev),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{row_id}-play")))
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(12.0))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .rounded(theme.s(8.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .motion_press(|s| s.opacity(0.86))
                                    .on_click(move |_, _, app| {
                                        let item = play_for_inner.clone();
                                        let _ = play_entity.update(app, |this, cx| {
                                            this.open_player_from_history(item, cx);
                                        });
                                    })
                                    .child(cover_el)
                                    .child(text_col)
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("{row_id}-play-btn")))
                                            .flex()
                                            .flex_none()
                                            .items_center()
                                            .justify_center()
                                            .size(theme.s(32.0))
                                            .rounded_full()
                                            .bg(theme.accent_soft)
                                            .text_color(theme.accent_text)
                                            .motion_group_hover_with_id(
                                                SharedString::from(format!(
                                                    "hist-play-group-{row_id}"
                                                )),
                                                group_name.clone(),
                                                move |s| {
                                                    s.bg(theme.accent)
                                                        .text_color(theme.accent_label)
                                                },
                                            )
                                            .cursor(CursorStyle::PointingHand)
                                            .motion_press_with_id(
                                                SharedString::from(format!(
                                                    "hist-play-press-{row_id}"
                                                )),
                                                |s| s.opacity(0.86),
                                            )
                                            .on_click(move |_, _, app| {
                                                let item = play_button_item.clone();
                                                let _ =
                                                    play_button_entity.update(app, |this, cx| {
                                                        this.open_player_from_history(
                                                            item.clone(),
                                                            cx,
                                                        );
                                                    });
                                            })
                                            .child(Icon::Play.el(
                                                12.0 * theme.scale,
                                                theme.accent_label,
                                                true,
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{row_id}-remove-btn")))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .size(theme.s(32.0))
                                    .rounded_full()
                                    .text_color(theme.label_3)
                                    .cursor(CursorStyle::PointingHand)
                                    .motion_press_with_id(
                                        SharedString::from(format!("hist-remove-press-{row_id}")),
                                        |s| s.opacity(0.86),
                                    )
                                    .motion_hover_with_id(
                                        SharedString::from(format!("hist-remove-hover-{row_id}")),
                                        move |s| s.bg(theme.fill).text_color(theme.label),
                                    )
                                    .on_click(move |_, _, app| {
                                        let item = remove_item.clone();
                                        let _ = entity_remove.update(app, |this, cx| {
                                            this.user.storage.history_remove(
                                                &item.id,
                                                &item.source,
                                                item.episode.as_deref(),
                                            );
                                            this.refresh_user_data();
                                            this.toast_success("已移出观看记录", cx);
                                        });
                                    })
                                    .child(Icon::Close.el(
                                        13.0 * theme.scale,
                                        theme.label_3,
                                        false,
                                    )),
                            );
                        let rows = rows.bind_hover_group(group_name);
                        list = list.child(rows);
                    }
                    page = page.child(list);
                }
            }
        }
        page.into_any_element()
    }

    fn render_downloads_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let items = self.library.downloads.clone();
        if !self.library.downloads_loaded && items.is_empty() {
            let mut list = div().flex().flex_col().gap(theme.s(4.0));
            for _ in 0..3 {
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.s(12.0))
                        .py(theme.s(10.0))
                        .child(
                            div()
                                .w(theme.s(40.0))
                                .h(theme.s(60.0))
                                .rounded(theme.s(5.0))
                                .bg(theme.fill),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme.s(8.0))
                                .flex_1()
                                .child(
                                    div()
                                        .w(relative(0.4))
                                        .h(theme.s(12.0))
                                        .rounded_full()
                                        .bg(theme.fill),
                                )
                                .child(
                                    div()
                                        .w(relative(0.25))
                                        .h(theme.s(10.0))
                                        .rounded_full()
                                        .bg(theme.fill),
                                )
                                .child(
                                    div().w_full().h(theme.s(3.0)).rounded_full().bg(theme.fill),
                                ),
                        ),
                );
            }
            return crate::ui::pulse(SharedString::from("downloads-skeleton"), list, 1500)
                .into_any_element();
        }
        if items.is_empty() {
            let entity = cx.entity();
            return crate::ui::empty_state(
                &theme,
                Some(Icon::Download),
                "还没有下载",
                Some("播放时点下载本集，影片会保存到本机的视频文件夹，断网也能看。"),
            )
            .child(
                div()
                    .id("downloads-empty-browse")
                    .mt(theme.s(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(theme.s(32.0))
                    .px(theme.s(14.0))
                    .rounded(theme.s(8.0))
                    .bg(theme.accent)
                    .text_color(theme.accent_label)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .cursor(CursorStyle::PointingHand)
                    .motion_press(|s| s.opacity(0.86))
                    .motion_hover(|s| s.opacity(0.93))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| this.navigate(Route::Browse, cx));
                    })
                    .child("去浏览"),
            )
            .into_any_element();
        }

        let folder = self.library.downloads_dir.clone();
        let running = items.iter().filter(|i| api::is_download_running(i)).count();
        let total_size: u64 = items
            .iter()
            .filter(|i| matches!(i.state, api::DownloadState::Completed))
            .map(|i| i.size)
            .sum();
        let summary = if running > 0 {
            format!("{running} 个进行中 · 共 {} 个", items.len())
        } else {
            format!("{} 个 · {}", items.len(), api::format_bytes(total_size))
        };
        let folder_for_open = folder.clone();
        let folder_entity = cx.entity();
        let mut root = div().flex().flex_col().gap(theme.s(4.0)).w_full();
        root = root.child(
            div()
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .mb(theme.s(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_size(theme.footnote())
                                .text_color(theme.label_3)
                                .child(summary),
                        )
                        .children((!folder.is_empty()).then(|| {
                            div()
                                .mt(theme.s(2.0))
                                .truncate()
                                .font_family("monospace")
                                .text_size(theme.caption())
                                .text_color(theme.label_3)
                                .child(folder.clone())
                        })),
                )
                .child(
                    div()
                        .id("downloads-open-folder")
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(theme.s(4.0))
                        .h(theme.s(22.0))
                        .px(theme.s(8.0))
                        .rounded(theme.s(5.0))
                        .text_size(theme.footnote())
                        .text_color(theme.label_2)
                        .cursor(CursorStyle::PointingHand)
                        .motion_press(|s| s.opacity(0.86))
                        .motion_hover(|s| s.text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let folder = folder_for_open.clone();
                            let entity = folder_entity.clone();
                            if folder.is_empty() {
                                return;
                            }
                            if !open_path(&folder) {
                                let _ = entity.update(app, |this, cx| {
                                    this.toast_error("无法打开文件夹", Some(folder), cx);
                                });
                            }
                        })
                        .child(Icon::Folder.el(11.0 * theme.scale, theme.label_2, false))
                        .child("打开文件夹"),
                ),
        );

        let mut list = div().flex().flex_col();
        for (index, item) in items.into_iter().enumerate() {
            let live = api::is_download_running(&item);
            let state_label = api::download_state_label(item.state);
            let percent = if item.segments_total > 0 {
                Some(((item.progress.clamp(0.0, 1.0)) * 100.0).round() as u32)
            } else {
                None
            };
            let source_label = item
                .source
                .as_deref()
                .map(api::api_site_name)
                .unwrap_or_default();
            let detail = [item.episode.clone().unwrap_or_default(), source_label]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let detail = if detail.is_empty() {
                "在线视频".to_owned()
            } else {
                detail
            };
            let state_color = match item.state {
                api::DownloadState::Downloading => theme.accent_text,
                api::DownloadState::Failed => theme.bad,
                api::DownloadState::Cancelled => theme.label_3,
                _ => theme.label_2,
            };
            let mut cover_el = div()
                .w(theme.s(40.0))
                .h(theme.s(60.0))
                .flex_none()
                .rounded(theme.s(5.0))
                .bg(theme.fill_2);
            if let Some(cover) = item.cover.clone().filter(|c| !c.is_empty()) {
                let referer = if item.source.as_deref() == Some("bangumi") {
                    None
                } else {
                    Some("https://movie.douban.com/")
                };
                cover_el = cover_el.child(self.image_element_rounded(
                    &cover,
                    referer,
                    Some(theme.s(5.0)),
                    cx,
                ));
            } else {
                cover_el = cover_el.child(
                    div()
                        .flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .child(Icon::Film.el(14.0 * theme.scale, theme.label_4, false)),
                );
            }

            let mut title_row = div().flex().items_baseline().gap(theme.s(8.0)).child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(theme.body())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label)
                    .child(item.title.clone()),
            );
            if matches!(item.state, api::DownloadState::Downloading) {
                title_row = title_row.child(
                    div()
                        .flex_none()
                        .w(theme.s(40.0))
                        .text_align(gpui::TextAlign::Right)
                        .text_size(theme.s(10.5))
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.accent_text)
                        .child(match percent {
                            Some(p) => format!("{p}%"),
                            None => "准备中".to_owned(),
                        }),
                );
            }

            let mut bar = div().mt(theme.s(6.0)).w_full().h(theme.s(3.0));
            if matches!(item.state, api::DownloadState::Downloading) {
                let track = div().w_full().h_full().rounded_full().bg(theme.fill_2);
                let fill_el = match percent {
                    Some(p) => div()
                        .h_full()
                        .w(relative((p as f32 / 100.0).clamp(0.0, 1.0)))
                        .rounded_full()
                        .bg(theme.accent)
                        .into_any_element(),
                    None => div()
                        .h_full()
                        .w(relative(0.3))
                        .rounded_full()
                        .bg(theme.accent)
                        .into_any_element(),
                };
                bar = bar.child(track.child(fill_el));
            }

            let created = format_relative_time(item.created_at);
            let mut meta_parts: Vec<(String, Option<gpui::Hsla>)> =
                vec![(state_label.to_owned(), Some(state_color))];
            if item.size > 0 {
                meta_parts.push((api::format_bytes(item.size), None));
            }
            if let Some(dur) = item.duration.filter(|d| *d > 0.0) {
                meta_parts.push((api::format_duration(dur), None));
            }
            meta_parts.push((created, None));
            let mut meta_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_x(theme.s(6.0))
                .mt(theme.s(4.0));
            for (index, (text, color)) in meta_parts.into_iter().enumerate() {
                let mut part = div().text_size(theme.s(10.5));
                if index > 0 {
                    part = part.child(div().child("· ")).flex();
                }
                let mut label = div().child(text);
                if let Some(color) = color {
                    label = label.font_weight(FontWeight(500.0)).text_color(color);
                } else {
                    label = label.text_color(theme.label_3);
                }
                part = part.child(label);
                meta_row = meta_row.child(part);
            }

            let mut text_col = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .child(title_row)
                .child(
                    div()
                        .mt(theme.s(2.0))
                        .truncate()
                        .text_size(theme.footnote())
                        .text_color(theme.label_3)
                        .child(detail),
                )
                .child(bar)
                .child(meta_row);
            if matches!(item.state, api::DownloadState::Failed) {
                if let Some(err) = item.error.clone() {
                    text_col = text_col.child(
                        div()
                            .mt(theme.s(4.0))
                            .text_size(theme.footnote())
                            .line_height(relative(1.375))
                            .text_color(theme.label_2)
                            .child(err),
                    );
                }
            }

            let mut actions = div().flex().flex_none().items_center().gap(theme.s(4.0));
            let id = item.id.clone();
            let id_cancel = id.clone();
            let id_resume = id.clone();
            let id_remove = id.clone();
            if live {
                let entity = cx.entity();
                actions = actions.child(
                    div()
                        .id(SharedString::from(format!("download-cancel-{id}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.s(32.0))
                        .rounded(theme.s(7.0))
                        .text_color(theme.label_3)
                        .cursor(CursorStyle::PointingHand)
                        .motion_press(|s| s.opacity(0.86))
                        .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let id = id_cancel.clone();
                            let _ = entity.update(app, |this, cx| {
                                let _ = api::cancel_download(&id);
                                this.refresh_downloads(cx);
                                this.toast_success("已取消下载", cx);
                            });
                        })
                        .child(Icon::Close.el(12.0 * theme.scale, theme.label_3, true)),
                );
            } else {
                if matches!(
                    item.state,
                    api::DownloadState::Failed | api::DownloadState::Cancelled
                ) {
                    let entity = cx.entity();
                    actions = actions.child(
                        div()
                            .id(SharedString::from(format!("download-resume-{id}")))
                            .flex()
                            .items_center()
                            .gap(theme.s(4.0))
                            .h(theme.s(32.0))
                            .px(theme.s(10.0))
                            .rounded(theme.s(7.0))
                            .bg(theme.accent_soft)
                            .text_size(theme.footnote())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.accent_text)
                            .cursor(CursorStyle::PointingHand)
                            .motion_press(|s| s.opacity(0.86))
                            .motion_hover(|s| s.opacity(0.85))
                            .on_click(move |_, _, app| {
                                let id = id_resume.clone();
                                let _ = entity.update(app, |this, cx| {
                                    match api::resume_download(&id) {
                                        Ok(_) => this.toast_success("已恢复下载", cx),
                                        Err(err) => this.toast_error("无法恢复下载", Some(err), cx),
                                    }
                                    this.refresh_downloads(cx);
                                });
                            })
                            .child(Icon::Refresh.el(12.0 * theme.scale, theme.accent_text, false))
                            .child("恢复"),
                    );
                }
                if matches!(item.state, api::DownloadState::Completed) {
                    let entity = cx.entity();
                    let path = item.path.clone();
                    actions = actions.child(
                        div()
                            .id(SharedString::from(format!("download-play-{id}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.s(32.0))
                            .rounded(theme.s(7.0))
                            .text_color(theme.label_3)
                            .cursor(CursorStyle::PointingHand)
                            .motion_press(|s| s.opacity(0.86))
                            .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                            .on_click(move |_, _, app| {
                                let path = path.clone();
                                let _ = entity.update(app, |this, cx| {
                                    if !open_path(&path) {
                                        this.toast_error("无法打开文件", Some(path.clone()), cx);
                                    }
                                });
                            })
                            .child(Icon::Play.el(12.0 * theme.scale, theme.label_3, true)),
                    );
                }
                let entity = cx.entity();
                let name = item.title.clone();
                let ep = item.episode.clone();
                actions = actions.child(
                    div()
                        .id(SharedString::from(format!("download-remove-{id}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.s(32.0))
                        .rounded(theme.s(7.0))
                        .text_color(theme.label_3)
                        .cursor(CursorStyle::PointingHand)
                        .motion_press(|s| s.opacity(0.86))
                        .motion_hover(|s| s.bg(theme.fill).text_color(theme.bad))
                        .on_click(move |_, _, app| {
                            let id = id_remove.clone();
                            let name = name.clone();
                            let ep = ep.clone();
                            let _ = entity.update(app, |this, cx| {
                                let content = format!(
                                    "《{name}》{}的文件会从本机删除，之后需要重新下载。",
                                    ep.as_deref().map(|e| format!(" {e}")).unwrap_or_default()
                                );
                                this.show_modal(
                                    ModalInfo {
                                        title: "删除这个下载？".to_owned(),
                                        content,
                                        confirm_text: Some("删除".to_owned()),
                                        cancel_text: Some("取消".to_owned()),
                                        action: ModalAction::RemoveDownload(id.clone()),
                                    },
                                    cx,
                                );
                            });
                        })
                        .child(Icon::Trash.el(12.0 * theme.scale, theme.label_3, false)),
                );
            }

            let mut row = div()
                .flex()
                .items_center()
                .gap(theme.s(12.0))
                .py(theme.s(10.0))
                .child(cover_el)
                .child(text_col)
                .child(actions);
            if index > 0 {
                let mut border = theme.sep;
                border.a *= 0.6;
                row = row.border_t_1().border_color(border);
            }
            list = list.child(row);
        }
        root = root.child(list);
        root.into_any_element()
    }

    pub fn open_player_from_history(
        &mut self,
        item: crate::backend::storage::HistoryItem,
        cx: &mut Context<Self>,
    ) {
        if item.source == "bangumi" {
            self.open_anime_overlay_resume(item, cx);
            return;
        }
        self.refresh_downloads(cx);
        let should_seek = item
            .position
            .map(|p| p > 3.0 && item.duration.map_or(true, |d| d <= 0.0 || p / d < 0.96))
            .unwrap_or(false);
        self.start_player(
            item.title.clone(),
            item.cover.clone().unwrap_or_default(),
            item.id.clone(),
            item.source.clone(),
            item.episode_index.unwrap_or(0) as usize,
            if should_seek {
                item.position.unwrap_or(0.0)
            } else {
                0.0
            },
            cx,
        );
    }
}

fn format_relative_time(created_at: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(created_at);
    let diff = now.saturating_sub(created_at);
    if diff < 60 {
        "刚刚".to_owned()
    } else if diff < 3600 {
        format!("{}分钟前", diff / 60)
    } else if diff < 86_400 {
        format!("{}小时前", diff / 3600)
    } else if diff < 604_800 {
        format!("{}天前", diff / 86_400)
    } else {
        format_date_utc(created_at)
    }
}

fn format_date_utc(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y}/{m}/{d}")
}

fn open_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn().is_ok()
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", path])
            .spawn()
            .is_ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = path;
        false
    }
}
