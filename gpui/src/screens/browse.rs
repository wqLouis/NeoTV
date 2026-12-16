//! 浏览：豆瓣类型筛选 + 番剧 Bangumi 发现网格。

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px,
};

use crate::api;
use crate::api::anime::BangumiSubject;
use crate::app::{BrowseKind, NeoApp, Route};
use crate::components::poster::{
    PosterData, grid_card_width, grid_columns, subject_menu_anime, subject_menu_douban,
};
use crate::ui::SegmentedOption;
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionStateExt};

impl NeoApp {
    pub fn load_browse(&mut self, cx: &mut Context<Self>, more: bool) {
        if self.browse.loading || self.browse.loading_more {
            return;
        }
        let offset = if more { self.browse.offset } else { 0 };
        let was_refresh = !more && self.browse.refreshing;
        if !more {
            self.browse.token += 1;
            self.browse.offset = 0;
            self.browse.dry_pages = 0;
            self.browse.loading = !was_refresh;
            self.browse.failed = false;
            self.browse.has_more = true;
            self.browse.last_auto_load_y = f32::NEG_INFINITY;
            if !was_refresh {
                self.browse.items.clear();
                self.browse.anime_items.clear();
            }
        } else {
            self.browse.loading_more = true;
        }
        let token = self.browse.token;
        let kind = self.browse.kind;
        let sort = self.browse.sort;
        let range = format!(
            "{},10",
            if self.browse.range > 0.0 {
                format_rating_query(self.browse.range)
            } else {
                "0".to_owned()
            }
        );
        let genre = self.browse.genre.clone();
        let country = self.browse.country.clone();
        let anime_sort = self.browse.anime_sort.clone();
        let tag = self.browse.tag.clone();
        let score = if self.browse.score > 0.0 {
            Some(self.browse.score as u8)
        } else {
            None
        };
        let year = self.browse.year.parse::<u16>().ok();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| match kind {
            BrowseKind::Anime => {
                let has_filters = !tag.is_empty() || score.is_some() || year.is_some();
                let request_sort = if anime_sort == "date" {
                    "heat"
                } else {
                    anime_sort.as_str()
                };
                let outcome = if !has_filters && request_sort != "rank" {
                    api::anime::trending(Some(24), offset, was_refresh).await
                } else {
                    api::anime::search_subjects(
                        None,
                        request_sort,
                        &tag,
                        score,
                        year,
                        24,
                        offset,
                        was_refresh,
                    )
                    .await
                };
                let (mut page, request_failed) = match outcome {
                    Ok(page) => (page, false),
                    Err(_) => (Vec::new(), true),
                };
                if anime_sort == "date" {
                    page.sort_by(|a, b| b.air_date.cmp(&a.air_date));
                }
                let raw_len = page.len();
                let usable: Vec<BangumiSubject> =
                    page.into_iter().filter(|s| !s.cover.is_empty()).collect();
                let entity = entity.clone();
                let _ = entity.update(cx, |app, cx| {
                    if app.browse.token != token {
                        return;
                    }
                    if more {
                        let seen: std::collections::HashSet<u32> =
                            app.browse.anime_items.iter().map(|s| s.id).collect();
                        let fresh: Vec<BangumiSubject> = usable
                            .into_iter()
                            .filter(|s| !seen.contains(&s.id))
                            .collect();
                        let fresh_count = fresh.len();
                        app.browse.anime_items.extend(fresh);
                        app.browse.dry_pages = if fresh_count > 0 {
                            0
                        } else {
                            app.browse.dry_pages + 1
                        };
                        app.browse.has_more = raw_len > 0 && app.browse.dry_pages < 2;
                        app.browse.loading_more = false;
                    } else {
                        app.browse.refreshing = false;
                        app.browse.loading = false;
                        if request_failed && was_refresh && !app.browse.anime_items.is_empty() {
                            app.toast_error("番剧刷新失败，仍显示已有内容", None, cx);
                        } else {
                            if request_failed && was_refresh {
                                app.toast_error("番剧刷新失败，仍显示已有内容", None, cx);
                            } else if was_refresh && !request_failed {
                                app.toast_success("已刷新", cx);
                            }
                            app.browse.anime_items = usable;
                            app.browse.dry_pages = 0;
                            app.browse.has_more = raw_len > 0;
                            app.browse.failed = !more && request_failed;
                        }
                    }
                    app.browse.offset = offset + raw_len;
                    cx.notify();
                });
            }
            _ => {
                let (items, request_failed) = if kind == BrowseKind::Tv {
                    let tag = if genre.is_empty() {
                        "热门".to_owned()
                    } else {
                        genre.clone()
                    };
                    let sort_name = match sort {
                        'R' => "time",
                        'S' => "rank",
                        _ => "recommend",
                    };
                    match api::search_subjects("tv", &tag, sort_name, 24, offset, was_refresh).await
                    {
                        Ok(items) => (items, false),
                        Err(_) => (Vec::new(), true),
                    }
                } else {
                    let sort_name = match sort {
                        'R' => "R",
                        'S' => "S",
                        _ => "T",
                    };
                    let items = api::search_douban(
                        sort_name,
                        &range,
                        "",
                        offset,
                        &genre,
                        &country,
                        "movie",
                        was_refresh,
                    )
                    .await;
                    (items, false)
                };
                let raw_len = items.len();
                let usable: Vec<api::DoubanSubject> =
                    items.into_iter().filter(|s| !s.cover.is_empty()).collect();
                let entity = entity.clone();
                let _ = entity.update(cx, |app, cx| {
                    if app.browse.token != token {
                        return;
                    }
                    if more {
                        let seen: std::collections::HashSet<String> =
                            app.browse.items.iter().map(|s| s.id.clone()).collect();
                        let fresh = usable.iter().filter(|s| !seen.contains(&s.id)).count();
                        app.browse
                            .items
                            .extend(usable.into_iter().filter(|s| !seen.contains(&s.id)));
                        app.browse.dry_pages = if fresh > 0 {
                            0
                        } else {
                            app.browse.dry_pages + 1
                        };
                        app.browse.has_more = raw_len > 0 && app.browse.dry_pages < 2;
                        app.browse.loading_more = false;
                    } else {
                        app.browse.refreshing = false;
                        app.browse.loading = false;
                        if usable.is_empty() && was_refresh && !app.browse.items.is_empty() {
                            app.toast_error("刷新失败，仍显示已有内容", None, cx);
                        } else {
                            if was_refresh && !usable.is_empty() {
                                app.toast_success("已刷新", cx);
                            }
                            app.browse.items = usable;
                            app.browse.dry_pages = 0;
                            app.browse.has_more = raw_len > 0;
                            app.browse.failed =
                                !more && (request_failed || app.browse.items.is_empty());
                        }
                    }
                    app.browse.offset = offset + raw_len;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn refresh_browse(&mut self, cx: &mut Context<Self>) {
        if self.browse.refreshing || self.browse.loading || self.browse.loading_more {
            return;
        }
        self.browse.refreshing = true;
        self.load_browse(cx, false);
        cx.notify();
    }

    pub fn browse_query_string(&self) -> String {
        let b = &self.browse;
        let mut parts: Vec<String> = Vec::new();
        if b.kind == BrowseKind::Anime {
            parts.push("type=anime".to_owned());
            if b.anime_sort != "heat" {
                parts.push(format!("sort={}", b.anime_sort));
            }
            if !b.tag.is_empty() {
                parts.push(format!("tag={}", api::url_encode(&b.tag)));
            }
            if b.score > 0.0 {
                parts.push(format!("score={}", format_rating_query(b.score)));
            }
            if !b.year.is_empty() {
                parts.push(format!("year={}", b.year));
            }
        } else {
            if b.kind != BrowseKind::Movie {
                parts.push("type=tv".to_owned());
            }
            if b.sort != 'T' {
                parts.push(format!("sort={}", b.sort));
            }
            if !b.genre.is_empty() {
                parts.push(format!("genre={}", api::url_encode(&b.genre)));
            }
            if !b.country.is_empty() {
                parts.push(format!("country={}", api::url_encode(&b.country)));
            }
            if b.range > 0.0 {
                parts.push(format!("range={},10", format_rating_query(b.range)));
            }
        }
        parts.join("&")
    }

    pub fn apply_browse_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let pairs: Vec<(&str, &str)> = query
            .split('&')
            .map(|pair| {
                let mut kv = pair.splitn(2, '=');
                (kv.next().unwrap_or(""), kv.next().unwrap_or(""))
            })
            .collect();
        let kind = pairs
            .iter()
            .find_map(|(key, value)| match *key {
                "type" if *value == "tv" => Some(BrowseKind::Tv),
                "type" if *value == "anime" => Some(BrowseKind::Anime),
                "type" if *value == "movie" => Some(BrowseKind::Movie),
                _ => None,
            })
            .unwrap_or(BrowseKind::Movie);
        self.browse.kind = kind;
        self.browse.sort = 'T';
        self.browse.genre.clear();
        self.browse.country.clear();
        self.browse.range = 0.0;
        self.browse.anime_sort = "heat".to_owned();
        self.browse.tag.clear();
        self.browse.score = 0.0;
        self.browse.year.clear();
        let genres = api::douban_genres();
        let years = anime_year_options();
        for (key, value) in pairs {
            match key {
                "sort" => {
                    if kind == BrowseKind::Anime {
                        if matches!(value, "heat" | "rank" | "date") {
                            self.browse.anime_sort = value.to_owned();
                        }
                    } else {
                        match value {
                            "R" => self.browse.sort = 'R',
                            "S" => self.browse.sort = 'S',
                            _ => {}
                        }
                    }
                }
                "genre" => {
                    let value = percent_decode(value);
                    if kind == BrowseKind::Tv {
                        if api::TV_TAGS.contains(&value.as_str()) {
                            self.browse.genre = value;
                        }
                    } else if kind == BrowseKind::Movie && genres.contains(&value.as_str()) {
                        self.browse.genre = value;
                    }
                }
                "country" if kind != BrowseKind::Anime => {
                    self.browse.country = percent_decode(value);
                }
                "range" if kind != BrowseKind::Anime => {
                    let min = parse_min_rating(value);
                    if min > 0.0 {
                        self.browse.range = min;
                    }
                }
                "tag" if kind == BrowseKind::Anime => {
                    let value = percent_decode(value);
                    if ANIME_TAG_VALUES.contains(&value.as_str()) {
                        self.browse.tag = value;
                    }
                }
                "score" if kind == BrowseKind::Anime => {
                    let min = parse_min_rating(value);
                    if min > 0.0 {
                        self.browse.score = min;
                    }
                }
                "year" if kind == BrowseKind::Anime => {
                    if years
                        .iter()
                        .any(|(year_value, _)| !year_value.is_empty() && *year_value == value)
                    {
                        self.browse.year = value.to_owned();
                    }
                }
                _ => {}
            }
        }
        self.navigate(Route::Browse, cx);
        self.browse.items.clear();
        self.browse.anime_items.clear();
        self.browse.loading = false;
        self.load_browse(cx, false);
    }

    fn reset_browse(&mut self, cx: &mut Context<Self>) {
        self.browse.offset = 0;
        self.browse.items.clear();
        self.browse.anime_items.clear();
        self.browse.loading = false;
        self.load_browse(cx, false);
        cx.notify();
    }

    pub fn render_browse(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if !self.browse.loading
            && self.browse.items.is_empty()
            && self.browse.anime_items.is_empty()
            && self.browse.token == 0
        {
            self.load_browse(cx, false);
        }
        let theme = self.theme.clone();
        let kind = self.browse.kind;
        let entity = cx.entity();
        let active_filters = self.active_filters();

        let kind_control = crate::ui::segmented(
            &theme,
            "browse-kind",
            vec![
                SegmentedOption {
                    value: BrowseKind::Movie,
                    label: "电影".to_owned(),
                },
                SegmentedOption {
                    value: BrowseKind::Tv,
                    label: "剧集".to_owned(),
                },
                SegmentedOption {
                    value: BrowseKind::Anime,
                    label: "番剧".to_owned(),
                },
            ],
            kind,
            {
                let entity = entity.clone();
                move |value, _, app| {
                    let _ = entity.update(app, |this, cx| this.apply_kind(value, cx));
                }
            },
        );

        let subtitle = match kind {
            BrowseKind::Movie => "翻阅豆瓣电影目录",
            BrowseKind::Tv => "翻阅豆瓣剧集目录",
            BrowseKind::Anime => "翻阅 Bangumi 番剧",
        };
        let refresh_entity = cx.entity();
        let refresh_icon = if self.browse.refreshing {
            crate::ui::spinner(&theme, 16.0 * theme.scale).into_any_element()
        } else {
            Icon::Refresh
                .el(16.0 * theme.scale, theme.label_2, false)
                .into_any_element()
        };
        let header = div()
            .flex()
            .items_end()
            .justify_between()
            .gap(theme.s(12.0))
            .mb(theme.s(16.0))
            .child(crate::ui::page_title(&theme, "浏览", Some(subtitle)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(theme.s(8.0))
                    .child(kind_control)
                    .child(
                        div()
                            .id("browse-refresh")
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(theme.s(36.0))
                            .rounded_full()
                            .bg(theme.glass)
                            .border_1()
                            .border_color(theme.glass_line)
                            .text_color(theme.label_2)
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.text_color(theme.label))
                            .on_click(move |_, _, app| {
                                let _ =
                                    refresh_entity.update(app, |this, cx| this.refresh_browse(cx));
                            })
                            .child(refresh_icon),
                    ),
            );

        let sort_control = if kind == BrowseKind::Anime {
            let entity = entity.clone();
            crate::ui::segmented(
                &theme,
                "browse-anime-sort",
                vec![
                    SegmentedOption {
                        value: "heat".to_owned(),
                        label: "热度".to_owned(),
                    },
                    SegmentedOption {
                        value: "rank".to_owned(),
                        label: "排名".to_owned(),
                    },
                    SegmentedOption {
                        value: "date".to_owned(),
                        label: "首播".to_owned(),
                    },
                ],
                self.browse.anime_sort.clone(),
                move |value, _, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.browse.anime_sort = value;
                        this.reset_browse(cx);
                    });
                },
            )
            .into_any_element()
        } else {
            let entity = entity.clone();
            crate::ui::segmented(
                &theme,
                "browse-sort",
                vec![
                    SegmentedOption {
                        value: 'T',
                        label: "热门".to_owned(),
                    },
                    SegmentedOption {
                        value: 'R',
                        label: "最新".to_owned(),
                    },
                    SegmentedOption {
                        value: 'S',
                        label: "高分".to_owned(),
                    },
                ],
                self.browse.sort,
                move |value, _, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.browse.sort = value;
                        this.reset_browse(cx);
                    });
                },
            )
            .into_any_element()
        };

        let filter_entity = cx.entity();
        let has_filters = !active_filters.is_empty();
        let filter_btn = div()
            .id("browse-filter-open")
            .flex()
            .flex_none()
            .items_center()
            .gap(theme.s(6.0))
            .h(theme.s(32.0))
            .px(theme.s(14.0))
            .rounded_full()
            .bg(theme.glass)
            .border_1()
            .border_color(theme.glass_line)
            .text_size(theme.subhead())
            .font_weight(FontWeight(500.0))
            .cursor(CursorStyle::PointingHand)
            .on_click(move |_, _, app| {
                let _ = filter_entity.update(app, |this, cx| {
                    this.browse.filters_open = true;
                    this.browse.filters_closing = false;
                    cx.notify();
                });
            })
            .child(Icon::Filter.el(
                14.0 * theme.scale,
                if has_filters {
                    theme.accent_text
                } else {
                    theme.label_2
                },
                true,
            ))
            .child(div().child("筛选"));
        let filter_btn = filter_btn
            .text_color(theme.label_2)
            .motion_state_with_id("browse-filter-active", has_filters, move |s| {
                s.bg(theme.accent_soft)
                    .text_color(theme.accent_text)
                    .border_color(theme.accent_soft)
            })
            .motion_hover_with_id("browse-filter-hover", move |s| {
                if has_filters {
                    s
                } else {
                    s.text_color(theme.label)
                }
            })
            .children(has_filters.then(|| {
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(theme.s(6.0))
                    .rounded_full()
                    .bg(theme.accent)
                    .text_size(theme.caption())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.accent_label)
                    .child(active_filters.len().to_string())
            }));

        let mut toolbar_right = div()
            .flex()
            .items_center()
            .gap(theme.s(8.0))
            .child(filter_btn);
        let query = self.browse_query_string();
        let pinned = self.pins().iter().any(|p| p.query == query);
        if self.sidebar_visible() {
            let pin_entity = cx.entity();
            let pin_icon_from = theme.label_2;
            let pin_icon_to = theme.accent_text;
            let pin_icon = crate::ui::effects::animate_bool(
                "browse-pin-icon",
                pinned,
                Icon::Pin.el(14.0 * theme.scale, pin_icon_from, pinned),
                crate::ui::effects::spring_snappy(),
                move |el, t| {
                    el.text_color(crate::ui::effects::blend_hsla(
                        pin_icon_from,
                        pin_icon_to,
                        t,
                    ))
                },
            );
            let pin_label = crate::ui::fade_in(
                SharedString::from(format!("browse-pin-label-{pinned}")),
                div().child(if pinned {
                    "已固定"
                } else {
                    "固定到边栏"
                }),
                160,
            );
            toolbar_right = toolbar_right.child(
                div()
                    .id("browse-pin-toggle")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(theme.s(6.0))
                    .h(theme.s(32.0))
                    .px(theme.s(12.0))
                    .rounded_full()
                    .bg(theme.glass)
                    .border_1()
                    .border_color(theme.glass_line)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_2)
                    .cursor(CursorStyle::PointingHand)
                    .motion_state_with_id("browse-pin-active", pinned, move |s| {
                        s.bg(theme.accent_soft)
                            .border_color(theme.accent_soft)
                            .text_color(theme.accent_text)
                    })
                    .motion_hover_with_id("browse-pin-hover", move |s| {
                        if pinned {
                            s.opacity(0.9)
                        } else {
                            s.text_color(theme.label)
                        }
                    })
                    .on_click(move |_, _, app| {
                        let _ = pin_entity.update(app, |this, cx| this.toggle_pin(cx));
                    })
                    .child(pin_icon)
                    .child(pin_label),
            );
        }
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme.s(8.0))
            .mb(theme.s(12.0))
            .child(sort_control)
            .child(toolbar_right);

        let mut page = div()
            .flex()
            .flex_col()
            .w_full()
            .child(header)
            .child(toolbar);

        if !active_filters.is_empty() {
            let mut chips = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme.s(6.0))
                .mb(theme.s(12.0));
            for (key, label) in &active_filters {
                let entity = cx.entity();
                let key_owned = key.clone();
                let chip = div()
                    .id(SharedString::from(format!("active-filter-{key}")))
                    .flex()
                    .items_center()
                    .gap(theme.s(4.0))
                    .h(theme.s(28.0))
                    .pl(theme.s(12.0))
                    .pr(theme.s(8.0))
                    .rounded_full()
                    .bg(theme.fill_2)
                    .text_size(theme.footnote())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label)
                    .cursor(CursorStyle::PointingHand)
                    .on_click(move |_, _, app| {
                        let key = key_owned.clone();
                        let _ = entity.update(app, |this, cx| this.clear_filter(&key, cx));
                    })
                    .child(label.clone())
                    .child(Icon::Close.el(11.0 * theme.scale, theme.label, true));
                chips = chips.child(crate::ui::fade_in(
                    SharedString::from(format!("active-filter-chip-{key}-enter")),
                    chip,
                    160,
                ));
            }
            let entity = cx.entity();
            chips = chips.child(
                div()
                    .id("browse-filter-reset")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(theme.s(28.0))
                    .px(theme.s(10.0))
                    .rounded_full()
                    .text_size(theme.footnote())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_3)
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.text_color(theme.label))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| this.reset_filters(cx));
                    })
                    .child("重置"),
            );
            page = page.child(chips);
        }

        let columns = grid_columns(self.width);
        let gap = 12.0 * theme.scale;
        let card_w = grid_card_width(self.page_inner_width(Route::Browse), columns, gap);
        let existing_count = if kind == BrowseKind::Anime {
            self.browse.anime_items.len()
        } else {
            self.browse.items.len()
        };

        if kind == BrowseKind::Anime {
            let items = self.browse.anime_items.clone();
            if self.browse.failed && items.is_empty() {
                let entity_retry = cx.entity();
                let mut empty = crate::ui::empty_state(
                    &theme,
                    Some(Icon::Film),
                    "取不到番剧列表",
                    Some("Bangumi 没有回答。检查网络连接后重试，当前的筛选条件会保留。"),
                );
                empty = empty.child(
                    div()
                        .id("browse-anime-retry")
                        .mt(theme.s(16.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(theme.s(32.0))
                        .px(theme.s(14.0))
                        .rounded(theme.s(8.0))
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
                            let _ = entity_retry.update(app, |this, cx| this.reset_browse(cx));
                        })
                        .child("重新载入"),
                );
                page = page.child(empty);
            } else if self.browse.loading && items.is_empty() {
                page = page.child(self.skeleton_grid(card_w, columns * 2));
            } else if items.is_empty() {
                let filtered = !self.browse.tag.is_empty()
                    || self.browse.score > 0.0
                    || !self.browse.year.is_empty()
                    || self.browse.anime_sort != "heat";
                let entity_reset = cx.entity();
                let mut empty = if filtered {
                    crate::ui::empty_state(
                        &theme,
                        Some(Icon::Search),
                        "没有匹配的番剧",
                        Some("换个标签、年份或评分再看看，也可以清除筛选回到本周热门。"),
                    )
                } else {
                    crate::ui::empty_state(
                        &theme,
                        Some(Icon::Film),
                        "Bangumi 暂时没有番剧",
                        Some("本周热门是空的，可能是 Bangumi 服务暂时不可用。稍后重试。"),
                    )
                };
                empty = empty.child(
                    div()
                        .id("browse-anime-empty-action")
                        .mt(theme.s(16.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(theme.s(32.0))
                        .px(theme.s(14.0))
                        .rounded(theme.s(8.0))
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
                            let _ = entity_reset.update(app, |this, cx| {
                                if filtered {
                                    this.reset_filters(cx)
                                } else {
                                    this.reset_browse(cx)
                                }
                            });
                        })
                        .child(if filtered { "清除筛选" } else { "重试" }),
                );
                page = page.child(empty);
            } else {
                let mut grid = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_x(px(gap))
                    .gap_y(theme.s(20.0));
                for subject in items {
                    let fav = self
                        .user
                        .storage
                        .favourites_get_all()
                        .iter()
                        .any(|f| f.id == subject.id.to_string() && f.source == "bangumi");
                    let menu = subject_menu_anime(&subject, fav);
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
                            key: format!("browse-anime-{}", subject.id),
                            title: subject.title.clone(),
                            art: subject.cover.clone(),
                            rating: if subject.score > 0.0 {
                                format!("{:.1}", subject.score)
                            } else {
                                String::new()
                            },
                            caption,
                            referer: None,
                            context_menu: Some(menu),
                        },
                        card_w,
                        move |this, cx| this.open_anime_overlay(play.clone(), cx),
                        cx,
                    );
                    grid = grid.child(card);
                }
                if self.browse.loading_more {
                    let rem = existing_count % columns.max(1);
                    let extra = if rem == 0 {
                        columns.max(1)
                    } else {
                        columns.max(1) - rem
                    };
                    for index in 0..extra {
                        grid = grid.child(self.skeleton_card(card_w, 1000 + index));
                    }
                }
                page = page.child(grid);
            }
        } else {
            let items = self.browse.items.clone();
            if self.browse.failed && items.is_empty() {
                let entity2 = cx.entity();
                let mut empty = crate::ui::empty_state(
                    &theme,
                    Some(Icon::Compass),
                    "取不到豆瓣目录",
                    Some("换个筛选条件，或检查网络后重试。"),
                );
                empty = empty.child(
                    div()
                        .id("browse-retry")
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
                            let _ = entity2.update(app, |this, cx| this.reset_browse(cx));
                        })
                        .child("重新载入"),
                );
                page = page.child(empty);
            } else if self.browse.loading && items.is_empty() {
                page = page.child(self.skeleton_grid(card_w, columns * 2));
            } else {
                let mut grid = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_x(px(gap))
                    .gap_y(theme.s(20.0));
                for subject in items {
                    let fav = self
                        .user
                        .storage
                        .favourites_get_all()
                        .iter()
                        .any(|f| f.id == subject.id && f.source == "douban");
                    let menu = subject_menu_douban(&subject, fav);
                    let kind_label = if kind == BrowseKind::Movie {
                        "电影"
                    } else {
                        "剧集"
                    };
                    let credit = subject
                        .director
                        .as_ref()
                        .filter(|d| !d.is_empty())
                        .map(|d| {
                            format!(
                                "导演 {}",
                                d.iter().take(2).cloned().collect::<Vec<_>>().join(" / ")
                            )
                        })
                        .or_else(|| {
                            subject.actors.as_ref().filter(|a| !a.is_empty()).map(|a| {
                                format!(
                                    "主演 {}",
                                    a.iter().take(2).cloned().collect::<Vec<_>>().join(" / ")
                                )
                            })
                        })
                        .unwrap_or_default();
                    let caption = [kind_label.to_owned(), credit]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let play = subject.clone();
                    let card = self.poster_card(
                        PosterData {
                            key: format!("browse-{}", subject.id),
                            title: subject.title.clone(),
                            art: subject.cover.clone(),
                            rating: subject.rate.clone(),
                            caption,
                            referer: Some("https://movie.douban.com/".to_owned()),
                            context_menu: Some(menu),
                        },
                        card_w,
                        move |this, cx| this.open_source_overlay(play.clone(), cx),
                        cx,
                    );
                    grid = grid.child(card);
                }
                if self.browse.loading_more {
                    let rem = existing_count % columns.max(1);
                    let extra = if rem == 0 {
                        columns.max(1)
                    } else {
                        columns.max(1) - rem
                    };
                    for index in 0..extra {
                        grid = grid.child(self.skeleton_card(card_w, 1000 + index));
                    }
                }
                page = page.child(grid);
            }
        }

        if !self.browse.loading
            && !self.browse.loading_more
            && !self.browse.has_more
            && existing_count > 0
            && !self.browse.failed
        {
            page = page.child(
                div()
                    .py(theme.s(24.0))
                    .w_full()
                    .text_center()
                    .text_size(theme.footnote())
                    .text_color(theme.label_3)
                    .child("已经到底了"),
            );
        }

        // Infinite scroll: the grid pages itself as the viewport nears the end.
        if self.browse.has_more
            && !self.browse.loading
            && !self.browse.loading_more
            && !self.browse.failed
            && !self.browse.filters_open
            && existing_count > 0
        {
            // ScrollHandle offsets are non-positive; use distance scrolled down.
            let scroll_y = (-f32::from(self.scroll.offset().y)).max(0.0);
            let viewport_h = f32::from(self.scroll.bounds().size.height);
            let max_scroll = f32::from(self.scroll.max_offset().y);
            // Use the scroller's real maximum offset when layout has reported
            // it, and only fall back to the row estimate on the first frame.
            let near_end = if max_scroll > 0.0 {
                scroll_y >= max_scroll - 480.0
            } else {
                let rows = existing_count.div_ceil(columns.max(1)) as f32;
                let row_h = card_w * 1.5 + 68.0;
                let content_h = rows * row_h + 120.0;
                viewport_h > 0.0 && scroll_y + viewport_h >= content_h - 480.0
            };
            // A page arriving must not immediately fire the next page while the
            // scroll handle still holds the previous frame's max offset: require
            // actual further scrolling once the grid is taller than the viewport.
            let scrolled_since_load =
                max_scroll <= 0.0 || scroll_y > self.browse.last_auto_load_y + 8.0;
            if near_end && scrolled_since_load {
                self.browse.last_auto_load_y = scroll_y;
                self.load_browse(cx, true);
            }
        }
        page.into_any_element()
    }

    pub fn render_browse_filter_sheet(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let kind = self.browse.kind;
        let entity = cx.entity();
        let pinned_list = self.pins();
        let query = self.browse_query_string();
        let pinned = pinned_list.iter().any(|p| p.query == query);
        let has_sidebar = self.sidebar_visible();

        let mut sheet = div()
            .relative()
            .flex()
            .flex_col()
            .w(px((self.width - 32.0 * theme.scale).clamp(320.0, 544.0)))
            .max_h(px((self.height - 48.0 * theme.scale).clamp(320.0, 640.0)))
            .rounded(theme.s(20.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone()).inset(),
                gpui::BoxShadow::new(px(0.0), px(24.0), crate::ui::ha(0x000000, 0.5))
                    .blur_radius(theme.s(60.0)),
            ])
            .overflow_hidden()
            .occlude();

        let reset_entity = cx.entity();
        let done_entity = cx.entity();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.s(12.0))
            .px(theme.s(20.0))
            .pt(theme.s(16.0))
            .pb(theme.s(12.0))
            .child(
                div()
                    .text_size(theme.title_3())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.label)
                    .child("筛选条件"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.s(8.0))
                    .child(
                        div()
                            .id("filter-sheet-reset")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(theme.s(32.0))
                            .px(theme.s(12.0))
                            .rounded_full()
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                            .on_click(move |_, _, app| {
                                let _ = reset_entity.update(app, |this, cx| this.reset_filters(cx));
                            })
                            .child("重置"),
                    )
                    .child(
                        div()
                            .id("filter-sheet-done")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(theme.s(32.0))
                            .px(theme.s(16.0))
                            .rounded_full()
                            .bg(theme.accent)
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.accent_label)
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.opacity(0.93))
                            .on_click(move |_, _, app| {
                                let _ = done_entity.update(app, |this, cx| {
                                    this.close_browse_filters(cx);
                                });
                            })
                            .child("完成"),
                    ),
            );
        sheet = sheet.child(header);

        let mut body = div()
            .id("filter-sheet-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(theme.s(20.0))
            .pt(theme.s(4.0))
            .pb(theme.s(20.0));

        if has_sidebar && !pinned_list.is_empty() {
            let mut field = div().flex().flex_col().mb(theme.s(20.0)).child(
                div()
                    .mb(theme.s(8.0))
                    .text_size(theme.footnote())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.label_2)
                    .child("已固定筛选"),
            );
            let mut wrap = div().flex().flex_wrap().gap(theme.s(6.0));
            for pin in pinned_list {
                let is_active = pin.query == query;
                let apply_entity = cx.entity();
                let remove_entity = cx.entity();
                let pin_query = pin.query.clone();
                let pin_id = pin.id.clone();
                let pin_label = pin.label.clone();
                let pin_icon_from = theme.label;
                let pin_icon_to = theme.accent_text;
                let pin_icon = crate::ui::effects::animate_bool(
                    SharedString::from(format!("filter-pin-icon-{}", pin.id)),
                    is_active,
                    Icon::Pin.el(12.0 * theme.scale, pin_icon_from, is_active),
                    crate::ui::effects::spring_snappy(),
                    move |el, t| {
                        el.text_color(crate::ui::effects::blend_hsla(
                            pin_icon_from,
                            pin_icon_to,
                            t,
                        ))
                    },
                );
                wrap = wrap.child(
                    div()
                        .flex()
                        .items_center()
                        .h(theme.s(36.0))
                        .pl(theme.s(12.0))
                        .pr(theme.s(4.0))
                        .rounded_full()
                        .bg(theme.fill_2)
                        .text_size(theme.subhead())
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label)
                        .motion_state_with_id(
                            SharedString::from(format!("filter-pin-active-{}", pin.id)),
                            is_active,
                            move |s| s.bg(theme.accent_soft).text_color(theme.accent_text),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("filter-pin-{}", pin.id)))
                                .flex()
                                .items_center()
                                .gap(theme.s(6.0))
                                .max_w(theme.s(192.0))
                                .pr(theme.s(4.0))
                                .cursor(CursorStyle::PointingHand)
                                .on_click(move |_, _, app| {
                                    let q = pin_query.clone();
                                    let _ = apply_entity.update(app, |this, cx| {
                                        this.apply_browse_query(&q, cx);
                                    });
                                })
                                .child(pin_icon)
                                .child(div().truncate().child(pin_label)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("filter-pin-x-{}", pin.id)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(theme.s(28.0))
                                .rounded_full()
                                .text_color(theme.label_3)
                                .cursor(CursorStyle::PointingHand)
                                .motion_hover(|s| s.bg(theme.fill_3).text_color(theme.label))
                                .on_click(move |_, _, app| {
                                    let id = pin_id.clone();
                                    let _ = remove_entity.update(app, |this, cx| {
                                        let mut pins = this.pins();
                                        pins.retain(|p| p.id != id);
                                        this.user.pins.save(pins);
                                        cx.notify();
                                    });
                                })
                                .child(Icon::Close.el(11.0 * theme.scale, theme.label_3, true)),
                        ),
                );
            }
            field = field.child(wrap);
            body = body.child(field);
        }

        // Genre / tag choices.
        let choices: Vec<(String, String)> = if kind == BrowseKind::Anime {
            let mut v = vec![("".to_owned(), "全部".to_owned())];
            for (value, label) in [
                ("日本", "日本"),
                ("中国", "国产"),
                ("欧美", "欧美"),
                ("韩国", "韩国"),
                ("搞笑", "搞笑"),
                ("恋爱", "恋爱"),
                ("校园", "校园"),
                ("奇幻", "奇幻"),
                ("战斗", "战斗"),
                ("日常", "日常"),
                ("科幻", "科幻"),
                ("悬疑", "悬疑"),
            ] {
                v.push((value.to_owned(), label.to_owned()));
            }
            v
        } else {
            let values: Vec<&str> = if kind == BrowseKind::Tv {
                api::TV_TAGS.to_vec()
            } else {
                api::douban_genres()
            };
            let mut v = vec![("".to_owned(), "全部".to_owned())];
            v.extend(values.into_iter().map(|g| (g.to_owned(), g.to_owned())));
            v
        };
        let legend = match kind {
            BrowseKind::Tv => "剧集分类",
            BrowseKind::Anime => "标签",
            BrowseKind::Movie => "类型",
        };
        let current_value = if kind == BrowseKind::Anime {
            self.browse.tag.clone()
        } else {
            self.browse.genre.clone()
        };
        let mut field = div().flex().flex_col().mb(theme.s(20.0)).child(
            div()
                .mb(theme.s(8.0))
                .text_size(theme.caption())
                .font_weight(FontWeight(500.0))
                .text_color(theme.label_2)
                .child(legend),
        );
        let mut wrap = div().flex().flex_wrap().gap(theme.s(6.0));
        for (value, label) in choices {
            let entity = entity.clone();
            let kind_copy = kind;
            let value_for_click = value.clone();
            let chip = crate::ui::chip(
                &theme,
                SharedString::from(format!("filter-choice-{}-{value}", legend)),
                label,
                current_value == value,
                true,
            )
            .on_click(move |_, _, app| {
                let value = value_for_click.clone();
                let _ = entity.update(app, |this, cx| {
                    if kind_copy == BrowseKind::Anime {
                        this.browse.tag = value;
                    } else {
                        this.browse.genre = value;
                    }
                    this.reset_browse(cx);
                });
            });
            wrap = wrap.child(chip);
        }
        field = field.child(wrap);
        body = body.child(field);

        if kind == BrowseKind::Movie {
            let mut field = div().flex().flex_col().mb(theme.s(20.0)).child(
                div()
                    .mb(theme.s(8.0))
                    .text_size(theme.caption())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_2)
                    .child("地区"),
            );
            let mut wrap = div().flex().flex_wrap().gap(theme.s(6.0));
            let mut countries = vec![("".to_owned(), "全部".to_owned())];
            countries.extend(
                api::COUNTRIES
                    .iter()
                    .map(|c| ((*c).to_owned(), (*c).to_owned())),
            );
            for (value, label) in countries {
                let entity = entity.clone();
                let value_for_click = value.clone();
                let chip = crate::ui::chip(
                    &theme,
                    SharedString::from(format!("filter-country-{value}")),
                    label,
                    self.browse.country == value,
                    true,
                )
                .on_click(move |_, _, app| {
                    let value = value_for_click.clone();
                    let _ = entity.update(app, |this, cx| {
                        this.browse.country = value;
                        this.reset_browse(cx);
                    });
                });
                wrap = wrap.child(chip);
            }
            field = field.child(wrap);
            body = body.child(field);
        }

        // Rating slider (movie + anime) / year slider (anime).
        if kind != BrowseKind::Tv {
            let rating_stops = [0.0_f64, 6.0, 6.5, 7.0, 7.5, 8.0, 8.5, 9.0, 9.5];
            let current_rating = if kind == BrowseKind::Anime {
                self.browse.score
            } else {
                self.browse.range
            };
            let rating_index = rating_stops
                .iter()
                .position(|v| *v >= current_rating)
                .unwrap_or(0);
            let tier = rating_tier(rating_stops[rating_index], &theme);
            let rating_entity = cx.entity();
            let rating_ticks: Vec<String> = SVELTE_RATING_TICKS
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
            let mut rating_wrap = div().flex().flex_col().mb(theme.s(20.0));
            rating_wrap = rating_wrap.child(field_title_label(
                &theme,
                "最低评分",
                &tier.label,
                tier.text_color,
            ));
            let rating_on_change: std::rc::Rc<dyn Fn(usize, bool, &mut gpui::App)> =
                std::rc::Rc::new(move |index, commit, app| {
                    let value = rating_stops.get(index).copied().unwrap_or(0.0);
                    let _ = rating_entity.update(app, |this, cx| {
                        let changed = if kind == BrowseKind::Anime {
                            (this.browse.score - value).abs() > f64::EPSILON
                        } else {
                            (this.browse.range - value).abs() > f64::EPSILON
                        };
                        if changed {
                            if kind == BrowseKind::Anime {
                                this.browse.score = value;
                            } else {
                                this.browse.range = value;
                            }
                        }
                        if commit {
                            this.reset_browse(cx);
                        } else if changed {
                            cx.notify();
                        }
                    });
                });
            rating_wrap = rating_wrap.child(capsule_slider(
                &theme,
                "filter-rating-slider",
                &rating_ticks,
                rating_index,
                tier.fill,
                rating_on_change,
                self.browse.rating_dragging.clone(),
            ));
            body = body.child(rating_wrap);
        }

        if kind == BrowseKind::Anime {
            let years = anime_year_options();
            let selected = years
                .iter()
                .position(|(v, _)| *v == self.browse.year)
                .unwrap_or(0);
            let value_label = years
                .get(selected)
                .map(|(_, l)| l.clone())
                .unwrap_or_default();
            let year_entity = cx.entity();
            let year_values: Vec<String> = years.iter().map(|(v, _)| v.clone()).collect();
            let year_on_change: std::rc::Rc<dyn Fn(usize, bool, &mut gpui::App)> =
                std::rc::Rc::new(move |index, commit, app| {
                    let value = year_values.get(index).cloned().unwrap_or_default();
                    let _ = year_entity.update(app, |this, cx| {
                        let changed = this.browse.year != value;
                        if changed {
                            this.browse.year = value;
                        }
                        if commit {
                            this.reset_browse(cx);
                        } else if changed {
                            cx.notify();
                        }
                    });
                });
            let mut ticks: Vec<String> = vec!["不限".to_owned()];
            ticks.extend(
                [2usize, 4, 6, 8]
                    .into_iter()
                    .filter_map(|i| years.get(i).map(|(v, _)| v.clone())),
            );
            let mut year_wrap = div().flex().flex_col().mb(theme.s(20.0));
            year_wrap = year_wrap.child(field_title_label(
                &theme,
                "放送年份",
                &value_label,
                if selected > 0 {
                    theme.accent_text
                } else {
                    theme.label_3
                },
            ));
            year_wrap = year_wrap.child(capsule_slider(
                &theme,
                "filter-year-slider",
                &ticks,
                selected,
                CapsuleFill::Solid(if selected > 0 {
                    theme.accent
                } else {
                    theme.fill_3
                }),
                year_on_change,
                self.browse.year_dragging.clone(),
            ));
            body = body.child(year_wrap);
        }

        if has_sidebar {
            let pin_entity = cx.entity();
            let mut pin_bg = theme.fill;
            pin_bg.a *= 0.6;
            let pin_icon_from = theme.label_2;
            let pin_icon_to = theme.accent_text;
            let pin_icon = crate::ui::effects::animate_bool(
                "filter-sheet-pin-icon",
                pinned,
                Icon::Pin.el(14.0 * theme.scale, pin_icon_from, pinned),
                crate::ui::effects::spring_snappy(),
                move |el, t| {
                    el.text_color(crate::ui::effects::blend_hsla(
                        pin_icon_from,
                        pin_icon_to,
                        t,
                    ))
                },
            );
            let pin_label = crate::ui::fade_in(
                SharedString::from(format!("filter-sheet-pin-label-{pinned}")),
                div().child(if pinned {
                    "已固定到边栏"
                } else {
                    "固定到边栏"
                }),
                160,
            );
            body = body.child(
                div()
                    .id("filter-sheet-pin")
                    .mt(theme.s(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(6.0))
                    .h(theme.s(40.0))
                    .w_full()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.sep)
                    .bg(pin_bg)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_2)
                    .cursor(CursorStyle::PointingHand)
                    .motion_state_with_id("filter-sheet-pin-active", pinned, move |s| {
                        s.border_color(theme.accent_soft)
                            .bg(theme.accent_soft)
                            .text_color(theme.accent_text)
                    })
                    .motion_hover_with_id("filter-sheet-pin-hover", move |s| {
                        if pinned { s } else { s.text_color(theme.label) }
                    })
                    .on_click(move |_, _, app| {
                        let _ = pin_entity.update(app, |this, cx| this.toggle_pin(cx));
                    })
                    .child(pin_icon)
                    .child(pin_label),
            );
        }
        sheet = sheet.child(body);

        let closing = self.browse.filters_closing;
        let backdrop = div()
            .id("browse-filter-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.42))
            .on_click(cx.listener(|this, _, _, cx| this.close_browse_filters(cx)));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("browse-filter-backdrop-exit", backdrop)
                .into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("browse-filter-backdrop-enter", backdrop)
                .into_any_element()
        };
        let sheet = if closing {
            crate::ui::effects::dialog_exit("browse-filter-sheet-exit", sheet).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("browse-filter-sheet-enter", sheet).into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(backdrop)
            .child(sheet)
            .into_any_element()
    }

    fn apply_kind(&mut self, kind: BrowseKind, cx: &mut Context<Self>) {
        if self.browse.kind == kind {
            return;
        }
        self.browse.kind = kind;
        self.browse.genre.clear();
        self.browse.country.clear();
        self.browse.range = 0.0;
        self.browse.tag.clear();
        self.browse.score = 0.0;
        self.browse.year.clear();
        self.browse.anime_sort = "heat".to_owned();
        self.browse.refreshing = false;
        self.reset_browse(cx);
    }

    fn reset_filters(&mut self, cx: &mut Context<Self>) {
        match self.browse.kind {
            BrowseKind::Anime => {
                self.browse.tag.clear();
                self.browse.score = 0.0;
                self.browse.year.clear();
            }
            _ => {
                self.browse.genre.clear();
                self.browse.country.clear();
                self.browse.range = 0.0;
            }
        }
        self.close_and_reload(cx);
    }

    fn clear_filter(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "genre" => self.browse.genre.clear(),
            "country" => self.browse.country.clear(),
            "range" => self.browse.range = 0.0,
            "tag" => self.browse.tag.clear(),
            "score" => self.browse.score = 0.0,
            "year" => self.browse.year.clear(),
            _ => {}
        }
        self.close_and_reload(cx);
    }

    fn close_and_reload(&mut self, cx: &mut Context<Self>) {
        self.browse.refreshing = false;
        self.reset_browse(cx);
    }

    fn active_filters(&self) -> Vec<(String, String)> {
        let b = &self.browse;
        let mut out = Vec::new();
        match b.kind {
            BrowseKind::Anime => {
                if !b.tag.is_empty() {
                    let label = match b.tag.as_str() {
                        "中国" => "国产".to_owned(),
                        other => other.to_owned(),
                    };
                    out.push(("tag".to_owned(), label));
                }
                if b.score > 0.0 {
                    out.push(("score".to_owned(), format_min_rating(b.score)));
                }
                if !b.year.is_empty() {
                    out.push(("year".to_owned(), format!("{} 年", b.year)));
                }
            }
            _ => {
                if !b.genre.is_empty() {
                    out.push(("genre".to_owned(), b.genre.clone()));
                }
                if !b.country.is_empty() {
                    out.push(("country".to_owned(), b.country.clone()));
                }
                if b.range > 0.0 {
                    out.push(("range".to_owned(), format_min_rating(b.range)));
                }
            }
        }
        out
    }

    fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        let query = self.browse_query_string();
        let mut pins = self.pins();
        if pins.iter().any(|p| p.query == query) {
            pins.retain(|p| p.query != query);
            self.user.pins.save(pins);
            self.toast_success("已取消固定", cx);
        } else {
            let label = self.browse_pin_label();
            let id = format!("{}-{}", timestamp_secs(), pins.len());
            pins.push(crate::backend::storage::PinnedFilter {
                id,
                label: label.clone(),
                query,
            });
            self.user.pins.save(pins);
            self.toast_success("已固定到边栏", cx);
        }
        cx.notify();
    }

    fn browse_pin_label(&self) -> String {
        let b = &self.browse;
        match b.kind {
            BrowseKind::Anime => {
                let mut parts = vec!["番剧".to_owned()];
                if !b.tag.is_empty() {
                    parts.push(match b.tag.as_str() {
                        "中国" => "国产".to_owned(),
                        other => other.to_owned(),
                    });
                }
                if b.score > 0.0 {
                    parts.push(format_min_rating(b.score));
                }
                if !b.year.is_empty() {
                    parts.push(format!("{} 年", b.year));
                }
                parts.join(" · ")
            }
            _ => {
                let mut parts = vec![if b.kind == BrowseKind::Movie {
                    "电影".to_owned()
                } else {
                    "剧集".to_owned()
                }];
                if !b.genre.is_empty() {
                    parts.push(b.genre.clone());
                }
                if !b.country.is_empty() {
                    parts.push(b.country.clone());
                }
                if b.range > 0.0 {
                    parts.push(format_min_rating(b.range));
                }
                parts.join(" · ")
            }
        }
    }

    fn skeleton_card(&self, card_w: f32, key: usize) -> AnyElement {
        let theme = self.theme.clone();
        let card = div()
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
            );
        crate::ui::pulse(
            SharedString::from(format!("browse-skeleton-card-{key}")),
            card,
            1500,
        )
        .into_any_element()
    }

    fn skeleton_grid(&self, card_w: f32, count: usize) -> AnyElement {
        let theme = self.theme.clone();
        let mut grid = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(theme.s(12.0))
            .gap_y(theme.s(20.0));
        for index in 0..count {
            grid = grid.child(self.skeleton_card(card_w, index));
        }
        grid.into_any_element()
    }
}

