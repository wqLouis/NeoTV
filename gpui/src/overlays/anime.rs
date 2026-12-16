//! 番剧片源面板: Bangumi 条目资料、规则搜索命中、线路与剧集选择。

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::api::anime::{self, BangumiSubject, Road, RuleSearchOutcome};
use crate::app::{AnimeOverlayState, NeoApp, PickedAnimeHit};
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionPressExt, MotionStateExt};

fn alpha(color: gpui::Hsla, factor: f32) -> gpui::Hsla {
    let mut color = color;
    color.a *= factor;
    color
}

fn empty_subject(id: u32, title: String, cover: Option<String>) -> BangumiSubject {
    BangumiSubject {
        id,
        title,
        original: String::new(),
        cover: cover.unwrap_or_default(),
        score: 0.0,
        rank: 0,
        rating_total: 0,
        air_date: String::new(),
        air_weekday: 0,
        eps: 0,
        platform: String::new(),
        tags: Vec::new(),
        summary: String::new(),
        info: String::new(),
    }
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .to_owned()
}

fn anime_label(road: &Road, index: usize) -> String {
    road.identifiers
        .get(index)
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("第 {} 集", index + 1))
}

fn format_elapsed(ms: u64) -> String {
    if ms == 0 {
        String::new()
    } else if ms < 1000 {
        format!("{ms} 毫秒")
    } else {
        format!("{:.1} 秒", ms as f64 / 1000.0)
    }
}

fn clean_summary(summary: &str) -> String {
    summary
        .split("[简介原文]")
        .next()
        .unwrap_or(summary)
        .replace("\r\n", "\n")
        .trim()
        .to_owned()
}

fn staff_line(info: &BangumiSubject) -> String {
    let raw = info.info.trim();
    if raw.is_empty() {
        return String::new();
    }
    raw.split('/')
        .map(|part| {
            // Strip parenthesised extras.
            let mut out = String::new();
            let mut depth = 0usize;
            for ch in part.chars() {
                match ch {
                    '（' | '(' => depth += 1,
                    '）' | ')' => depth = depth.saturating_sub(1),
                    _ if depth == 0 => out.push(ch),
                    _ => {}
                }
            }
            out.trim().to_owned()
        })
        .filter(|part| {
            !part.is_empty()
                && !part.starts_with(|c: char| c.is_ascii_digit() && !part.contains('年'))
                && !is_episode_count(part)
                && part != &info.platform
        })
        .take(4)
        .collect::<Vec<_>>()
        .join(" · ")
}

fn is_episode_count(part: &str) -> bool {
    let trimmed = part.trim();
    if !trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    trimmed.ends_with('话') || trimmed.ends_with('集') || trimmed.ends_with("话")
}

impl NeoApp {
    pub fn open_anime_overlay(&mut self, subject: BangumiSubject, cx: &mut Context<Self>) {
        self.anime_overlay = AnimeOverlayState {
            open: true,
            subject: Some(subject.clone()),
            loading: true,
            ..Default::default()
        };
        self.begin_anime_search(subject, cx);
        cx.notify();
    }

    pub fn open_anime_overlay_by_id(
        &mut self,
        id: u32,
        title: String,
        cover: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let seed = empty_subject(id, title, cover);
        self.anime_overlay = AnimeOverlayState {
            open: true,
            subject: Some(seed.clone()),
            loading: true,
            ..Default::default()
        };
        let entity = cx.entity().downgrade();
        cx.spawn(
            async move |_this, cx| match anime::subject(id, false).await {
                Ok(full) => {
                    let _ = entity.update(cx, |app, cx| {
                        if app.anime_overlay.open
                            && app.anime_overlay.subject.as_ref().map(|s| s.id) == Some(id)
                        {
                            app.anime_overlay.subject = Some(full.clone());
                            app.anime_overlay.detail = Some(full.clone());
                            app.begin_anime_search(full, cx);
                        }
                    });
                }
                Err(_) => {
                    let _ = entity.update(cx, |app, cx| {
                        if app.anime_overlay.open
                            && app.anime_overlay.subject.as_ref().map(|s| s.id) == Some(id)
                        {
                            app.begin_anime_search(seed.clone(), cx);
                        }
                    });
                }
            },
        )
        .detach();
        cx.notify();
    }

    /// Opens the panel on a stored 番剧 history row, pre-selecting its saved
    /// rule/episode once the rule search and chapter list resolve.
    pub fn open_anime_overlay_resume(
        &mut self,
        item: crate::backend::storage::HistoryItem,
        cx: &mut Context<Self>,
    ) {
        let Ok(id) = item.id.parse::<u32>() else {
            return;
        };
        let seed = empty_subject(id, item.title.clone(), item.cover.clone());
        self.anime_overlay = AnimeOverlayState {
            open: true,
            subject: Some(seed.clone()),
            loading: true,
            resume_rule_id: item.rule_id.clone(),
            resume_episode_url: item.episode_url.clone(),
            resume_episode_index: item.episode_index.map(|i| i.max(0) as usize),
            ..Default::default()
        };
        self.begin_anime_search(seed, cx);
        cx.notify();
    }

