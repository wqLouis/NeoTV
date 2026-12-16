//! 影视片源面板: 豆瓣条目详情、简介、线路列表与在线测速，对应
//! `VideoSourceOverlay.svelte`。

use std::collections::HashMap;

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::api::{self, SearchGroup};
use crate::app::{NeoApp, SourceOverlayState};
use crate::components::cached_image::{ambient_image, want_ambient_image};
use crate::ui::icons::Icon;
use crate::ui::spinner;
use crate::ui::{MotionHoverExt, MotionPressExt, MotionStateExt};

pub fn normalize_title(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|ch| {
            !matches!(
                ch,
                ' ' | '\t'
                    | '\n'
                    | '\r'
                    | '·'
                    | '・'
                    | ':'
                    | '：'
                    | '-'
                    | '—'
                    | '_'
                    | '~'
                    | '!'
                    | '！'
                    | '?'
                    | '？'
                    | ','
                    | '，'
                    | '.'
                    | '。'
                    | '\''
                    | '"'
                    | '“'
                    | '”'
                    | '‘'
                    | '’'
                    | '《'
                    | '》'
                    | '('
                    | ')'
                    | '（'
                    | '）'
                    | '['
                    | ']'
                    | '【'
                    | '】'
            )
        })
        .collect()
}

pub fn clean_description(raw: &str) -> String {
    let mut text = raw.to_owned();
    for (needle, replacement) in [
        ("<br>", "\n"),
        ("<br/>", "\n"),
        ("<br />", "\n"),
        ("</p>", "\n"),
        ("</div>", "\n"),
        ("&nbsp;", " "),
        ("&#160;", " "),
        ("&amp;", "&"),
    ] {
        text = text.replace(needle, replacement);
    }
    // Strip remaining tags.
    let mut stripped = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    let mut cleaned = String::with_capacity(stripped.len());
    let mut last_space = false;
    for ch in stripped.chars() {
        if ch == ' ' || ch == '\t' || ch == '\u{3000}' {
            if !last_space {
                cleaned.push(' ');
                last_space = true;
            }
        } else {
            last_space = false;
            cleaned.push(ch);
        }
    }
    let cleaned = cleaned.trim().to_owned();
    let lower = cleaned.to_lowercase();
    if cleaned.is_empty()
        || cleaned.starts_with("暂无")
        || cleaned.starts_with("无简介")
        || lower.starts_with("no introduction")
        || lower.starts_with("no summary")
    {
        return String::new();
    }
    cleaned
}