const SVELTE_RATING_TICKS: [&str; 5] = ["不限", "6.5", "7.5", "8.5", "9.5"];
const ANIME_TAG_VALUES: &[&str] = &[
    "日本", "中国", "欧美", "韩国", "搞笑", "恋爱", "校园", "奇幻", "战斗", "日常", "科幻", "悬疑",
];

#[derive(Clone, Copy)]
enum CapsuleFill {
    Solid(gpui::Hsla),
    Gradient(gpui::Hsla, gpui::Hsla),
}

struct RatingTier {
    label: String,
    fill: CapsuleFill,
    text_color: gpui::Hsla,
}

fn rating_tier(value: f64, theme: &crate::theme::Theme) -> RatingTier {
    if value <= 0.0 {
        return RatingTier {
            label: "全部评分".to_owned(),
            fill: CapsuleFill::Solid(theme.fill_3),
            text_color: theme.label_3,
        };
    }
    if value < 7.0 {
        return RatingTier {
            label: format!("{value:.1} 分以上"),
            fill: CapsuleFill::Gradient(crate::ui::hx(0x38bdf8), crate::ui::hx(0x0284c7)),
            text_color: crate::ui::hx(if theme.dark { 0x38bdf8 } else { 0x0284c7 }),
        };
    }
    if value < 8.0 {
        return RatingTier {
            label: format!("{value:.1}+ · 值得一试"),
            fill: CapsuleFill::Gradient(crate::ui::hx(0x34d399), crate::ui::hx(0x059669)),
            text_color: crate::ui::hx(if theme.dark { 0x34d399 } else { 0x059669 }),
        };
    }
    if value < 9.0 {
        return RatingTier {
            label: format!("{value:.1}+ · 口碑佳作"),
            fill: CapsuleFill::Gradient(crate::ui::hx(0xfbbf24), crate::ui::hx(0xf59e0b)),
            text_color: theme.accent_text,
        };
    }
    if value < 9.5 {
        return RatingTier {
            label: format!("{value:.1}+ · 影史神作"),
            fill: CapsuleFill::Gradient(crate::ui::hx(0xf59e0b), crate::ui::hx(0xf43f5e)),
            text_color: crate::ui::hx(if theme.dark { 0xfb7185 } else { 0xe11d48 }),
        };
    }
    RatingTier {
        label: "9.5+ · 殿堂臻品 ✦".to_owned(),
        fill: CapsuleFill::Gradient(crate::ui::hx(0xf59e0b), crate::ui::hx(0x8b5cf6)),
        text_color: crate::ui::hx(if theme.dark { 0xf0abfc } else { 0xc026d3 }),
    }
}