    pub fn begin_anime_search(&mut self, subject: BangumiSubject, cx: &mut Context<Self>) {
        self.anime_overlay.token += 1;
        let token = self.anime_overlay.token;
        self.anime_overlay.searching = false;
        self.anime_overlay.loading = true;
        self.anime_overlay.outcomes.clear();
        self.anime_overlay.search_error = None;
        self.anime_overlay.rules_problem = None;
        self.anime_overlay.picked = None;
        self.anime_overlay.roads.clear();
        self.anime_overlay.road_index = 0;
        self.anime_overlay.chapters_error = None;
        self.anime_overlay.chapters_loading = false;
        self.anime_overlay.detail = None;
        let entity = cx.entity().downgrade();
        let title = subject.title.clone();
        let need_detail =
            subject.summary.is_empty() || subject.platform.is_empty() || subject.tags.is_empty();
        let subject_id = subject.id;
        cx.spawn(async move |_this, cx| {
            let detail = if need_detail {
                anime::subject(subject_id, false).await.ok()
            } else {
                Some(subject.clone())
            };
            let rules = anime::list_rules().await;
            let _ = entity.update(cx, |app, cx| {
                if !app.anime_overlay.open || app.anime_overlay.token != token {
                    return;
                }
                if let Some(detail) = detail.clone() {
                    app.anime_overlay.detail = Some(detail);
                }
                match rules {
                    Ok(entries) => {
                        let ids: Vec<String> = entries
                            .iter()
                            .filter(|e| e.enabled)
                            .map(|e| e.id.clone())
                            .collect();
                        app.anime_overlay.requested = ids.len();
                        if ids.is_empty() {
                            app.anime_overlay.rules_problem = Some("none".to_owned());
                            app.anime_overlay.loading = false;
                            cx.notify();
                        } else {
                            app.anime_overlay.searching = true;
                            app.anime_overlay.loading = false;
                            app.spawn_anime_rule_search(title.clone(), ids, token, cx);
                        }
                    }
                    Err(err) => {
                        app.anime_overlay.rules_problem = Some("error".to_owned());
                        app.anime_overlay.search_error = Some(err);
                        app.anime_overlay.loading = false;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn spawn_anime_rule_search(
        &mut self,
        title: String,
        ids: Vec<String>,
        token: u64,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let result = anime::search(title, Some(ids)).await;
            let _ = entity.update(cx, |app, cx| {
                if !app.anime_overlay.open || app.anime_overlay.token != token {
                    return;
                }
                app.anime_overlay.searching = false;
                match result {
                    Ok(mut outcomes) => {
                        outcomes.sort_by(|a, b| {
                            let rank = |o: &RuleSearchOutcome| {
                                if o.error.is_some() {
                                    2
                                } else if o.items.is_empty() {
                                    1
                                } else {
                                    0
                                }
                            };
                            rank(a).cmp(&rank(b)).then(a.rule_name.cmp(&b.rule_name))
                        });
                        app.anime_overlay.outcomes = outcomes;
                        // Resume from history: open the saved rule's first hit.
                        if let Some(rule_id) = app.anime_overlay.resume_rule_id.clone() {
                            let picked = app
                                .anime_overlay
                                .outcomes
                                .iter()
                                .find(|o| o.rule_id == rule_id)
                                .and_then(|o| o.items.first().cloned())
                                .map(|item| PickedAnimeHit {
                                    rule_id: rule_id.clone(),
                                    rule_name: app
                                        .anime_overlay
                                        .outcomes
                                        .iter()
                                        .find(|o| o.rule_id == rule_id)
                                        .map(|o| o.rule_name.clone())
                                        .unwrap_or_default(),
                                    item,
                                });
                            if let Some(picked) = picked {
                                app.choose_anime_hit(picked, cx);
                            }
                        }
                    }
                    Err(err) => {
                        app.anime_overlay.search_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn choose_anime_hit(&mut self, hit: PickedAnimeHit, cx: &mut Context<Self>) {
        self.anime_overlay.road_token += 1;
        let road_token = self.anime_overlay.road_token;
        let rule_id = hit.rule_id.clone();
        let source = hit.item.source.clone();
        self.anime_overlay.picked = Some(hit);
        self.anime_overlay.roads.clear();
        self.anime_overlay.road_index = 0;
        self.anime_overlay.chapters_error = None;
        self.anime_overlay.chapters_loading = true;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let result = anime::chapters(rule_id, source).await;
            let _ = entity.update(cx, |app, cx| {
                if app.anime_overlay.road_token != road_token {
                    return;
                }
                app.anime_overlay.chapters_loading = false;
                match result {
                    Ok(roads) => {
                        let resume_url = app.anime_overlay.resume_episode_url.clone();
                        let resume_index = app.anime_overlay.resume_episode_index;
                        app.anime_overlay.roads = roads.clone();
                        if let Some(url) = resume_url {
                            if let Some(road_idx) =
                                roads.iter().position(|r| r.urls.iter().any(|u| u == &url))
                            {
                                app.anime_overlay.road_index = road_idx;
                                if let Some(ep_idx) =
                                    roads[road_idx].urls.iter().position(|u| u == &url)
                                {
                                    app.anime_overlay.resume_episode_index = Some(ep_idx);
                                } else {
                                    app.anime_overlay.resume_episode_index = resume_index;
                                }
                            }
                        }
                    }
                    Err(err) => app.anime_overlay.chapters_error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn anime_play_episode(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(subject) = self.anime_overlay.subject.clone() else {
            return;
        };
        let Some(picked) = self.anime_overlay.picked.clone() else {
            return;
        };
        let Some(road) = self
            .anime_overlay
            .roads
            .get(self.anime_overlay.road_index)
            .cloned()
        else {
            return;
        };
        let Some(url) = road.urls.get(index).cloned() else {
            return;
        };
        let label = anime_label(&road, index);
        self.anime_overlay.playing_episode = Some(url.clone());
        let entity = cx.entity().downgrade();
        let rule_id = picked.rule_id.clone();
        let subject_id = subject.id;
        let subject_title = subject.title.clone();
        let subject_cover = subject.cover.clone();
        cx.spawn(async move |_this, cx| {
            let outcome = anime::resolve_media(rule_id.clone(), url.clone()).await;
            match outcome {
                Ok(media) => {
                    let _ = entity.update(cx, |app, cx| {
                        app.anime_overlay.open = false;
                        app.anime_overlay.playing_episode = None;
                        app.start_player_resolved(
                            subject_title.clone(),
                            subject_cover.clone(),
                            subject_id.to_string(),
                            "bangumi".to_owned(),
                            label.clone(),
                            index,
                            media.url.clone(),
                            media.headers.clone(),
                            Some(rule_id.clone()),
                            Some(url.clone()),
                            cx,
                        );
                    });
                }
                Err(err) => {
                    let _ = entity.update(cx, |app, cx| {
                        app.anime_overlay.playing_episode = None;
                        let (title, detail) = anime::describe_error(Some(&err));
                        app.toast_error(title, Some(format!("{detail} {}", err.message)), cx);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub fn close_anime_overlay(&mut self, cx: &mut Context<Self>) {
        if !self.anime_overlay.open || self.anime_overlay.closing {
            return;
        }
        self.anime_overlay.closing = true;
        cx.notify();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(190))
                .await;
            let _ = entity.update(cx, |app, cx| {
                if app.anime_overlay.closing {
                    app.anime_overlay.open = false;
                    app.anime_overlay.closing = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn render_anime_overlay(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let state = &self.anime_overlay;
        let Some(subject) = state.subject.clone() else {
            return div().into_any_element();
        };
        let closing = state.closing;
        let info = state.detail.clone().unwrap_or_else(|| subject.clone());
        let loading = state.loading;
        let searching = state.searching;
        let outcomes = state.outcomes.clone();
        let search_error = state.search_error.clone();
        let rules_problem = state.rules_problem.clone();
        let requested = state.requested;
        let picked = state.picked.clone();
        let roads = state.roads.clone();
        let road_index = state.road_index;
        let chapters_loading = state.chapters_loading;
        let chapters_error = state.chapters_error.clone();
        let playing_episode = state.playing_episode.clone();
        let wide_layout = self.width >= 640.0;
        let episode_columns: usize = if self.width >= 1024.0 {
            6
        } else if self.width >= 640.0 {
            5
        } else {
            4
        };
        let dialog_w = (self.width - 48.0 * theme.scale).clamp(340.0, 672.0);
        let episode_area_w = (dialog_w - 48.0 * theme.scale - 16.0 * theme.scale).max(120.0);
        let episode_gap = 6.0 * theme.scale;
        let episode_cell_w = ((episode_area_w
            - episode_gap * (episode_columns.saturating_sub(1) as f32))
            / episode_columns as f32)
            .max(44.0);

        let cover = if info.cover.is_empty() {
            subject.cover.clone()
        } else {
            info.cover.clone()
        };
        let poster = if cover.is_empty() {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .rounded(theme.s(12.0))
                .text_color(theme.label_4)
                .child(Icon::Film.el(28.0 * theme.scale, theme.label_4, false))
                .into_any_element()
        } else {
            self.image_element_rounded(&cover, None, Some(theme.s(12.0)), cx)
        };

        let favourited = self
            .user
            .storage
            .favourites_get_all()
            .iter()
            .any(|f| f.id == subject.id.to_string() && f.source == "bangumi");
        let weak = cx.entity().downgrade();

        let summary = clean_summary(&info.summary);
        let staff = staff_line(&info);
        let meta = [
            info.platform.clone(),
            if info.eps > 0 {
                format!("{} 话", info.eps)
            } else {
                String::new()
            },
            if info.air_date.is_empty() {
                String::new()
            } else {
                format!("首播 {}", info.air_date)
            },
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

        let total_items: usize = outcomes.iter().map(|o| o.items.len()).sum();
        let hit_rules = outcomes.iter().filter(|o| !o.items.is_empty()).count();
        let failed_rules = outcomes.iter().filter(|o| o.error.is_some()).count();

        let road = roads.get(road_index).or_else(|| roads.first()).cloned();
        let episode_count = road.as_ref().map(|r| r.urls.len()).unwrap_or(0);
        let first_hit = outcomes.iter().find(|o| !o.items.is_empty()).cloned();
        let has_play = picked.is_some() || first_hit.is_some();

        let mut sheet = div()
            .relative()
            .flex()
            .flex_col()
            .w(px(
                (self.width - f32::from(theme.s(48.0))).clamp(340.0, 672.0)
            ))
            .max_h(px(
                (self.height - f32::from(theme.s(32.0))).clamp(340.0, 736.0)
            ))
            .rounded(theme.s(20.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone()).inset(),
                gpui::BoxShadow::new(px(0.0), px(18.0), crate::ui::ha(0x000000, 0.6))
                    .blur_radius(theme.s(48.0)),
            ])
            .overflow_hidden()
            .occlude();
        if !cover.is_empty() {
            let ambient = self.image_element_rounded(&cover, None, Some(theme.s(20.0)), cx);
            let mut veil = theme.glass_strong;
            veil.a = 0.72;
            let mut veil2 = theme.glass_strong;
            veil2.a = 0.92;
            sheet = sheet
                .child(crate::ui::effects::animate_bool(
                    "anime-ambient-veil",
                    theme.dark,
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme.s(20.0))
                        .child(ambient),
                    crate::ui::effects::spring_smooth(),
                    move |el, t| el.opacity(0.12 + 0.08 * t),
                ))
                .child(div().absolute().inset_0().rounded(theme.s(20.0)).bg(
                    gpui::linear_gradient(
                        165.0,
                        gpui::linear_color_stop(veil, 0.0),
                        gpui::linear_color_stop(veil2, 1.0),
                    ),
                ));
        }

        {
            let entity = weak.clone();
            sheet = sheet.child(
                div()
                    .id("anime-close")
                    .absolute()
                    .top(theme.s(14.0))
                    .right(theme.s(14.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(32.0))
                    .rounded_full()
                    .bg(theme.glass)
                    .border_1()
                    .border_color(theme.glass_line)
                    .text_color(theme.label_2)
                    .cursor(CursorStyle::PointingHand)
                    .motion_press(|s| s.opacity(0.86))
                    .motion_hover(|s| s.text_color(theme.label).bg(theme.glass_strong))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| this.close_anime_overlay(cx));
                    })
                    .child(Icon::Close.el(15.0 * theme.scale, theme.label_2, false)),
            );
        }

        let mut body = div()
            .id("anime-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .pt(theme.s(24.0))
            .pb(theme.s(24.0));

        // Hero.
        let mut hero_left = div()
            .flex()
            .flex_none()
            .flex_col()
            .items_center()
            .gap(theme.s(12.0))
            .child(
                div()
                    .w(theme.s(112.0))
                    .h(theme.s(168.0))
                    .rounded(theme.s(12.0))
                    .bg(theme.fill_2)
                    .border_1()
                    .border_color(theme.sep)
                    .child(poster),
            );
        let _ = &mut hero_left;

        let mut copy = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .pt(theme.s(2.0));
        let mut meta_row = div().flex().flex_wrap().items_center().gap(theme.s(8.0));
        if info.score > 0.0 {
            meta_row = meta_row.child(
                div()
                    .flex()
                    .items_center()
                    .px(theme.s(10.0))
                    .py(theme.s(2.0))
                    .rounded_full()
                    .bg(theme.accent_soft)
                    .text_size(theme.footnote())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.accent_text)
                    .child(format!("Bangumi {:.1}", info.score)),
            );
        }
        if !meta.is_empty() {
            meta_row = meta_row.child(
                div()
                    .text_size(theme.footnote())
                    .text_color(theme.label_2)
                    .child(meta.clone()),
            );
        }
        copy = copy.child(meta_row);
        copy = copy.child(
            div()
                .mt(theme.s(6.0))
                .text_size(theme.title_2())
                .font_weight(FontWeight(700.0))
                .text_color(theme.label)
                .child(info.title.clone()),
        );
        if !info.original.is_empty() && info.original != info.title {
            copy = copy.child(
                div()
                    .mt(theme.s(4.0))
                    .truncate()
                    .text_size(theme.footnote())
                    .text_color(theme.label_3)
                    .child(info.original.clone()),
            );
        }
        if !staff.is_empty() {
            copy = copy.child(
                div()
                    .mt(theme.s(6.0))
                    .text_size(theme.footnote())
                    .line_height(relative(1.4))
                    .text_color(theme.label_2)
                    .child(staff),
            );
        }

        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.s(8.0))
            .mt(theme.s(16.0));
        let mut play_btn = div()
            .id("anime-play")
            .flex()
            .items_center()
            .justify_center()
            .gap(theme.s(6.0))
            .h(theme.s(36.0))
            .px(theme.s(16.0))
            .rounded_full()
            .bg(theme.accent)
            .text_color(theme.accent_label)
            .text_size(theme.body())
            .font_weight(FontWeight(600.0))
            .cursor(CursorStyle::PointingHand)
            .motion_press(|s| s.opacity(0.86))
            .motion_hover(|s| s.opacity(0.93));
        if searching || (picked.is_some() && chapters_loading) || !has_play {
            play_btn = play_btn.opacity(0.45).cursor(CursorStyle::Arrow);
            if searching || (picked.is_some() && chapters_loading) {
                play_btn = play_btn
                    .child(crate::ui::spinner(&theme, 14.0 * theme.scale))
                    .child(if picked.is_some() {
                        "读取剧集…"
                    } else {
                        "正在查找片源…"
                    });
            } else {
                play_btn = play_btn
                    .child(Icon::Play.el(14.0 * theme.scale, theme.accent_label, true))
                    .child(if picked.is_some() && episode_count > 0 {
                        "立即播放"
                    } else {
                        "选集播放"
                    });
            }
        } else {
            let entity = weak.clone();
            let picked_clone = picked.clone();
            let first_clone = first_hit.clone();
            let resume_index = self.anime_overlay.resume_episode_index.unwrap_or(0);
            play_btn = play_btn
                .child(Icon::Play.el(14.0 * theme.scale, theme.accent_label, true))
                .child(if picked.is_some() && episode_count > 0 {
                    "立即播放"
                } else {
                    "选集播放"
                })
                .on_click(move |_, _, app| {
                    let picked = picked_clone.clone();
                    let first = first_clone.clone();
                    let _ = entity.update(app, |this, cx| {
                        if picked.is_some() && episode_count > 0 {
                            this.anime_play_episode(resume_index.min(episode_count - 1), cx);
                        } else if let Some(outcome) = first {
                            if let Some(item) = outcome.items.first().cloned() {
                                this.choose_anime_hit(
                                    PickedAnimeHit {
                                        rule_id: outcome.rule_id.clone(),
                                        rule_name: outcome.rule_name.clone(),
                                        item,
                                    },
                                    cx,
                                );
                            }
                        }
                    });
                });
        }
        actions = actions.child(play_btn);

        let fav_icon = crate::ui::effects::svg_pop(
            SharedString::from(format!("anime-fav-icon-{favourited}")),
            Icon::Heart.el(
                15.0 * theme.scale,
                if favourited {
                    theme.accent_text
                } else {
                    theme.label_2
                },
                favourited,
            ),
            crate::ui::effects::spring_bouncy(),
        );
        let fav_label = crate::ui::fade_in(
            SharedString::from(format!("anime-fav-label-{favourited}")),
            div().child(if favourited { "已收藏" } else { "收藏" }),
            160,
        );
        let mut fav_btn = div()
            .id("anime-fav")
            .flex()
            .items_center()
            .justify_center()
            .gap(theme.s(6.0))
            .h(theme.s(36.0))
            .px(theme.s(14.0))
            .rounded_full()
            .bg(theme.glass)
            .border_1()
            .border_color(theme.glass_line)
            .text_size(theme.subhead())
            .font_weight(FontWeight(500.0))
            .text_color(theme.label)
            .cursor(CursorStyle::PointingHand)
            .motion_state_with_id("anime-fav-active", favourited, move |s| {
                s.bg(theme.accent_soft)
                    .border_color(theme.accent_soft)
                    .text_color(theme.accent_text)
            })
            .motion_press_with_id("anime-fav-press", |s| s.opacity(0.86))
            .motion_hover_with_id("anime-fav-hover", move |s| s.bg(theme.glass_strong))
            .child(fav_icon)
            .child(fav_label);
        {
            let entity = weak.clone();
            let fav_item = crate::state::FavouriteItem {
                id: subject.id.to_string(),
                title: info.title.clone(),
                source: "bangumi".to_owned(),
                cover: if cover.is_empty() {
                    None
                } else {
                    Some(cover.clone())
                },
                episode: None,
                episode_index: None,
                added_at: 0,
            };
            fav_btn = fav_btn.on_click(move |_, _, app| {
                let _ = entity.update(app, |this, cx| this.toggle_favourite(fav_item.clone(), cx));
            });
        }
        actions = actions.child(fav_btn);
        copy = copy.child(actions);

        let hero = div()
            .flex()
            .items_start()
            .gap(theme.s(20.0))
            .px(theme.s(24.0))
            .pb(theme.s(20.0))
            .pr(theme.s(48.0))
            .child(hero_left)
            .child(copy);
        body = body.child(hero);

        // Tags + synopsis when browsing hits.
        if picked.is_none() && (!summary.is_empty() || !info.tags.is_empty()) {
            let mut section = div()
                .flex()
                .flex_col()
                .gap(theme.s(12.0))
                .mx(theme.s(24.0))
                .pt(theme.s(16.0))
                .border_t_1()
                .border_color(theme.sep);
            if !info.tags.is_empty() {
                let mut tags = div().flex().flex_wrap().gap(theme.s(6.0));
                for tag in info.tags.iter().take(8) {
                    tags = tags.child(
                        div()
                            .px(theme.s(10.0))
                            .py(theme.s(2.0))
                            .rounded_full()
                            .bg({
                                let mut c = theme.fill;
                                c.a *= 0.8;
                                c
                            })
                            .text_size(theme.caption())
                            .text_color(theme.label_2)
                            .child(tag.clone()),
                    );
                }
                section = section.child(tags);
            }
            if !summary.is_empty() {
                section = section.child(
                    div()
                        .text_size(theme.caption())
                        .line_height(relative(1.625))
                        .text_color(theme.label_2)
                        .child(summary.clone()),
                );
            }
            body = body.child(section);
        }

        // Sources / chapters section.
        let mut source_section = div()
            .flex()
            .flex_col()
            .mx(theme.s(24.0))
            .mt(theme.s(16.0))
            .pt(theme.s(16.0))
            .border_t_1()
            .border_color(theme.sep);

        if let Some(picked) = picked.clone() {
            let mut head = div()
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .mb(theme.s(10.0));
            {
                let entity = weak.clone();
                head = head.child(
                    div()
                        .id("anime-back")
                        .flex()
                        .items_center()
                        .gap(theme.s(4.0))
                        .h(theme.s(30.0))
                        .px(theme.s(12.0))
                        .rounded_full()
                        .bg(theme.fill)
                        .text_size(theme.footnote())
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label_2)
                        .cursor(CursorStyle::PointingHand)
                        .motion_press(|s| s.opacity(0.86))
                        .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let _ = entity.update(app, |this, cx| {
                                this.anime_overlay.picked = None;
                                this.anime_overlay.roads.clear();
                                this.anime_overlay.chapters_error = None;
                                this.anime_overlay.chapters_loading = false;
                                cx.notify();
                            });
                        })
                        .child(Icon::CaretLeft.el(12.0 * theme.scale, theme.label_2, false))
                        .child("返回片源"),
                );
            }
            head = head.child(div().flex_1());
            head = head.child(
                div()
                    .truncate()
                    .text_size(theme.caption())
                    .text_color(theme.label_3)
                    .child(format!(
                        "{} · {}",
                        picked.rule_name,
                        host_of(&picked.item.source)
                    )),
            );
            source_section = source_section.child(head);
            source_section = source_section.child(
                div()
                    .flex()
                    .flex_col()
                    .mb(theme.s(8.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(theme.title_3())
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label)
                            .child(picked.item.name.clone()),
                    )
                    .children(road.as_ref().filter(|_| !chapters_loading).map(|r| {
                        div()
                            .mt(theme.s(2.0))
                            .text_size(theme.footnote())
                            .text_color(theme.label_3)
                            .child(format!("{} · {} 集", r.name, r.urls.len()))
                    })),
            );

            if chapters_loading {
                let mut skeleton_grid = div().flex().flex_wrap().gap(px(episode_gap));
                for _ in 0..18 {
                    skeleton_grid = skeleton_grid.child(
                        div()
                            .h(theme.s(36.0))
                            .w(px(episode_cell_w))
                            .rounded(theme.s(10.0))
                            .bg(theme.fill),
                    );
                }
                let skeleton = div()
                    .flex()
                    .flex_col()
                    .gap(theme.s(12.0))
                    .px(theme.s(8.0))
                    .pt(theme.s(12.0))
                    .child(
                        div()
                            .h(theme.s(12.0))
                            .w(theme.s(96.0))
                            .rounded_full()
                            .bg(theme.fill),
                    )
                    .child(skeleton_grid);
                source_section = source_section.child(crate::ui::pulse(
                    SharedString::from("anime-chapters-skeleton"),
                    skeleton,
                    1500,
                ));
            } else if let Some(err) = chapters_error.clone() {
                let (title, detail) = anime::describe_error(Some(&err));
                let entity_retry = weak.clone();
                let entity_back = weak.clone();
                source_section = source_section.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(theme.s(10.0))
                        .px(theme.s(14.0))
                        .py(theme.s(12.0))
                        .rounded(theme.s(12.0))
                        .bg(theme.fill)
                        .child(Icon::Alert.el(15.0 * theme.scale, theme.bad, false))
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
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .mt(theme.s(2.0))
                                        .text_size(theme.footnote())
                                        .line_height(relative(1.45))
                                        .text_color(theme.label_3)
                                        .child(detail),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(theme.s(6.0))
                                        .mt(theme.s(8.0))
                                        .child(
                                            div()
                                                .id("anime-chapters-retry")
                                                .flex()
                                                .items_center()
                                                .h(theme.s(30.0))
                                                .px(theme.s(12.0))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(theme.sep)
                                                .bg(theme.fill)
                                                .text_size(theme.footnote())
                                                .font_weight(FontWeight(500.0))
                                                .text_color(theme.label)
                                                .cursor(CursorStyle::PointingHand)
                                                .motion_press(|s| s.opacity(0.86))
                                                .on_click(move |_, _, app| {
                                                    let picked = picked.clone();
                                                    let _ = entity_retry.update(app, |this, cx| {
                                                        this.choose_anime_hit(picked.clone(), cx);
                                                    });
                                                })
                                                .child("重试"),
                                        )
                                        .child(
                                            div()
                                                .id("anime-chapters-back")
                                                .flex()
                                                .items_center()
                                                .h(theme.s(30.0))
                                                .px(theme.s(10.0))
                                                .rounded_full()
                                                .text_size(theme.footnote())
                                                .font_weight(FontWeight(500.0))
                                                .text_color(theme.label_3)
                                                .cursor(CursorStyle::PointingHand)
                                                .motion_press(|s| s.opacity(0.86))
                                                .on_click(move |_, _, app| {
                                                    let _ = entity_back.update(app, |this, cx| {
                                                        this.anime_overlay.picked = None;
                                                        cx.notify();
                                                    });
                                                })
                                                .child("换一条"),
                                        ),
                                ),
                        ),
                );
            } else if roads.is_empty() {
                let entity_retry = weak.clone();
                let entity_back = weak.clone();
                let picked_retry = picked.clone();
                source_section = source_section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme.s(8.0))
                        .px(theme.s(14.0))
                        .py(theme.s(12.0))
                        .rounded(theme.s(12.0))
                        .bg(theme.fill)
                        .child(
                            div()
                                .text_size(theme.subhead())
                                .font_weight(FontWeight(500.0))
                                .text_color(theme.label)
                                .child("这条结果没有剧集"),
                        )
                        .child(
                            div()
                                .text_size(theme.footnote())
                                .line_height(relative(1.45))
                                .text_color(theme.label_3)
                                .child("规则解析不到播放线路，可能页面结构变了，也可能这个条目只有介绍页。"),
                        )
                        .child(
                            div().flex().items_center().gap(theme.s(6.0))
                                .child(
                                    div()
                                        .id("anime-noeps-retry")
                                        .flex()
                                        .items_center()
                                        .h(theme.s(30.0))
                                        .px(theme.s(12.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(theme.sep)
                                        .bg(theme.fill)
                                        .text_size(theme.footnote())
                                        .font_weight(FontWeight(500.0))
                                        .text_color(theme.label)
                                        .cursor(CursorStyle::PointingHand)
                                        .motion_press(|s| s.opacity(0.86))
                                        .on_click(move |_, _, app| {
                                            let picked = picked_retry.clone();
                                            let _ = entity_retry.update(app, |this, cx| this.choose_anime_hit(picked, cx));                                        })
                                        .child("重试"),
                                )
                                .child(
                                    div()
                                        .id("anime-noeps-back")
                                        .flex()
                                        .items_center()
                                        .h(theme.s(30.0))
                                        .px(theme.s(10.0))
                                        .rounded_full()
                                        .text_size(theme.footnote())
                                        .font_weight(FontWeight(500.0))
                                        .text_color(theme.label_3)
                                        .cursor(CursorStyle::PointingHand)
                                        .motion_press(|s| s.opacity(0.86))
                                        .on_click(move |_, _, app| {
                                            let _ = entity_back.update(app, |this, cx| {                                                this.anime_overlay.picked = None;
                                                cx.notify();
                                            });
                                        })
                                        .child("换一条"),
                                ),
                        ),
                );
            } else if let Some(current_road) = road.clone() {
                if roads.len() > 1 {
                    let mut road_section = div()
                        .flex()
                        .flex_col()
                        .gap(theme.s(8.0))
                        .px(theme.s(8.0))
                        .pt(theme.s(12.0));
                    road_section = road_section.child(
                        div()
                            .text_size(theme.caption())
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label_3)
                            .child("线路"),
                    );
                    let mut chips = div().flex().flex_wrap().gap(theme.s(6.0));
                    for (idx, r) in roads.iter().enumerate() {
                        let entity = weak.clone();
                        let active = idx == road_index;
                        let count_from = theme.label_3;
                        let count_to = alpha(theme.bg, 0.6);
                        let count = crate::ui::effects::animate_bool(
                            SharedString::from(format!("anime-road-count-{idx}")),
                            active,
                            div()
                                .flex_none()
                                .text_size(theme.s(10.0))
                                .text_color(count_from)
                                .child(format!("{} 集", r.urls.len())),
                            crate::ui::effects::spring_snappy(),
                            move |el, t| {
                                el.text_color(crate::ui::effects::blend_hsla(
                                    count_from, count_to, t,
                                ))
                            },
                        );
                        let chip = div()
                            .id(SharedString::from(format!("anime-road-{idx}")))
                            .flex()
                            .items_center()
                            .gap(theme.s(6.0))
                            .h(theme.s(36.0))
                            .max_w(relative(1.0))
                            .min_w(px(0.0))
                            .px(theme.s(12.0))
                            .rounded_full()
                            .border_1()
                            .border_color(alpha(theme.sep, 0.8))
                            .bg(alpha(theme.fill, 0.6))
                            .text_size(theme.s(12.0))
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .cursor(CursorStyle::PointingHand)
                            .motion_state_with_id(
                                SharedString::from(format!("anime-road-active-{idx}")),
                                active,
                                move |s| {
                                    s.border_color(gpui::transparent_black())
                                        .bg(theme.label)
                                        .text_color(theme.bg)
                                },
                            )
                            .motion_hover_with_id(
                                SharedString::from(format!("anime-road-hover-{idx}")),
                                move |s| {
                                    if active {
                                        s
                                    } else {
                                        s.bg(theme.fill).text_color(theme.label)
                                    }
                                },
                            )
                            .motion_press_with_id(
                                SharedString::from(format!("anime-road-press-{idx}")),
                                |s| s.opacity(0.86),
                            )
                            .child(div().truncate().child(r.name.clone()))
                            .child(count)
                            .on_click(move |_, _, app| {
                                let _ = entity.update(app, |this, cx| {
                                    this.anime_overlay.road_index = idx;
                                    cx.notify();
                                });
                            });
                        chips = chips.child(chip);
                    }
                    road_section = road_section.child(chips);
                    source_section = source_section.child(road_section);
                }

                let mut ep_section = div()
                    .flex()
                    .flex_col()
                    .gap(theme.s(8.0))
                    .px(theme.s(8.0))
                    .pt(theme.s(12.0));
                let mut ep_head = div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(theme.s(12.0));
                ep_head = ep_head
                    .child(
                        div()
                            .text_size(theme.caption())
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label_3)
                            .child(if roads.len() > 1 {
                                "选集".to_owned()
                            } else {
                                current_road.name.clone()
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme.s(10.5))
                            .text_color(theme.label_3)
                            .child(format!("{episode_count} 集")),
                    );
                ep_section = ep_section.child(ep_head);
                if current_road.urls.is_empty() {
                    ep_section = ep_section.child(
                        div()
                            .px(theme.s(12.0))
                            .py(theme.s(10.0))
                            .rounded(theme.s(10.0))
                            .bg(theme.fill)
                            .text_size(theme.footnote())
                            .text_color(theme.label_3)
                            .child("这条线路是空的。"),
                    );
                } else {
                    let mut grid = div().flex().flex_wrap().gap(px(episode_gap));
                    for (idx, _) in current_road.urls.iter().enumerate() {
                        let label = anime_label(&current_road, idx);
                        let is_current = playing_episode.as_deref()
                            == current_road.urls.get(idx).map(|s| s.as_str());
                        let entity = weak.clone();
                        let mut cell = div()
                            .id(SharedString::from(format!("anime-ep-{idx}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(theme.s(4.0))
                            .h(theme.s(36.0))
                            .w(px(episode_cell_w))
                            .min_w(px(0.0))
                            .px(theme.s(6.0))
                            .rounded(theme.s(10.0))
                            .border_1()
                            .text_size(theme.footnote())
                            .font_weight(FontWeight(500.0))
                            .cursor(CursorStyle::PointingHand)
                            .motion_press(|s| s.opacity(0.86));
                        cell = if is_current {
                            cell.border_color(gpui::transparent_black())
                                .bg(theme.accent_soft)
                                .text_color(theme.accent_text)
                        } else {
                            cell.border_color(alpha(theme.sep, 0.7))
                                .bg(alpha(theme.fill, 0.4))
                                .text_color(theme.label_2)
                                .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                        };
                        if is_current {
                            cell = cell.child(Icon::Play.el(
                                9.0 * theme.scale,
                                theme.accent_text,
                                true,
                            ));
                        }
                        cell =
                            cell.child(div().truncate().child(label))
                                .on_click(move |_, _, app| {
                                    let _ = entity
                                        .update(app, |this, cx| this.anime_play_episode(idx, cx));
                                });
                        grid = grid.child(cell);
                    }
                    ep_section = ep_section.child(grid);
                }
                ep_section = ep_section.child(
                    div()
                        .mt(theme.s(16.0))
                        .px(theme.s(8.0))
                        .text_size(theme.s(10.5))
                        .line_height(relative(1.6))
                        .text_color(theme.label_3)
                        .child("选一集后会在播放器里解析这条线路的播放地址，站点需要嗅探时最多等约 25 秒。"),
                );
                source_section = source_section.child(ep_section);
            }
        } else {
            // Hits list.
            let mut head = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.s(12.0))
                .mb(theme.s(10.0));
            head = head.child(
                div()
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.label)
                    .child("番剧片源"),
            );
            let status = if loading {
                "正在读取番剧规则…".to_owned()
            } else if searching {
                "正在搜索…".to_owned()
            } else if !outcomes.is_empty() {
                if failed_rules > 0 {
                    format!("{failed_rules} 条规则失败")
                } else {
                    format!("{hit_rules} 条规则命中")
                }
            } else if let Some(problem) = &rules_problem {
                if problem == "none" {
                    "还没有启用的番剧规则".to_owned()
                } else {
                    "番剧规则读取失败".to_owned()
                }
            } else if search_error.is_some() {
                "番剧搜索没有完成".to_owned()
            } else {
                "番剧片源".to_owned()
            };
            head = head.child(
                div()
                    .truncate()
                    .text_size(theme.footnote())
                    .text_color(theme.label_3)
                    .child(status),
            );
            source_section = source_section.child(head);

            if loading {
                let mut list = div().flex().flex_col().gap(theme.s(6.0));
                for _ in 0..3 {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.s(8.0))
                            .px(theme.s(8.0))
                            .py(theme.s(10.0))
                            .child(crate::ui::spinner(&theme, 14.0 * theme.scale))
                            .child(
                                div()
                                    .h(theme.s(12.0))
                                    .w(theme.s(140.0))
                                    .rounded_full()
                                    .bg(theme.fill),
                            ),
                    );
                }
                source_section = source_section.child(crate::ui::pulse(
                    SharedString::from("anime-rules-skeleton"),
                    list,
                    1500,
                ));
            } else if rules_problem.as_deref() == Some("error") {
                let (title, detail) = anime::describe_error(search_error.as_ref());
                let entity = weak.clone();
                let subject_retry = subject.clone();
                source_section = source_section.child(empty_block(
                    &theme,
                    Icon::Alert,
                    title,
                    detail,
                    Some(("重试", move |app: &mut gpui::App| {
                        let _ = entity.update(app, |this, cx| {
                            let subject = subject_retry.clone();
                            this.begin_anime_search(subject, cx);
                        });
                    })),
                ));
            } else if rules_problem.as_deref() == Some("none") {
                let entity = weak.clone();
                source_section = source_section.child(
                    empty_block(
                        &theme,
                        Icon::SlidersHorizontal,
                        "还没有启用的番剧规则",
                        "番剧由已安装的规则负责搜索与播放。去设置里装一条 Kazumi 兼容规则并启用，再回来打开这部番剧。",
                        Some((
                            "打开设置",
                            move |app: &mut gpui::App| {
                                let _ = entity.update(app, |this, cx| {
                                    this.close_anime_overlay(cx);
                                    this.navigate(crate::app::Route::Settings, cx);
                                });
                            },
                        )),
                    ),
                );
            } else if searching {
                let mut list = div().flex().flex_col().gap(theme.s(6.0));
                for _ in 0..requested.max(2) {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.s(8.0))
                            .px(theme.s(8.0))
                            .py(theme.s(10.0))
                            .child(crate::ui::spinner(&theme, 14.0 * theme.scale))
                            .child(
                                div()
                                    .h(theme.s(12.0))
                                    .w(theme.s(140.0))
                                    .rounded_full()
                                    .bg(theme.fill),
                            ),
                    );
                }
                source_section = source_section.child(crate::ui::pulse(
                    SharedString::from("anime-search-skeleton"),
                    list,
                    1500,
                ));
            } else if let Some(err) = search_error.clone() {
                let (title, detail) = anime::describe_error(Some(&err));
                let entity = weak.clone();
                let subject_retry = subject.clone();
                source_section = source_section.child(empty_block(
                    &theme,
                    Icon::Alert,
                    title,
                    detail,
                    Some(("重试", move |app: &mut gpui::App| {
                        let _ = entity.update(app, |this, cx| {
                            let subject = subject_retry.clone();
                            this.begin_anime_search(subject, cx);
                        });
                    })),
                ));
            } else if total_items == 0 {
                let entity = weak.clone();
                let subject_retry = subject.clone();
                let title = format!("没有找到「{}」", subject.title);
                source_section = source_section.child(empty_block(
                    &theme,
                    Icon::Search,
                    &title,
                    "不同站点收的番剧不一样。换个更短的名字，或在设置里多启用一条规则再试。",
                    Some(("重试", move |app: &mut gpui::App| {
                        let _ = entity.update(app, |this, cx| {
                            let subject = subject_retry.clone();
                            this.begin_anime_search(subject, cx);
                        });
                    })),
                ));
            } else {
                let mut list = div().flex().flex_col().gap(theme.s(6.0));
                for outcome in &outcomes {
                    let mut card = div()
                        .relative()
                        .flex()
                        .flex_col()
                        .gap(theme.s(4.0))
                        .px(theme.s(8.0))
                        .pt(theme.s(6.0))
                        .pb(theme.s(4.0))
                        .rounded(theme.s(12.0))
                        .bg(alpha(theme.fill, 0.3));
                    let mut header_left = div()
                        .flex()
                        .items_center()
                        .gap(theme.s(8.0))
                        .min_w(px(0.0))
                        .flex_1();
                    if outcome.error.is_none() && !outcome.items.is_empty() {
                        header_left = header_left
                            .child(div().size(theme.s(6.0)).rounded_full().bg(theme.good));
                    } else {
                        header_left = header_left
                            .child(div().size(theme.s(6.0)).rounded_full().bg(theme.label_4));
                    }
                    header_left = header_left.child(
                        div()
                            .truncate()
                            .text_size(theme.s(12.0))
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label)
                            .child(outcome.rule_name.clone()),
                    );
                    let count_label = if outcome.error.is_some() {
                        "失败".to_owned()
                    } else {
                        format!("{} 个", outcome.items.len())
                    };
                    header_left = header_left.child(
                        div()
                            .flex_none()
                            .text_size(theme.s(10.0))
                            .text_color(theme.label_3)
                            .child(count_label),
                    );
                    let elapsed = format_elapsed(outcome.elapsed_ms);
                    let mut header = div()
                        .flex()
                        .items_center()
                        .gap(theme.s(8.0))
                        .min_h(theme.s(32.0))
                        .px(theme.s(6.0))
                        .child(header_left);
                    if !elapsed.is_empty() {
                        header = header.child(
                            div()
                                .flex_none()
                                .text_size(theme.s(10.0))
                                .text_color(theme.label_3)
                                .child(elapsed),
                        );
                    }
                    card = card.child(header);
                    if let Some(err) = &outcome.error {
                        let (title, _) = anime::describe_error(Some(err));
                        card = card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(theme.s(2.0))
                                .px(theme.s(6.0))
                                .pb(theme.s(8.0))
                                .child(
                                    div()
                                        .text_size(theme.s(11.5))
                                        .font_weight(FontWeight(500.0))
                                        .text_color(theme.label)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(theme.s(10.5))
                                        .line_height(relative(1.5))
                                        .text_color(theme.label_3)
                                        .child(err.message.clone()),
                                ),
                        );
                    } else if outcome.items.is_empty() {
                        card = card.child(
                            div()
                                .px(theme.s(6.0))
                                .pb(theme.s(8.0))
                                .text_size(theme.s(10.5))
                                .line_height(relative(1.5))
                                .text_color(theme.label_3)
                                .child(format!("这条规则没有匹配到「{}」。", subject.title)),
                        );
                    } else {
                        let mut hits = div().flex().flex_col();
                        for item in outcome.items.iter().take(5) {
                            let entity = weak.clone();
                            let hit = PickedAnimeHit {
                                rule_id: outcome.rule_id.clone(),
                                rule_name: outcome.rule_name.clone(),
                                item: item.clone(),
                            };
                            let mut row = div()
                                .id(SharedString::from(format!("anime-hit-{}", item.source)))
                                .flex()
                                .items_center()
                                .gap(theme.s(8.0))
                                .min_h(theme.s(36.0))
                                .px(theme.s(6.0))
                                .py(theme.s(6.0))
                                .rounded(theme.s(8.0))
                                .text_size(theme.s(12.0))
                                .text_color(theme.label)
                                .cursor(CursorStyle::PointingHand)
                                .motion_press(|s| s.opacity(0.86))
                                .motion_hover(|s| s.bg(theme.fill))
                                .on_click(move |_, _, app| {
                                    let hit = hit.clone();
                                    let _ = entity.update(app, |this, cx| {
                                        this.choose_anime_hit(hit.clone(), cx)
                                    });
                                })
                                .child(div().flex_1().truncate().child(item.name.clone()));
                            let host = host_of(&item.source);
                            if wide_layout && !host.is_empty() {
                                row = row.child(
                                    div()
                                        .max_w(theme.s(120.0))
                                        .flex_none()
                                        .truncate()
                                        .text_size(theme.s(10.0))
                                        .text_color(theme.label_3)
                                        .child(host),
                                );
                            }
                            row = row.child(Icon::CaretRight.el(
                                10.0 * theme.scale,
                                theme.label_3,
                                false,
                            ));
                            hits = hits.child(row);
                        }
                        card = card.child(hits);
                        if outcome.items.len() > 5 {
                            card = card.child(
                                div()
                                    .px(theme.s(6.0))
                                    .py(theme.s(6.0))
                                    .text_size(theme.s(10.5))
                                    .text_color(theme.label_3)
                                    .child(format!("还有 {} 个结果", outcome.items.len() - 5)),
                            );
                        }
                    }
                    list = list.child(crate::ui::rise_in(
                        SharedString::from(format!("anime-rule-card-{}", outcome.rule_id)),
                        card,
                        220,
                        6.0,
                    ));
                }
                source_section = source_section.child(list);
            }
        }
        {
            let entity = weak.clone();
            let mut footer = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(theme.s(6.0))
                .gap_y(theme.s(4.0))
                .mt(theme.s(16.0))
                .pt(theme.s(12.0))
                .border_t_1()
                .border_color(alpha(theme.sep, 0.5))
                .child(
                    div()
                        .text_size(theme.caption())
                        .text_color(theme.label_3)
                        .child("片源由已启用的番剧规则提供"),
                );
            if !loading && rules_problem.as_deref() != Some("error") {
                footer = footer.child(
                    div()
                        .id("anime-manage-rules")
                        .ml_auto()
                        .text_size(theme.caption())
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label_3)
                        .cursor(CursorStyle::PointingHand)
                        .motion_press(|s| s.opacity(0.86))
                        .motion_hover(|s| s.text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let _ = entity.update(app, |this, cx| {
                                this.close_anime_overlay(cx);
                                this.navigate(crate::app::Route::Settings, cx);
                            });
                        })
                        .child("管理规则"),
                );
            }
            source_section = source_section.child(footer);
        }
        body = body.child(source_section);
        sheet = sheet.child(body);

        let backdrop = div()
            .id("anime-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.55))
            .on_click(cx.listener(|this, _, _, cx| this.close_anime_overlay(cx)));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("anime-backdrop-exit", backdrop).into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("anime-backdrop-enter", backdrop).into_any_element()
        };
        let sheet = if closing {
            crate::ui::effects::dialog_exit("anime-sheet-exit", sheet).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("anime-sheet-enter", sheet).into_any_element()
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
}

fn empty_block(
    theme: &crate::theme::Theme,
    icon: Icon,
    title: &str,
    detail: &str,
    action: Option<(&str, impl Fn(&mut gpui::App) + 'static)>,
) -> AnyElement {
    let mut root = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(theme.s(20.0))
        .py(theme.s(36.0))
        .text_center()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(44.0))
                .mb(theme.s(10.0))
                .rounded_full()
                .bg(theme.fill_2)
                .child(icon.el(20.0 * theme.scale, theme.label_2, false)),
        )
        .child(
            div()
                .text_size(theme.headline())
                .font_weight(FontWeight(600.0))
                .text_color(theme.label)
                .child(title.to_owned()),
        )
        .child(
            div()
                .mt(theme.s(4.0))
                .max_w(theme.s(340.0))
                .text_size(theme.subhead())
                .line_height(relative(1.5))
                .text_color(theme.label_2)
                .child(detail.to_owned()),
        );
    if let Some((label, on_click)) = action {
        // Generic closure is stored through an Rc because GPUI listeners are Fn.
        let handler = std::rc::Rc::new(on_click);
        root = root.child(
            div()
                .id(SharedString::from(format!("anime-empty-{}", label)))
                .mt(theme.s(14.0))
                .flex()
                .items_center()
                .h(theme.s(32.0))
                .px(theme.s(14.0))
                .rounded(theme.s(8.0))
                .bg(if label == "打开设置" {
                    theme.accent
                } else {
                    theme.fill_2
                })
                .text_color(if label == "打开设置" {
                    theme.accent_label
                } else {
                    theme.label
                })
                .text_size(theme.subhead())
                .font_weight(FontWeight(500.0))
                .cursor(CursorStyle::PointingHand)
                .motion_press(|s| s.opacity(0.86))
                .child(label.to_owned())
                .on_click(move |_, _, app| handler(app)),
        );
    }
    root.into_any_element()
}