impl NeoApp {
    pub fn load_source_overlay(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.source_overlay.item.clone() else {
            return;
        };
        self.source_overlay.token += 1;
        let token = self.source_overlay.token;
        let mut overlay = SourceOverlayState {
            open: true,
            item: Some(item.clone()),
            loading: true,
            token,
            ..Default::default()
        };
        for cached in self.user.speed.load("default") {
            if cached.source_id.starts_with("custom_") {
                overlay.latency.insert(cached.source_id, cached.latency_ms);
            } else {
                overlay.latency.insert(cached.source_id, cached.latency_ms);
            }
        }
        self.source_overlay = overlay;

        let selected = self.settings.selected_apis();
        let custom = self.settings.custom_apis.clone();
        let yellow = self.settings.yellow_filter_enabled;
        let commentary = self.settings.commentary_filter_enabled;
        let entity = cx.entity().downgrade();
        let query = item.title.clone();
        let subject_id = item.id.clone();
        let _title = item.title.clone();
        let types = item.types.clone().unwrap_or_default();

        /* The Douban abstract is detail chrome; it must not hold the source
        list behind a slow or blocked endpoint. Tauri fetches it in its own
        effect, so do the same here and update the panel when it lands. */
        {
            let abstract_entity = cx.entity().downgrade();
            let abstract_id = subject_id.clone();
            let abstract_token = token;
            cx.spawn(async move |_this, cx| {
                let abstract_ = api::fetch_subject_abstract(&abstract_id).await;
                let _ = abstract_entity.update(cx, |app, cx| {
                    let same_item = app
                        .source_overlay
                        .item
                        .as_ref()
                        .is_some_and(|item| item.id == abstract_id);
                    if app.source_overlay.open
                        && app.source_overlay.token == abstract_token
                        && same_item
                    {
                        app.source_overlay.abstract_ = abstract_;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.spawn(async move |_this, cx| {
            let results = api::search(&query, &selected, &custom, yellow, commentary).await;
            let wanted = normalize_title(&query);
            let candidates: Vec<String> = results
                .iter()
                .filter(|r| normalize_title(&r.vod_name) == wanted)
                .map(|r| clean_description(r.vod_content.as_deref().unwrap_or("")))
                .filter(|text| text.chars().count() > 60)
                .collect();
            let description = candidates
                .into_iter()
                .max_by_key(|text| text.chars().count())
                .unwrap_or_default();
            let is_movie = types
                .iter()
                .any(|t| t.contains("电影") || t.to_lowercase().contains("film"));
            let latency_snapshot = {
                let mut map = HashMap::new();
                if let Some(app) = entity.upgrade() {
                    map = app.read_with(cx, |app, _| app.source_overlay.latency.clone());
                }
                map
            };
            let groups =
                api::group_and_score(&results, &latency_snapshot, &query, is_movie, &types);
            let _ = entity.update(cx, |app, cx| {
                if !app.source_overlay.open || app.source_overlay.token != token {
                    return;
                }
                app.source_overlay.description = description.clone();
                app.source_overlay.raw_results = results.clone();
                app.source_overlay.groups = groups;
                app.source_overlay.loading = false;
                app.source_overlay.failed = false;
                cx.notify();
            });
            if results.is_empty() {
                return;
            }
            // Probe uncached sources three at a time and re-rank live.
            let mut codes: Vec<String> = results.iter().map(|r| r.source_code.clone()).collect();
            codes.sort();
            codes.dedup();
            codes.retain(|code| {
                entity
                    .upgrade()
                    .map(|app| {
                        !app.read_with(cx, |app, _| app.source_overlay.latency.contains_key(code))
                    })
                    .unwrap_or(false)
            });
            if codes.is_empty() {
                return;
            }
            let _ = entity.update(cx, |app, cx| {
                if !app.source_overlay.open || app.source_overlay.token != token {
                    return;
                }
                app.source_overlay.measuring = true;
                cx.notify();
            });
            let custom_for = |code: &str| -> Option<String> {
                code.strip_prefix("custom_")
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|i| custom.get(i))
                    .map(|site| site.api.clone())
            };
            let mut tasks = tokio::task::JoinSet::new();
            for code in codes {
                let custom_url = custom_for(&code);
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
                            if !app.source_overlay.open || app.source_overlay.token != token {
                                return;
                            }
                            app.source_overlay.latency.insert(code, result.latency_ms);
                            let term = app
                                .source_overlay
                                .item
                                .as_ref()
                                .map(|i| i.title.clone())
                                .unwrap_or_default();
                            let raw = app.source_overlay.raw_results.clone();
                            let tags = app
                                .source_overlay
                                .item
                                .as_ref()
                                .and_then(|i| i.types.clone())
                                .unwrap_or_default();
                            let is_movie = tags.iter().any(|t| t.contains("电影"));
                            app.source_overlay.groups = api::group_and_score(
                                &raw,
                                &app.source_overlay.latency,
                                &term,
                                is_movie,
                                &tags,
                            );
                            app.save_source_speed_cache();
                            cx.notify();
                        });
                    }
                }
            }
            while let Some(joined) = tasks.join_next().await {
                if let Ok((code, result)) = joined {
                    let _ = entity.update(cx, |app, cx| {
                        if !app.source_overlay.open || app.source_overlay.token != token {
                            return;
                        }
                        app.source_overlay.latency.insert(code, result.latency_ms);
                        let term = app
                            .source_overlay
                            .item
                            .as_ref()
                            .map(|i| i.title.clone())
                            .unwrap_or_default();
                        let raw = app.source_overlay.raw_results.clone();
                        let tags = app
                            .source_overlay
                            .item
                            .as_ref()
                            .and_then(|i| i.types.clone())
                            .unwrap_or_default();
                        let is_movie = tags.iter().any(|t| t.contains("电影"));
                        app.source_overlay.groups = api::group_and_score(
                            &raw,
                            &app.source_overlay.latency,
                            &term,
                            is_movie,
                            &tags,
                        );
                        app.save_source_speed_cache();
                        cx.notify();
                    });
                }
            }
            let _ = entity.update(cx, |app, cx| {
                if !app.source_overlay.open || app.source_overlay.token != token {
                    return;
                }
                app.source_overlay.measuring = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn close_source_overlay(&mut self, cx: &mut Context<Self>) {
        if !self.source_overlay.open || self.source_overlay.closing {
            return;
        }
        self.save_source_speed_cache();
        self.source_overlay.closing = true;
        cx.notify();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(190))
                .await;
            let _ = entity.update(cx, |app, cx| {
                if app.source_overlay.closing {
                    app.source_overlay.open = false;
                    app.source_overlay.closing = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_source_speed_cache(&self) {
        let mut results: Vec<api::SpeedTestResult> = self
            .source_overlay
            .latency
            .iter()
            .map(|(source_id, latency_ms)| {
                let source_name = self
                    .source_overlay
                    .raw_results
                    .iter()
                    .find(|r| &r.source_code == source_id)
                    .map(|r| r.source_name.clone())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| api::api_site_name(source_id));
                api::SpeedTestResult {
                    source_id: source_id.clone(),
                    source_name,
                    latency_ms: *latency_ms,
                    download_speed_kbps: 0.0,
                    status: "success".to_owned(),
                    error: None,
                    network_id: "default".to_owned(),
                }
            })
            .collect();
        results.sort_by(|left, right| left.source_id.cmp(&right.source_id));
        self.user.speed.save("default", &results);
    }

    fn source_group_download_busy(&self, group_name: &str) -> bool {
        self.download_picker.open
            && self.download_picker.loading
            && self.download_picker.title == group_name
    }

    pub fn render_source_overlay(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let state = &self.source_overlay;
        let Some(item) = state.item.clone() else {
            return div().into_any_element();
        };
        let closing = state.closing;
        let abstract_ = state.abstract_.clone();
        let loading = state.loading;
        let failed = state.failed;
        let measuring = state.measuring;
        let groups = state.groups.clone();
        let latency = state.latency.clone();
        let description = state.description.clone();
        let synopsis_open = state.synopsis_open;
        let sources_open = state.sources_open;
        let abstract_data = abstract_.clone();

        let cover = if item.cover.is_empty() {
            item.cover_url.clone().unwrap_or_default()
        } else {
            item.cover.clone()
        };
        if !cover.is_empty() {
            want_ambient_image(&self.images, cx, &cover, Some("https://movie.douban.com/"));
        }
        let scroll_y = (-f32::from(self.source_overlay.body_scroll.offset().y)).max(0.0);
        let scroll_max = f32::from(self.source_overlay.body_scroll.max_offset().y);
        let body_fade_top = scroll_y > 1.0;
        let body_fade_bottom = scroll_y < scroll_max - 1.0;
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
            self.image_element_rounded(
                &cover,
                Some("https://movie.douban.com/"),
                Some(theme.s(12.0)),
                cx,
            )
        };

        let types: Vec<String> = abstract_
            .as_ref()
            .map(|a| a.types.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| item.types.clone().unwrap_or_default());
        let meta = {
            let mut parts: Vec<String> = Vec::new();
            if let Some(a) = &abstract_ {
                if !a.year.is_empty() {
                    parts.push(a.year.clone());
                }
            }
            for t in types
                .iter()
                .filter(|t| !matches!(t.as_str(), "热门" | "最新" | "豆瓣高分" | "经典"))
                .take(2)
            {
                parts.push(t.clone());
            }
            let region = abstract_
                .as_ref()
                .map(|a| a.regions.clone())
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| item.regions.clone().unwrap_or_default());
            if let Some(r) = region.first() {
                parts.push(r.clone());
            }
            if let Some(a) = &abstract_ {
                if !a.duration.is_empty() {
                    parts.push(a.duration.clone());
                }
            }
            parts.join(" · ")
        };
        let score = abstract_
            .as_ref()
            .map(|a| a.rate.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| item.rate.clone());
        let directors = abstract_
            .as_ref()
            .map(|a| a.directors.clone())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| item.director.clone().unwrap_or_default());
        let cast = abstract_
            .as_ref()
            .map(|a| a.actors.clone())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| item.actors.clone().unwrap_or_default());
        let credits = [
            if directors.is_empty() {
                String::new()
            } else {
                format!(
                    "导演 {}",
                    directors
                        .iter()
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" / ")
                )
            },
            if cast.is_empty() {
                String::new()
            } else {
                format!(
                    "主演 {}",
                    cast.iter().take(3).cloned().collect::<Vec<_>>().join(" / ")
                )
            },
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

        let wanted = normalize_title(&item.title);
        let primary: Vec<SearchGroup> = groups
            .iter()
            .filter(|g| normalize_title(&g.name).contains(&wanted))
            .cloned()
            .collect();
        let others: Vec<SearchGroup> = groups
            .iter()
            .filter(|g| !normalize_title(&g.name).contains(&wanted))
            .cloned()
            .collect();
        let best_group = primary.first().or_else(|| groups.first()).cloned();
        let best_source = best_group.as_ref().and_then(|g| g.sources.first()).cloned();
        let total_lines: usize = groups.iter().map(|g| g.sources.len()).sum();
        let speed_ranked = !groups.is_empty()
            && groups.iter().all(|g| {
                g.sources
                    .first()
                    .map(|s| latency.contains_key(&s.result.source_code))
                    .unwrap_or(false)
            });
        let favourited = self
            .user
            .storage
            .favourites_get_all()
            .iter()
            .any(|f| f.id == item.id && f.source == "douban");

        let weak = cx.entity().downgrade();
        let play_entity = weak.clone();
        let fav_entity = weak.clone();
        let download_entity = weak.clone();
        let retry_entity = weak.clone();

        let mut sheet = div()
            .relative()
            .flex()
            .flex_col()
            .w(px(
                (self.width - f32::from(theme.s(48.0))).clamp(320.0, 640.0)
            ))
            .max_h(px(
                (self.height - f32::from(theme.s(32.0))).clamp(320.0, 704.0)
            ))
            .rounded(theme.s(20.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone()).inset(),
                gpui::BoxShadow::new(px(0.0), px(18.0), crate::ui::ha(0x000000, 0.6))
                    .blur_radius(theme.s(48.0)),
                gpui::BoxShadow::new(px(0.0), px(32.0), crate::ui::ha(0x000000, 0.45))
                    .blur_radius(theme.s(68.0)),
            ])
            .overflow_hidden()
            .occlude();
        if !cover.is_empty() {
            let ambient = {
                let store = self.images.read(cx);
                ambient_image(&theme, &store, &cover, Some(theme.s(20.0)), "source")
            };
            let mut veil = theme.bg_elev;
            veil.a = 0.42;
            let mut veil2 = theme.bg_elev;
            veil2.a = 0.94;
            let mut specular = theme.glass_highlight;
            specular.a *= if theme.dark { 0.16 } else { 0.32 };
            let mut specular_end = specular;
            specular_end.a = 0.0;
            sheet =
                sheet
                    .child(crate::ui::effects::animate_bool(
                        "source-ambient-veil",
                        theme.dark,
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(theme.s(20.0))
                            .child(ambient),
                        crate::ui::effects::spring_smooth(),
                        move |el, t| el.opacity(0.24 + 0.10 * t),
                    ))
                    .child(div().absolute().inset_0().rounded(theme.s(20.0)).bg(
                        gpui::linear_gradient(
                            165.0,
                            gpui::linear_color_stop(veil, 0.0),
                            gpui::linear_color_stop(veil2, 1.0),
                        ),
                    ))
                    .child(
                        div()
                            .absolute()
                            .top(px(0.0))
                            .left(px(0.0))
                            .right(px(0.0))
                            .h(theme.s(150.0))
                            .bg(gpui::linear_gradient(
                                180.0,
                                gpui::linear_color_stop(specular, 0.0),
                                gpui::linear_color_stop(specular_end, 1.0),
                            )),
                    );
        }

        // Unified scroll body.
        let mut body = div()
            .id("source-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.source_overlay.body_scroll)
            .on_scroll(cx.listener(|this, _, _, cx| {
                let _ = &mut this.source_overlay;
                cx.notify();
            }))
            .pt(theme.s(24.0))
            .pb(theme.s(24.0));

        // Hero header.
        let mut hero_left = div()
            .flex()
            .flex_none()
            .flex_col()
            .items_center()
            .gap(theme.s(12.0));
        hero_left = hero_left.child(
            div()
                .w(theme.s(112.0))
                .h(theme.s(168.0))
                .rounded(theme.s(12.0))
                .bg(theme.fill_2)
                .child(poster),
        );

        let mut copy = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .pt(theme.s(2.0));
        let mut meta_row = div().flex().flex_wrap().items_center().gap(theme.s(8.0));
        if !score.is_empty() {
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
                    .child(format!("豆瓣 {score}")),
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
                .child(item.title.clone()),
        );
        if !credits.is_empty() {
            copy = copy.child(
                div()
                    .mt(theme.s(6.0))
                    .text_size(theme.footnote())
                    .line_height(relative(1.4))
                    .text_color(theme.label_2)
                    .child(credits),
            );
        }

        // Primary action row.
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.s(8.0))
            .mt(theme.s(16.0));
        let mut play_button = div()
            .id("source-play")
            .flex()
            .items_center()
            .justify_center()
            .gap(theme.s(6.0))
            .h(theme.s(36.0))
            .px(theme.s(18.0))
            .rounded_full()
            .bg(theme.accent)
            .text_color(theme.accent_label)
            .text_size(theme.body())
            .font_weight(FontWeight(600.0))
            .cursor(CursorStyle::PointingHand)
            .motion_press(|s| s.opacity(0.86))
            .motion_hover(|s| s.opacity(0.93));
        if loading || best_group.is_none() {
            play_button = play_button.opacity(0.45).cursor(CursorStyle::Arrow);
            if loading {
                play_button = play_button
                    .child(spinner(&theme, 14.0 * theme.scale))
                    .child("正在查找线路…");
            } else {
                play_button = play_button
                    .child(Icon::Play.el(14.0 * theme.scale, theme.accent_label, true))
                    .child("立即播放");
            }
        } else {
            let title_play = item.title.clone();
            let cover_play = cover.clone();
            let group_play = best_group.clone().unwrap();
            play_button = play_button
                .child(Icon::Play.el(14.0 * theme.scale, theme.accent_label, true))
                .child("立即播放")
                .on_click(move |_, _, app| {
                    let title = title_play.clone();
                    let cover = cover_play.clone();
                    let group = group_play.clone();
                    let _ = play_entity.update(app, |this, cx| {
                        this.play_source_group(
                            &title,
                            &cover,
                            &group,
                            group.sources.first().cloned().as_ref(),
                            cx,
                        );
                    });
                });
        }
        actions = actions.child(play_button);

        let fav_icon = crate::ui::effects::svg_pop(
            SharedString::from(format!("source-fav-icon-{favourited}")),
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
            SharedString::from(format!("source-fav-label-{favourited}")),
            div().child(if favourited { "已收藏" } else { "收藏" }),
            160,
        );
        let mut fav_button = div()
            .id("source-fav")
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
            .motion_state_with_id("source-fav-active", favourited, move |s| {
                s.bg(theme.accent_soft)
                    .border_color(theme.accent_soft)
                    .text_color(theme.accent_text)
            })
            .motion_press_with_id("source-fav-press", |s| s.opacity(0.86))
            .motion_hover_with_id("source-fav-hover", move |s| s.bg(theme.glass_strong))
            .child(fav_icon)
            .child(fav_label);
        {
            let fav_item = crate::state::FavouriteItem {
                id: item.id.clone(),
                title: item.title.clone(),
                source: "douban".to_owned(),
                cover: if cover.is_empty() {
                    None
                } else {
                    Some(cover.clone())
                },
                episode: None,
                episode_index: None,
                added_at: 0,
            };
            fav_button = fav_button.on_click(move |_, _, app| {
                let _ =
                    fav_entity.update(app, |this, cx| this.toggle_favourite(fav_item.clone(), cx));
            });
        }
        actions = actions.child(fav_button);

        if let Some(group) = best_group.clone() {
            let download_group = group.clone();
            let dl_title = group.name.clone();
            let dl_cover = cover.clone();
            let downloading = self.source_group_download_busy(&group.name);
            let download_btn = div()
                .id("source-download")
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(36.0))
                .rounded_full()
                .bg(theme.glass)
                .border_1()
                .border_color(theme.glass_line)
                .text_color(theme.label_2)
                .opacity(if downloading { 0.42 } else { 1.0 })
                .cursor(if downloading {
                    CursorStyle::Arrow
                } else {
                    CursorStyle::PointingHand
                })
                .motion_hover_with_id("source-download-hover", move |s| {
                    if downloading {
                        s
                    } else {
                        s.text_color(theme.label).bg(theme.glass_strong)
                    }
                })
                .on_click(move |_, _, app| {
                    if downloading {
                        return;
                    }
                    let group = download_group.clone();
                    let title = dl_title.clone();
                    let download_cover = dl_cover.clone();
                    let _ = download_entity.update(app, |this, cx| {
                        if this.source_group_download_busy(&group.name) {
                            return;
                        }
                        this.open_download_picker_for_group(title, download_cover, group, cx);
                    });
                });
            let download_btn = download_btn.child(if downloading {
                spinner(&theme, 14.0 * theme.scale).into_any_element()
            } else {
                Icon::Download
                    .el(15.0 * theme.scale, theme.label_2, false)
                    .into_any_element()
            });
            actions = actions.child(download_btn);
        }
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

        // Synopsis and quote.
        let quote = abstract_data.as_ref().and_then(|a| a.quote.clone());
        if !description.is_empty() || quote.is_some() {
            let mut synopsis = div()
                .flex()
                .flex_col()
                .gap(theme.s(12.0))
                .mx(theme.s(24.0))
                .pt(theme.s(16.0))
                .border_t_1()
                .border_color(theme.sep);
            if !description.is_empty() {
                let chars: Vec<char> = description.chars().collect();
                let long = chars.len() > 220;
                let shown: String = if long && !synopsis_open {
                    chars.iter().take(220).collect::<String>() + "…"
                } else {
                    description.clone()
                };
                synopsis = synopsis.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(theme.s(4.0))
                        .child(
                            div()
                                .text_size(theme.caption())
                                .line_height(relative(1.625))
                                .text_color(theme.label_2)
                                .child(shown),
                        )
                        .children(long.then(|| {
                            let entity = weak.clone();
                            div()
                                .id("source-expand")
                                .text_size(theme.footnote())
                                .font_weight(FontWeight(500.0))
                                .text_color(theme.accent_text)
                                .cursor(CursorStyle::PointingHand)
                                .motion_press(|s| s.opacity(0.86))
                                .on_click(move |_, _, app| {
                                    let _ = entity.update(app, |this, cx| {
                                        this.source_overlay.synopsis_open =
                                            !this.source_overlay.synopsis_open;
                                        cx.notify();
                                    });
                                })
                                .child(if synopsis_open {
                                    "收起简介"
                                } else {
                                    "展开简介"
                                })
                        })),
                );
            }
            if let Some((content, author)) = quote {
                synopsis = synopsis.child(
                    div()
                        .flex()
                        .flex_col()
                        .px(theme.s(14.0))
                        .py(theme.s(10.0))
                        .rounded(theme.s(10.0))
                        .bg(theme.fill)
                        .text_size(theme.footnote())
                        .line_height(relative(1.625))
                        .text_color(theme.label_2)
                        .child(format!("“{content}”"))
                        .children((!author.is_empty()).then(|| {
                            div()
                                .mt(theme.s(4.0))
                                .text_size(theme.caption())
                                .text_color(theme.label_3)
                                .child(format!("— {author}"))
                        })),
                );
            }
            body = body.child(synopsis);
        }

        // Line status section.
        let mut section = div()
            .flex()
            .flex_col()
            .mx(theme.s(24.0))
            .mt(theme.s(16.0))
            .pt(theme.s(14.0))
            .border_t_1()
            .border_color(theme.sep);

        if loading {
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.s(8.0))
                    .text_size(theme.footnote())
                    .text_color(theme.label_3)
                    .child(spinner(&theme, 12.0 * theme.scale))
                    .child("正在自动匹配最快线路…"),
            );
        } else if groups.is_empty() {
            let retry_item = item.clone();
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme.s(12.0))
                    .px(theme.s(14.0))
                    .py(theme.s(12.0))
                    .rounded(theme.s(10.0))
                    .bg(theme.fill)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.s(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(theme.s(32.0))
                                    .rounded_full()
                                    .bg(theme.fill_2)
                                    .child(if failed {
                                        Icon::Alert.el(16.0 * theme.scale, theme.label_2, false)
                                    } else {
                                        Icon::Film.el(16.0 * theme.scale, theme.label_2, false)
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(theme.subhead())
                                            .font_weight(FontWeight(500.0))
                                            .text_color(theme.label)
                                            .child(if failed {
                                                "片源查询失败"
                                            } else {
                                                "暂无可用线路"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme.footnote())
                                            .text_color(theme.label_3)
                                            .child(if failed {
                                                "检查网络连接后重试"
                                            } else {
                                                "可以重试或在搜索页手动查找"
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("source-retry")
                            .flex()
                            .items_center()
                            .h(theme.s(28.0))
                            .px(theme.s(12.0))
                            .rounded_full()
                            .bg(theme.fill_2)
                            .text_size(theme.footnote())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label)
                            .cursor(CursorStyle::PointingHand)
                            .motion_press(|s| s.opacity(0.86))
                            .motion_hover(|s| s.bg(theme.fill_3))
                            .on_click(move |_, _, app| {
                                let _ = retry_entity.update(app, |this, cx| {
                                    this.source_overlay.item = Some(retry_item.clone());
                                    this.load_source_overlay(cx);
                                });
                            })
                            .child("重试"),
                    ),
            );
        } else {
            let mut status = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme.s(8.0));
            let mut left = div()
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .text_size(theme.footnote())
                .text_color(theme.label_2);
            if let Some(source) = &best_source {
                let ms = source.speed_ms;
                let dot = signal_color(&theme, ms);
                left = left
                    .child(div().size(theme.s(8.0)).rounded_full().bg(dot))
                    .child(div().truncate().child(format!(
                        "{} · {}",
                        if speed_ranked {
                            "已选最快线路"
                        } else {
                            "默认线路"
                        },
                        source.result.source_name
                    )));
                if let Some(ms) = ms {
                    left = left.child(div().text_color(theme.label_3).child(format_speed_ms(ms)));
                } else if measuring {
                    left = left.child(div().text_color(theme.label_3).child("测速中…"));
                }
            }
            status = status.child(left);
            if total_lines > 1 || groups.len() > 1 {
                let entity = weak.clone();
                status = status.child(
                    div()
                        .id("source-toggle-lines")
                        .flex()
                        .items_center()
                        .gap(theme.s(4.0))
                        .h(theme.s(28.0))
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
                                this.source_overlay.sources_open =
                                    !this.source_overlay.sources_open;
                                cx.notify();
                            });
                        })
                        .child(if sources_open {
                            "收起线路".to_owned()
                        } else {
                            format!("切换线路 ({total_lines})")
                        })
                        .child(Icon::CaretDown.el(10.0 * theme.scale, theme.label_2, false)),
                );
            }
            section = section.child(status);

            if sources_open {
                let list_state = if measuring {
                    "正在测速…".to_owned()
                } else if !latency.is_empty() {
                    "已按速度排序".to_owned()
                } else {
                    String::new()
                };
                if !list_state.is_empty() {
                    section = section.child(
                        div()
                            .mt(theme.s(8.0))
                            .text_size(theme.caption())
                            .text_color(theme.label_3)
                            .child(list_state),
                    );
                }
                let mut list = div().flex().flex_col().gap(theme.s(10.0)).mt(theme.s(10.0));
                for (index, group) in primary.iter().enumerate() {
                    list = list.child(self.source_group_card(
                        group,
                        index == 0 && speed_ranked,
                        &theme,
                        &weak,
                        &cover,
                    ));
                }
                if !others.is_empty() {
                    let entity = weak.clone();
                    let fold = self.source_overlay.fold_open || primary.is_empty();
                    list = list.child(
                        div()
                            .id("source-other-fold")
                            .flex()
                            .items_center()
                            .gap(theme.s(8.0))
                            .px(theme.s(8.0))
                            .py(theme.s(6.0))
                            .rounded(theme.s(10.0))
                            .text_size(theme.footnote())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .cursor(CursorStyle::PointingHand)
                            .motion_press(|s| s.opacity(0.86))
                            .motion_hover(|s| s.bg(theme.fill))
                            .on_click(move |_, _, app| {
                                let _ = entity.update(app, |this, cx| {
                                    this.source_overlay.fold_open = !this.source_overlay.fold_open;
                                    cx.notify();
                                });
                            })
                            .child("其他相似结果")
                            .child(
                                div()
                                    .text_color(theme.label_3)
                                    .child(other_count_label(others.len())),
                            )
                            .child(div().flex_1())
                            .child(Icon::CaretDown.el(11.0 * theme.scale, theme.label_3, false)),
                    );
                    if fold {
                        for group in &others {
                            list = list
                                .child(self.source_group_card(group, false, &theme, &weak, &cover));
                        }
                    }
                }
                section = section.child(list);
            }
        }
        body = body.child(section);

        let mut fade = theme.bg_elev;
        fade.a = 0.0;
        let mut body_wrap = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .child(body);
        if body_fade_top {
            body_wrap = body_wrap.child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .right(px(0.0))
                    .h(theme.s(48.0))
                    .rounded_t(theme.s(20.0))
                    .bg(gpui::linear_gradient(
                        0.0,
                        gpui::linear_color_stop(fade, 0.0),
                        gpui::linear_color_stop(theme.bg_elev, 1.0),
                    )),
            );
        }
        if body_fade_bottom {
            body_wrap = body_wrap.child(
                div()
                    .absolute()
                    .bottom(px(0.0))
                    .left(px(0.0))
                    .right(px(0.0))
                    .h(theme.s(64.0))
                    .rounded_b(theme.s(20.0))
                    .bg(gpui::linear_gradient(
                        180.0,
                        gpui::linear_color_stop(fade, 0.0),
                        gpui::linear_color_stop(theme.bg_elev, 1.0),
                    )),
            );
        }
        sheet = sheet.child(body_wrap);

        // Floating close button.
        let close_entity = weak.clone();
        sheet = sheet.child(
            div()
                .id("source-close")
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
                    let _ = close_entity.update(app, |this, cx| this.close_source_overlay(cx));
                })
                .child(Icon::Close.el(15.0 * theme.scale, theme.label_2, false)),
        );

        let backdrop = div()
            .id("source-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.55))
            .on_click(cx.listener(|this, _, _, cx| this.close_source_overlay(cx)));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("source-backdrop-exit", backdrop).into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("source-backdrop-enter", backdrop).into_any_element()
        };
        let sheet = if closing {
            crate::ui::effects::dialog_exit("source-sheet-exit", sheet).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("source-sheet-enter", sheet).into_any_element()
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

    fn source_group_card(
        &self,
        group: &SearchGroup,
        emphasized: bool,
        theme: &crate::theme::Theme,
        weak: &gpui::WeakEntity<NeoApp>,
        cover: &str,
    ) -> AnyElement {
        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.s(8.0))
            .mb(theme.s(8.0));
        let mut title_row = div()
            .flex()
            .items_baseline()
            .gap(theme.s(8.0))
            .min_w(px(0.0))
            .child(
                div()
                    .truncate()
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.label)
                    .child(group.name.clone()),
            );
        if let Some(year) = &group.year {
            title_row = title_row.child(
                div()
                    .text_size(theme.caption())
                    .text_color(theme.label_3)
                    .child(year.clone()),
            );
        }
        header = header.child(title_row);
        {
            let entity = weak.clone();
            let group_dl = group.clone();
            let title = group.name.clone();
            let cover = if group.cover.is_some() {
                group.cover.clone().unwrap_or_default()
            } else {
                cover.to_owned()
            };
            let downloading = self.source_group_download_busy(&group.name);
            let btn = div()
                .id(SharedString::from(format!("source-group-dl-{}", group.id)))
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(28.0))
                .rounded_full()
                .text_color(theme.label_3)
                .opacity(if downloading { 0.42 } else { 1.0 })
                .cursor(if downloading {
                    CursorStyle::Arrow
                } else {
                    CursorStyle::PointingHand
                })
                .motion_hover_with_id(
                    SharedString::from(format!("source-group-dl-hover-{}", group.id)),
                    move |s| {
                        if downloading {
                            s
                        } else {
                            s.bg(theme.fill_2).text_color(theme.label)
                        }
                    },
                )
                .on_click(move |_, _, app| {
                    let group = group_dl.clone();
                    let title = title.clone();
                    let cover = cover.clone();
                    let _ = entity.update(app, |this, cx| {
                        if this.source_group_download_busy(&group.name) {
                            return;
                        }
                        this.open_download_picker_for_group(title, cover, group, cx);
                    });
                });
            let btn = btn.child(if downloading {
                spinner(theme, 13.0 * theme.scale).into_any_element()
            } else {
                Icon::Download
                    .el(14.0 * theme.scale, theme.label_3, false)
                    .into_any_element()
            });
            header = header.child(btn);
        }

        let mut chips = div().flex().flex_wrap().gap(theme.s(6.0));
        for (idx, scored) in group.sources.iter().enumerate() {
            let fastest = emphasized && idx == 0;
            let entity = weak.clone();
            let group_play = group.clone();
            let scored_play = scored.clone();
            let title = group.name.clone();
            let cover = if group.cover.is_some() {
                group.cover.clone().unwrap_or_default()
            } else {
                cover.to_owned()
            };
            let dot_color = signal_color(theme, scored.speed_ms);
            let mut chip = div()
                .id(SharedString::from(format!(
                    "source-line-{}-{idx}",
                    group.id
                )))
                .flex()
                .items_center()
                .gap(theme.s(6.0))
                .h(theme.s(32.0))
                .px(theme.s(12.0))
                .rounded_full()
                .text_size(theme.footnote())
                .font_weight(FontWeight(500.0))
                .cursor(CursorStyle::PointingHand)
                .motion_press(|s| s.opacity(0.86));
            chip = if fastest {
                chip.bg(theme.accent_soft).text_color(theme.accent_text)
            } else {
                chip.bg(theme.fill)
                    .text_color(theme.label_2)
                    .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
            };
            chip = chip
                .child(div().size(theme.s(6.0)).rounded_full().bg(dot_color))
                .child(div().truncate().child(scored.result.source_name.clone()));
            if fastest {
                chip = chip.child(
                    div()
                        .text_size(theme.caption())
                        .font_weight(FontWeight(600.0))
                        .child("最快"),
                );
            }
            if let Some(ms) = scored.speed_ms {
                chip = chip.child(
                    div()
                        .text_size(theme.caption())
                        .opacity(0.7)
                        .child(format_speed_ms(ms)),
                );
            }
            chip = chip.on_click(move |_, _, app| {
                let title = title.clone();
                let cover = cover.clone();
                let group = group_play.clone();
                let scored = scored_play.clone();
                let _ = entity.update(app, |this, cx| {
                    this.play_source_group(&title, &cover, &group, Some(&scored), cx);
                });
            });
            chips = chips.child(chip);
        }

        let card = div()
            .relative()
            .flex()
            .flex_col()
            .p(theme.s(12.0))
            .rounded(theme.s(10.0))
            .border_1()
            .border_color(theme.sep)
            .bg({
                let mut c = theme.fill;
                c.a *= 0.45;
                c
            })
            .child(header)
            .child(chips);
        crate::ui::rise_in(
            SharedString::from(format!("source-group-card-{}", group.id)),
            card,
            220,
            6.0,
        )
        .into_any_element()
    }
}

pub fn signal_color(theme: &crate::theme::Theme, ms: Option<u64>) -> gpui::Hsla {
    match ms {
        None => theme.label_4,
        Some(0) => theme.label_4,
        Some(ms) if ms < 800 => theme.good,
        Some(ms) if ms < 2000 => theme.good,
        Some(ms) if ms < 4000 => theme.warn,
        Some(_) => theme.bad,
    }
}

pub fn format_speed_ms(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.1}s", ms as f64 / 1000.0)
    }
}

fn other_count_label(count: usize) -> String {
    count.to_string()
}