fn format_min_rating(value: f64) -> String {
    if value <= 0.0 {
        "全部评分".to_owned()
    } else {
        format!("{value:.1} 分以上")
    }
}

fn parse_min_rating(value: &str) -> f64 {
    let raw = value
        .split(',')
        .next()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(0.0);
    if !raw.is_finite() || raw <= 0.0 {
        0.0
    } else {
        ((raw * 2.0).round() / 2.0).clamp(6.0, 9.5)
    }
}

fn format_rating_query(value: f64) -> String {
    if (value.fract()).abs() < f64::EPSILON {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

fn current_year() -> i32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs / 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }) as i32
}

fn anime_year_options() -> Vec<(String, String)> {
    let year = current_year();
    let mut out = vec![("".to_owned(), "全部年份".to_owned())];
    for y in (year - 7)..=year {
        out.push((y.to_string(), format!("{y} 年")));
    }
    out
}

fn field_title_label(
    theme: &crate::theme::Theme,
    title: &str,
    value: &str,
    value_color: gpui::Hsla,
) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.s(8.0))
        .mb(theme.s(8.0))
        .child(
            div()
                .text_size(theme.footnote())
                .font_weight(FontWeight(600.0))
                .text_color(theme.label_2)
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(theme.subhead())
                .font_weight(FontWeight(600.0))
                .text_color(value_color)
                .child(value.to_owned()),
        )
}

