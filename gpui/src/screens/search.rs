//! 搜索: AppleCMS aggregation across enabled sources + Bangumi search.

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::api::{self, SearchGroup, SearchResult};
use crate::app::{NeoApp, Route};
use crate::components::poster::{PosterData, grid_card_width, search_anime_grid_columns};
use crate::ui::SegmentedOption;
use crate::ui::icons::Icon;
use crate::ui::{MotionGroupHoverExt, MotionHoverExt};

impl NeoApp {
    pub fn submit_search(&mut self, term: String, cx: &mut Context<Self>) {
        let term = term.trim().to_owned();
        if term.is_empty() {
            return;
        }
        if self.search.history.iter().position(|q| q == &term) != Some(0) {
            self.search.history.retain(|q| q != &term);
            self.search.history.insert(0, term.clone());
            self.search.history.truncate(20);
            save_history(&self.search.history);
        }
        self.search.query = term.clone();
        self.search_input
            .update(cx, |input, cx| input.set_value(term.clone(), cx));
        if self.route != Route::Search {
            self.navigate(Route::Search, cx);
        }
        if self.search.tab_anime {
            self.run_anime_search(term, cx);
        } else {
            self.run_search(term, cx);
        }
    }

    pub fn run_search(&mut self, term: String, cx: &mut Context<Self>) {
        let term = term.trim().to_owned();
        if term.is_empty() {
            return;
        }
        self.search.submitted = term.clone();
        self.search.has_searched = true;
        self.search.error = false;
        self.search.loading = true;
        self.search.token += 1;
        let token = self.search.token;
        let selected = self.settings.selected_apis();
        let custom = self.settings.custom_apis.clone();
        let yellow = self.settings.yellow_filter_enabled;
        let commentary = self.settings.commentary_filter_enabled;
        if selected.is_empty() {
            self.search.groups.clear();
            self.search.raw_results.clear();
            self.search.loading = false;
            cx.notify();
            return;
        }
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let results = api::search(&term, &selected, &custom, yellow, commentary).await;
            let _ = entity.update(cx, |app, cx| {
                if app.search.token != token {
                    return;
                }
                app.search.loading = false;
                if results.is_empty() {
                    app.search.raw_results.clear();
                    app.search.groups.clear();
                } else {
                    app.search.raw_results = results.clone();
                    app.search.groups =
                        api::group_and_score(&results, &app.search.latency, &term, false, &[]);
                }
                cx.notify();
            });
            if results.is_empty() {
                return;
            }
            // Measure uncached sources three at a time and re-rank live.
            let mut codes: Vec<String> = results.iter().map(|r| r.source_code.clone()).collect();
            codes.sort();
            codes.dedup();
            let mut tasks = tokio::task::JoinSet::new();
            for code in codes {
                if let Some(app) = entity.upgrade() {
                    let cached = app.read_with(cx, |app, _| app.search.latency.contains_key(&code));
                    if cached {
                        continue;
                    }
                }
                let custom_url = code
                    .strip_prefix("custom_")
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|i| custom.get(i))
                    .map(|site| site.api.clone());
                let source_id = if custom_url.is_some() {
                    "custom".to_owned()
                } else {
                    code.clone()
                };
                let code_for_task = code.clone();
                tasks.spawn(async move {
                    let result = api::probe_source(source_id, custom_url).await;
                    (code_for_task, result)
                });
                if tasks.len() >= 3 {
                    if let Some(Ok((code, result))) = tasks.join_next().await {
                        let _ = entity.update(cx, |app, cx| {
                            app.search.latency.insert(code, result.latency_ms);
                            if app.search.token == token && !app.search.raw_results.is_empty() {
                                let term = app.search.submitted.clone();
                                let raw = app.search.raw_results.clone();
                                app.search.groups = api::group_and_score(
                                    &raw,
                                    &app.search.latency,
                                    &term,
                                    false,
                                    &[],
                                );
                            }
                            cx.notify();
                        });
                    }
                }
            }
            while let Some(joined) = tasks.join_next().await {
                if let Ok((code, result)) = joined {
                    let _ = entity.update(cx, |app, cx| {
                        app.search.latency.insert(code, result.latency_ms);
                        if app.search.token == token && !app.search.raw_results.is_empty() {
                            let term = app.search.submitted.clone();
                            let raw = app.search.raw_results.clone();
                            app.search.groups =
                                api::group_and_score(&raw, &app.search.latency, &term, false, &[]);
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn run_anime_search(&mut self, term: String, cx: &mut Context<Self>) {
        self.search.submitted = term.clone();
        self.search.has_searched = true;
        self.search.anime_searched = false;
        self.search.anime_loading = true;
        self.search.anime_error = None;
        self.search.token += 1;
        let token = self.search.token;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let results =
                api::anime::search_subjects(Some(&term), "heat", "", None, None, 24, 0, false)
                    .await;
            let _ = entity.update(cx, |app, cx| {
                if app.search.token != token {
                    return;
                }
                app.search.anime_loading = false;
                app.search.anime_searched = true;
                match results {
                    Ok(items) => {
                        app.search.anime_error = None;
                        app.search.anime_results =
                            items.into_iter().filter(|s| !s.cover.is_empty()).collect();
                    }
                    Err(err) => {
                        app.search.anime_results.clear();
                        app.search.anime_error = Some(err.message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn render_search(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let tab_anime = self.search.tab_anime;
        let entity = cx.entity();
        let subtitle = if tab_anime {
            "按中文或日文名搜索番剧"
        } else {
            "搜索电影、剧集或关键词"
        };
        let header = div()
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(theme.s(12.0))
            .mb(theme.s(16.0))
            .child(crate::ui::page_title(&theme, "搜索", Some(subtitle)))
            .child(crate::ui::segmented(
                &theme,
                "search-tab",
                vec![
                    SegmentedOption {
                        value: false,
                        label: "影视".to_owned(),
                    },
                    SegmentedOption {
                        value: true,
                        label: "番剧".to_owned(),
                    },
                ],
                tab_anime,
                move |value, _, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.search.tab_anime = value;
                        let term = this.search.query.trim().to_owned();
                        if !term.is_empty() {
                            this.search_input
                                .update(cx, |input, cx| input.set_value(term.clone(), cx));
                            if value {
                                this.search.anime_results.clear();
                                this.search.anime_searched = false;
                                this.search.anime_error = None;
                                this.run_anime_search_pub(term, cx);
                            } else {
                                this.run_search(term, cx);
                            }
                        }
                        cx.notify();
                    });
                },
            ));

        let field = self.search_field(true, cx);
        let mut page = div().flex().flex_col().w_full().child(header).child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .max_w(theme.s(512.0))
                .mb(theme.s(16.0))
                .child(field),
        );

        if tab_anime {
            page = page.child(self.render_anime_results(cx));
        } else if !self.search.has_searched {
            page = page.child(self.render_search_landing(cx));
        } else if self.search.loading {
            let mut list = div().flex().flex_col().mt(theme.s(24.0)).gap(theme.s(2.0));
            for _ in 0..6 {
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.s(12.0))
                        .px(theme.s(8.0))
                        .py(theme.s(8.0))
                        .child(
                            div()
                                .w(theme.s(36.0))
                                .h(theme.s(54.0))
                                .rounded(theme.s(4.0))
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
                                ),
                        ),
                );
            }
            page = page.child(crate::ui::pulse(
                SharedString::from("search-skeleton"),
                list,
                1500,
            ));
        } else if self.search.error {
            let entity = cx.entity();
            let term = self.search.submitted.clone();
            let empty = crate::ui::empty_state(
                &theme,
                Some(Icon::Film),
                "搜索失败",
                Some("网络连接异常或片源暂时无响应。检查网络后重试。"),
            )
            .child(
                div()
                    .id("search-retry")
                    .mt(theme.s(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(theme.s(36.0))
                    .px(theme.s(16.0))
                    .rounded(theme.s(8.0))
                    .bg(theme.accent)
                    .text_color(theme.accent_label)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.opacity(0.93))
                    .on_click(move |_, _, app| {
                        let term = term.clone();
                        let _ = entity.update(app, |this, cx| this.run_search(term.clone(), cx));
                    })
                    .child("重试"),
            );
            page = page.child(empty);
        } else if self.search.groups.is_empty() {
            let selected_empty = self.settings.selected_apis().is_empty();
            let title = if selected_empty {
                "还没有启用片源".to_owned()
            } else {
                format!("没有找到「{}」", self.search.submitted)
            };
            let desc = if selected_empty {
                "去设置里勾选至少一个片源，然后重新搜索。"
            } else {
                "换个更短的关键词，或者在设置里增加片源。"
            };
            let entity = cx.entity();
            let empty = crate::ui::empty_state(&theme, Some(Icon::Film), &title, Some(desc)).child(
                div()
                    .id("search-open-settings")
                    .mt(theme.s(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(theme.s(36.0))
                    .px(theme.s(16.0))
                    .rounded(theme.s(8.0))
                    .bg(theme.accent)
                    .text_color(theme.accent_label)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.opacity(0.93))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| this.navigate(Route::Settings, cx));
                    })
                    .child("打开设置"),
            );
            page = page.child(empty);
        } else {
            let groups = self.search.groups.clone();
            let count_line = div()
                .flex()
                .items_center()
                .gap(theme.s(4.0))
                .text_size(theme.footnote())
                .text_color(theme.label_3)
                .child("找到")
                .child(
                    div()
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label)
                        .child(groups.len().to_string()),
                )
                .child("部影片");
            let mut head = div()
                .flex()
                .items_center()
                .justify_between()
                .mt(theme.s(24.0))
                .child(count_line);
            if self.search.query != self.search.submitted {
                head = head.child(
                    div()
                        .text_size(theme.footnote())
                        .text_color(theme.label_3)
                        .child(format!("“{}”", self.search.submitted)),
                );
            }
            let mut list = div().flex().flex_col().mt(theme.s(6.0));
            for (index, group) in groups.into_iter().enumerate() {
                let subject = api::DoubanSubject {
                    id: group.id.clone(),
                    title: group.name.clone(),
                    cover: group.cover.clone().unwrap_or_default(),
                    cover_url: group.cover.clone(),
                    rate: String::new(),
                    types: Some(group.tags.clone()),
                    ..Default::default()
                };
                let cover_url = group.cover.clone().unwrap_or_default();
                let entity = cx.entity();
                let title = group.name.clone();
                let type_name = group.type_name.clone().unwrap_or_default();
                let meta = [group.year.clone().unwrap_or_default(), type_name]
                    .into_iter()
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let cover = div()
                    .w(theme.s(36.0))
                    .h(theme.s(54.0))
                    .flex_none()
                    .rounded(theme.s(5.0))
                    .bg(theme.fill_2);
                let cover = if !cover_url.is_empty() {
                    cover.child(self.image_element_rounded(
                        &cover_url,
                        Some("https://movie.douban.com/"),
                        Some(theme.s(5.0)),
                        cx,
                    ))
                } else {
                    cover
                };
                let group_name = SharedString::from(format!("search-row-group-{}", group.id));
                let row = div()
                    .id(SharedString::from(format!("search-group-{}", group.id)))
                    .group(group_name.clone())
                    .flex()
                    .items_center()
                    .gap(theme.s(12.0))
                    .px(theme.s(8.0))
                    .py(theme.s(8.0))
                    .rounded(theme.s(8.0))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover_with_id(
                        SharedString::from(format!("search-group-hover-{}", group.id)),
                        move |s| s.bg(theme.fill),
                    )
                    .child(cover)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_size(theme.body())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label)
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .mt(theme.s(2.0))
                                    .text_size(theme.footnote())
                                    .text_color(theme.label_3)
                                    .truncate()
                                    .child(if meta.is_empty() {
                                        "可播放".to_owned()
                                    } else {
                                        meta
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(theme.s(32.0))
                            .rounded(theme.s(8.0))
                            .bg(theme.fill)
                            .motion_group_hover_with_id(
                                SharedString::from(format!("search-play-group-{}", group.id)),
                                group_name.clone(),
                                move |s| s.bg(theme.accent).text_color(theme.accent_label),
                            )
                            .child({
                                let from = theme.label_2;
                                let to = theme.accent_label;
                                crate::ui::effects::group_hover_animate(
                                    SharedString::from(format!("search-play-icon-{}", group.id)),
                                    group_name.clone(),
                                    Icon::Play.el(12.0 * theme.scale, from, true),
                                    crate::ui::effects::SPRING_SNAPPY,
                                    move |el, t| {
                                        el.text_color(crate::ui::effects::blend_hsla(from, to, t))
                                    },
                                )
                            }),
                    )
                    .on_click(move |_, _, app| {
                        let subject = subject.clone();
                        let _ = entity.update(app, |this, cx| {
                            this.open_source_overlay(subject.clone(), cx)
                        });
                    });
                let row = row.bind_hover_group(group_name);
                let mut wrapper = div();
                if index > 0 {
                    let mut border = theme.sep;
                    border.a *= 0.6;
                    wrapper = wrapper.border_t_1().border_color(border);
                }
                list = list.child(wrapper.child(row));
            }
            page = page.child(head).child(list);
        }

        if self.search.loading && self.search.has_searched && !tab_anime {
            page = page.child(
                div()
                    .mt(theme.s(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::ui::spinner(&theme, 16.0 * theme.scale)),
            );
        }

        page.into_any_element()
    }

    fn render_search_landing(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        if self.search.history.is_empty() {
            return div()
                .w_full()
                .mt(theme.s(32.0))
                .child(crate::ui::empty_state(
                    &theme,
                    Some(Icon::Search),
                    "搜一部想看的",
                    Some("输入片名，NeoTV 会同时查询启用的片源，并按线路速度排好播放顺序。"),
                ))
                .into_any_element();
        }
        let history = self.search.history.clone();
        let mut root = div().flex().flex_col().w_full().mt(theme.s(32.0));
        let clear_entity = cx.entity();
        root = root.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb(theme.s(12.0))
                .child(
                    div()
                        .text_size(theme.footnote())
                        .font_weight(FontWeight(600.0))
                        .text_color(theme.label_2)
                        .child("最近搜索"),
                )
                .child(
                    div()
                        .id("search-history-clear")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(theme.s(28.0))
                        .px(theme.s(8.0))
                        .rounded(theme.s(8.0))
                        .text_size(theme.footnote())
                        .text_color(theme.label_3)
                        .cursor(CursorStyle::PointingHand)
                        .motion_hover(|s| s.text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let _ = clear_entity.update(app, |this, cx| {
                                this.show_modal(
                                    crate::state::ModalInfo {
                                        title: "清空搜索记录".to_owned(),
                                        content: format!(
                                            "将删除全部 {} 条最近搜索记录，无法恢复。",
                                            this.search.history.len()
                                        ),
                                        confirm_text: Some("清空记录".to_owned()),
                                        cancel_text: Some("取消".to_owned()),
                                        action: crate::state::ModalAction::ClearSearchHistory,
                                    },
                                    cx,
                                );
                            });
                        })
                        .child("清空"),
                ),
        );
        let mut chips = div().flex().flex_wrap().gap(theme.s(8.0));
        for term in history {
            let entity = cx.entity();
            let term_for_click = term.clone();
            let entity_remove = cx.entity();
            let mut chip = div()
                .id(SharedString::from(format!("hist-{term}")))
                .flex()
                .items_center()
                .h(theme.s(28.0))
                .rounded_full()
                .border_1()
                .border_color(theme.sep)
                .bg(theme.fill)
                .motion_hover(|s| s.bg(theme.fill_2))
                .text_size(theme.footnote());
            chip = chip
                .child(
                    div()
                        .id(SharedString::from(format!("hist-q-{term}")))
                        .flex()
                        .items_center()
                        .h_full()
                        .pl(theme.s(12.0))
                        .pr(theme.s(4.0))
                        .py(theme.s(4.0))
                        .text_color(theme.label)
                        .cursor(CursorStyle::PointingHand)
                        .on_click(move |_, _, app| {
                            let term = term_for_click.clone();
                            let _ =
                                entity.update(app, |this, cx| this.submit_search(term.clone(), cx));
                        })
                        .child(term.clone()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("hist-x-{term}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.s(28.0))
                        .rounded_full()
                        .text_color(theme.label_3)
                        .cursor(CursorStyle::PointingHand)
                        .motion_hover(|s| s.text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let term = term.clone();
                            let _ = entity_remove.update(app, |this, cx| {
                                this.search.history.retain(|q| q != &term);
                                save_history(&this.search.history);
                                cx.notify();
                            });
                        })
                        .child(Icon::Close.el(12.0 * theme.scale, theme.label_3, false)),
                );
            chips = chips.child(chip);
        }
        root = root.child(chips);
        root.into_any_element()
    }

    fn render_anime_results(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let submitted = self.search.submitted.trim().to_owned();
        if submitted.is_empty() {
            return crate::ui::empty_state(
                &theme,
                Some(Icon::Search),
                "输入番剧名开始查找",
                Some("在上面的搜索框输入中文或日文番剧名，按回车搜索 Bangumi 目录。"),
            )
            .into_any_element();
        }
        if self.search.anime_loading {
            let columns = search_anime_grid_columns(self.width);
            let gap = 12.0 * theme.scale;
            let card_w = grid_card_width(self.page_inner_width(Route::Search), columns, gap);
            let mut grid = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_x(px(gap))
                .gap_y(theme.s(20.0));
            for _ in 0..12 {
                grid = grid.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme.s(8.0))
                        .child(
                            div()
                                .w(px(card_w))
                                .h(px(card_w * 1.5))
                                .rounded(theme.s(12.0))
                                .bg(theme.fill),
                        )
                        .child(
                            div()
                                .w(px(card_w * 0.75))
                                .h(theme.s(12.0))
                                .rounded_full()
                                .bg(theme.fill),
                        )
                        .child(
                            div()
                                .w(px(card_w * 0.5))
                                .h(theme.s(10.0))
                                .rounded_full()
                                .bg(theme.fill),
                        ),
                );
            }
            return crate::ui::pulse(SharedString::from("anime-search-skeleton"), grid, 1500)
                .into_any_element();
        }
        if let Some(error) = self.search.anime_error.clone() {
            let entity = cx.entity();
            let q = submitted.clone();
            return div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(theme.s(12.0))
                .gap_y(theme.s(8.0))
                .px(theme.s(14.0))
                .py(theme.s(12.0))
                .rounded(theme.s(10.0))
                .border_1()
                .border_color(theme.sep)
                .bg({
                    let mut c = theme.fill;
                    c.a *= 0.4;
                    c
                })
                .child(Icon::Alert.el(16.0 * theme.scale, theme.label_3, false))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_size(theme.subhead())
                                .font_weight(FontWeight(500.0))
                                .text_color(theme.label)
                                .child("取不到番剧结果"),
                        )
                        .child(
                            div()
                                .mt(theme.s(2.0))
                                .text_size(theme.footnote())
                                .line_height(relative(1.625))
                                .text_color(theme.label_3)
                                .child(error),
                        ),
                )
                .child(
                    div()
                        .id("anime-search-retry")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(theme.s(36.0))
                        .px(theme.s(14.0))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.sep)
                        .bg({
                            let mut c = theme.fill;
                            c.a *= 0.6;
                            c
                        })
                        .text_size(theme.subhead())
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label)
                        .cursor(CursorStyle::PointingHand)
                        .motion_hover(|s| s.bg(theme.fill_2))
                        .on_click(move |_, _, app| {
                            let q = q.clone();
                            let _ = entity
                                .update(app, |this, cx| this.run_anime_search_pub(q.clone(), cx));
                        })
                        .child("重试"),
                )
                .into_any_element();
        }
        if !self.search.anime_searched {
            return div().into_any_element();
        }
        if self.search.anime_results.is_empty() {
            let title = format!("没有找到「{submitted}」");
            return crate::ui::empty_state(
                &theme,
                Some(Icon::Film),
                &title,
                Some("换个更短的关键词再试试，或者去浏览页按标签翻找。"),
            )
            .into_any_element();
        }
        let columns = search_anime_grid_columns(self.width);
        let gap = 12.0 * theme.scale;
        let card_w = grid_card_width(self.page_inner_width(Route::Search), columns, gap);
        let items = self.search.anime_results.clone();
        let count = items.len();
        let mut grid = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(px(gap))
            .gap_y(theme.s(20.0));
        for subject in items {
            let genre = if !subject.platform.is_empty() {
                subject.platform.clone()
            } else if let Some(tag) = subject.tags.first() {
                tag.clone()
            } else {
                "番剧".to_owned()
            };
            let caption = [
                subject.air_date.get(..4).unwrap_or("").to_owned(),
                genre,
                if subject.eps > 0 {
                    format!("{} 集", subject.eps)
                } else {
                    String::new()
                },
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            let play = subject.clone();
            let card = self.poster_card(
                PosterData {
                    key: format!("search-anime-{}", subject.id),
                    title: subject.title.clone(),
                    art: subject.cover.clone(),
                    rating: if subject.score > 0.0 {
                        format!("{:.1}", subject.score)
                    } else {
                        String::new()
                    },
                    caption,
                    referer: None,
                    context_menu: None,
                },
                card_w,
                move |this, cx| this.open_anime_overlay(play.clone(), cx),
                cx,
            );
            grid = grid.child(card);
        }
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.s(4.0))
                    .mb(theme.s(12.0))
                    .text_size(theme.footnote())
                    .text_color(theme.label_3)
                    .child(
                        div()
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label)
                            .child(count.to_string()),
                    )
                    .child("部番剧 · Bangumi 目录"),
            )
            .child(grid)
            .into_any_element()
    }

    pub fn run_anime_search_pub(&mut self, term: String, cx: &mut Context<Self>) {
        self.run_anime_search(term, cx);
    }
}

fn save_history(history: &[String]) {
    crate::app::save_search_history(history);
}

#[allow(dead_code)]
fn _keep(_: Option<SearchGroup>, _: Option<SearchResult>) {}