fn capsule_slider(
    theme: &crate::theme::Theme,
    id: &str,
    ticks: &[String],
    selected: usize,
    fill_color: CapsuleFill,
    on_change: std::rc::Rc<dyn Fn(usize, bool, &mut gpui::App)>,
    dragging: std::rc::Rc<std::cell::Cell<bool>>,
) -> gpui::Div {
    let stops = 9usize;
    let frac = (selected as f32 / (stops - 1) as f32).clamp(0.0, 1.0);
    let bounds_cell = std::rc::Rc::new(std::cell::Cell::new(None::<gpui::Bounds<gpui::Pixels>>));
    let prepaint_bounds = bounds_cell.clone();
    let down_bounds = bounds_cell.clone();
    let move_bounds = bounds_cell.clone();
    let up_bounds = bounds_cell.clone();
    let out_bounds = bounds_cell.clone();
    let down_handler = on_change.clone();
    let move_handler = on_change.clone();
    let up_handler = on_change.clone();
    let out_handler = on_change.clone();
    let down_dragging = dragging.clone();
    let move_dragging = dragging.clone();
    let up_dragging = dragging.clone();
    let out_dragging = dragging.clone();

    let fill = div()
        .absolute()
        .left(px(0.0))
        .top(px(0.0))
        .bottom(px(0.0))
        .w(gpui::relative((0.06 + 0.94 * frac).clamp(0.06, 1.0)))
        .rounded_full();
    let fill = match fill_color {
        CapsuleFill::Solid(color) => fill.bg(color),
        CapsuleFill::Gradient(from, to) => fill.bg(gpui::linear_gradient(
            90.0,
            gpui::linear_color_stop(from, 0.0),
            gpui::linear_color_stop(to, 1.0),
        )),
    };
    let mut track = div()
        .id(SharedString::from(format!("{id}-track")))
        .relative()
        .w_full()
        .h(theme.s(28.0))
        .rounded_full()
        .bg(theme.fill_2)
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(
            gpui::MouseButton::Left,
            move |event: &gpui::MouseDownEvent, _, app| {
                down_dragging.set(true);
                if let Some(bounds) = down_bounds.get() {
                    down_handler(slider_index_at(event.position, &bounds), false, app);
                }
            },
        )
        .on_mouse_move(move |event: &gpui::MouseMoveEvent, _, app| {
            if move_dragging.get() && event.pressed_button == Some(gpui::MouseButton::Left) {
                if let Some(bounds) = move_bounds.get() {
                    move_handler(slider_index_at(event.position, &bounds), false, app);
                }
            }
        })
        .on_mouse_up(
            gpui::MouseButton::Left,
            move |event: &gpui::MouseUpEvent, _, app| {
                if !up_dragging.replace(false) {
                    return;
                }
                if let Some(bounds) = up_bounds.get() {
                    up_handler(slider_index_at(event.position, &bounds), true, app);
                }
            },
        )
        .on_mouse_up_out(
            gpui::MouseButton::Left,
            move |event: &gpui::MouseUpEvent, _, app| {
                if !out_dragging.replace(false) {
                    return;
                }
                if let Some(bounds) = out_bounds.get() {
                    out_handler(slider_index_at(event.position, &bounds), true, app);
                }
            },
        )
        .child(
            gpui::canvas(
                move |bounds, _, _| prepaint_bounds.set(Some(bounds)),
                |_, _, _, _| {},
            )
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(px(0.0))
            .bottom(px(0.0)),
        )
        .child(fill);
    let mut dots = div()
        .absolute()
        .left(theme.s(12.0))
        .right(theme.s(12.0))
        .top(px(0.0))
        .bottom(px(0.0))
        .flex()
        .items_center()
        .justify_between();
    for _ in 0..5 {
        dots = dots.child(
            div()
                .size(theme.s(4.0))
                .rounded_full()
                .bg(crate::ui::ha(0xffffff, 0.42)),
        );
    }
    track = track.child(dots);
    track = track.child(
        div()
            .absolute()
            .left(theme.s(12.0))
            .right(theme.s(12.0))
            .top(px(0.0))
            .bottom(px(0.0))
            .child(
                div()
                    .absolute()
                    .top(theme.s(2.0))
                    .left(gpui::relative(frac))
                    .ml(theme.s(-12.0))
                    .size(theme.s(24.0))
                    .rounded_full()
                    .bg(gpui::white())
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.0), px(1.0), crate::ui::ha(0x000000, 0.35))
                            .blur_radius(theme.s(4.0)),
                    ]),
            ),
    );

    let mut wrap = div()
        .flex()
        .flex_col()
        .px(theme.s(14.0))
        .py(theme.s(12.0))
        .rounded(theme.s(16.0))
        .border_1()
        .border_color({
            let mut c = theme.sep;
            c.a *= 0.7;
            c
        })
        .bg({
            let mut c = theme.fill;
            c.a *= 0.7;
            c
        })
        .child(track);
    let mut labels = div()
        .flex()
        .items_center()
        .justify_between()
        .mt(theme.s(8.0))
        .px(theme.s(4.0))
        .text_size(theme.caption())
        .text_color(theme.label_3);
    if ticks.len() >= 5 {
        labels = labels
            .child(ticks[0].clone())
            .child(ticks[1].clone())
            .child(ticks[2].clone())
            .child(ticks[3].clone())
            .child(ticks[4].clone());
    } else {
        for tick in ticks {
            labels = labels.child(tick.clone());
        }
    }
    wrap = wrap.child(labels);
    wrap
}

fn slider_index_at(
    position: gpui::Point<gpui::Pixels>,
    bounds: &gpui::Bounds<gpui::Pixels>,
) -> usize {
    let width = f32::from(bounds.size.width);
    if width <= 0.0 {
        return 0;
    }
    let x = f32::from(position.x) - f32::from(bounds.origin.x);
    let frac = (x / width).clamp(0.0, 1.0);
    ((frac * 8.0).round() as usize).min(8)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&value[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn timestamp_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
