//! 下载配置面板: 选择线路、勾选集数、估算大小并加入离线下载队列。

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px,
};

use crate::api::{self, Episode, SearchGroup, SearchResult};
use crate::app::{DownloadPickerSource, DownloadPickerState, NeoApp};
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionPressExt, MotionStateExt};

fn alpha(color: gpui::Hsla, factor: f32) -> gpui::Hsla {
    let mut color = color;
    color.a *= factor;
    color
}

fn resolve_custom_url(code: &str, custom_apis: &[api::ApiSite]) -> Option<String> {
    code.strip_prefix("custom_")
        .and_then(|n| n.parse::<usize>().ok())
        .and_then(|i| custom_apis.get(i))
        .map(|site| site.api.clone())
}

pub async fn resolve_episodes_for(
    id: &str,
    source_code: &str,
    custom_apis: &[api::ApiSite],
) -> Result<Vec<Episode>, String> {
    let custom = resolve_custom_url(source_code, custom_apis);
    let (code, custom_ref) = if custom.is_some() {
        ("custom", custom.as_deref())
    } else {
        (source_code, None)
    };
    let detail = api::get_video_detail(id, code, custom_ref)
        .await
        .ok_or_else(|| "无法读取这条线路的详情".to_owned())?;
    let video = detail
        .list
        .first()
        .ok_or_else(|| "这条线路没有可下载的内容".to_owned())?;
    let fallback = if video.vod_name.is_empty() {
        "正片".to_owned()
    } else {
        video.vod_name.clone()
    };
    let episodes: Vec<Episode> = api::parse_play_url(&video.vod_play_url)
        .into_iter()
        .map(|mut ep| {
            if ep.episode.trim().is_empty() {
                ep.episode = fallback.clone();
            }
            ep.url = ep
                .url
                .split("$$$")
                .next()
                .unwrap_or("")
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .to_owned();
            ep
        })
        .filter(|ep| ep.url.to_ascii_lowercase().contains("m3u8"))
        .collect();
    if episodes.is_empty() {
        Err("这条线路没有可直接下载的播放列表".to_owned())
    } else {
        Ok(episodes)
    }
}

impl NeoApp {
    pub fn open_download_picker_for_title(
        &mut self,
        title: String,
        cover: String,
        cx: &mut Context<Self>,
    ) {
        self.download_picker = DownloadPickerState {
            open: true,
            title: title.clone(),
            cover: cover.clone(),
            loading: true,
            loading_text: "正在搜索可下载片源…".to_owned(),
            generation: self.download_picker.generation + 1,
            ..Default::default()
        };
        let generation = self.download_picker.generation;
        let selected = self.settings.selected_apis();
        let custom = self.settings.custom_apis.clone();
        let yellow = self.settings.yellow_filter_enabled;
        let commentary = self.settings.commentary_filter_enabled;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let results = api::search(&title, &selected, &custom, yellow, commentary).await;
            let mut sources: Vec<DownloadPickerSource> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for result in results {
                let key = format!("{}:{}", result.source_code, result.vod_id);
                if !seen.insert(key) {
                    continue;
                }
                if sources.len() >= 12 {
                    break;
                }
                let detail = if !result.vod_remarks.trim().is_empty() {
                    result.vod_remarks.clone()
                } else {
                    result.vod_year.clone()
                };
                sources.push(DownloadPickerSource {
                    id: format!("{}:{}", result.source_code, result.vod_id),
                    label: if result.source_name.is_empty() {
                        result.source_code.clone()
                    } else {
                        result.source_name.clone()
                    },
                    detail,
                    result,
                    episodes: None,
                });
            }
            if sources.is_empty() {
                let _ = entity.update(cx, |app, cx| {
                    if app.download_picker.generation != generation {
                        return;
                    }
                    app.download_picker.loading = false;
                    app.download_picker.error = "没有找到可下载的片源".to_owned();
                    cx.notify();
                });
                return;
            }
            let custom_for_async = custom.clone();
            let _ = entity.update(cx, |app, cx| {
                if app.download_picker.generation != generation || !app.download_picker.open {
                    return;
                }
                app.download_picker.sources = sources.clone();
                app.download_picker.loading_text = "正在解析线路集数…".to_owned();
                cx.notify();
            });
            for (index, source) in sources.iter().take(6).enumerate() {
                let resolved = resolve_episodes_for(
                    &source.result.vod_id,
                    &source.result.source_code,
                    &custom_for_async,
                )
                .await;
                let resolved_for_update = resolved.clone();
                let resolved_ok = resolved.is_ok();
                let _ = entity.update(cx, |app, cx| {
                    if app.download_picker.generation != generation || !app.download_picker.open {
                        return;
                    }
                    if let Some(entry) = app.download_picker.sources.get_mut(index) {
                        entry.episodes = Some(match &resolved_for_update {
                            Ok(eps) => eps.clone(),
                            Err(_) => Vec::new(),
                        });
                    }
                    if let Ok(eps) = resolved_for_update {
                        if app.download_picker.episodes.is_empty() {
                            app.download_picker.selected_source =
                                app.download_picker.sources[index].id.clone();
                            app.download_picker.episodes = eps;
                            app.download_picker.loading = false;
                            app.picker_reset_selection();
                            app.picker_estimate_size(generation, cx);
                        }
                    }
                    cx.notify();
                });
                if resolved_ok {
                    if let Some(app) = entity.upgrade() {
                        let done =
                            app.read_with(cx, |app, _| !app.download_picker.episodes.is_empty());
                        if done {
                            break;
                        }
                    }
                }
            }
            let _ = entity.update(cx, |app, cx| {
                if app.download_picker.generation != generation || !app.download_picker.open {
                    return;
                }
                app.download_picker.loading = false;
                if app.download_picker.episodes.is_empty() && app.download_picker.error.is_empty() {
                    app.download_picker.error = "前几条线路均未提供可下载的播放列表".to_owned();
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn open_download_picker_for_group(
        &mut self,
        title: String,
        cover: String,
        group: SearchGroup,
        cx: &mut Context<Self>,
    ) {
        let sources: Vec<DownloadPickerSource> = group
            .sources
            .iter()
            .map(|scored| DownloadPickerSource {
                id: format!("{}:{}", scored.result.source_code, scored.result.vod_id),
                label: if scored.result.source_name.is_empty() {
                    scored.result.source_code.clone()
                } else {
                    scored.result.source_name.clone()
                },
                detail: if !scored.result.vod_remarks.trim().is_empty() {
                    scored.result.vod_remarks.clone()
                } else {
                    scored
                        .speed_ms
                        .map(super::source::format_speed_ms)
                        .unwrap_or_default()
                },
                result: scored.result.clone(),
                episodes: None,
            })
            .collect();
        let cover = if cover.is_empty() {
            group.cover.clone().unwrap_or_default()
        } else {
            cover
        };
        let first_remarks = group
            .sources
            .first()
            .map(|s| s.result.vod_remarks.clone())
            .unwrap_or_default();
        let summary = [group.year.clone().unwrap_or_default(), first_remarks]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        self.download_picker = DownloadPickerState {
            open: true,
            title: title.clone(),
            cover,
            summary,
            sources: sources.clone(),
            selected_source: sources.first().map(|s| s.id.clone()).unwrap_or_default(),
            loading: true,
            loading_text: "正在解析可下载的线路…".to_owned(),
            generation: self.download_picker.generation + 1,
            ..Default::default()
        };
        let generation = self.download_picker.generation;
        let custom = self.settings.custom_apis.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let mut first_error: Option<String> = None;
            for source in &sources {
                let source_id = source.id.clone();
                let result = resolve_episodes_for(
                    &source.result.vod_id,
                    &source.result.source_code,
                    &custom,
                )
                .await;
                match result {
                    Ok(eps) => {
                        let _ = entity.update(cx, |app, cx| {
                            if app.download_picker.generation != generation
                                || !app.download_picker.open
                            {
                                return;
                            }
                            if let Some(entry) = app
                                .download_picker
                                .sources
                                .iter_mut()
                                .find(|entry| entry.id == source_id)
                            {
                                entry.episodes = Some(eps.clone());
                            }
                            app.download_picker.selected_source = source_id.clone();
                            app.download_picker.episodes = eps;
                            app.download_picker.loading = false;
                            app.download_picker.error.clear();
                            app.picker_reset_selection();
                            app.picker_estimate_size(generation, cx);
                            cx.notify();
                        });
                        return;
                    }
                    Err(err) => {
                        if first_error.is_none() {
                            first_error = Some(err);
                        }
                        let _ = entity.update(cx, |app, _cx| {
                            if app.download_picker.generation != generation
                                || !app.download_picker.open
                            {
                                return;
                            }
                            if let Some(entry) = app
                                .download_picker
                                .sources
                                .iter_mut()
                                .find(|entry| entry.id == source_id)
                            {
                                entry.episodes = Some(Vec::new());
                            }
                        });
                    }
                }
            }
            let _ = entity.update(cx, |app, cx| {
                if app.download_picker.generation != generation || !app.download_picker.open {
                    return;
                }
                app.download_picker.loading = false;
                app.download_picker.selected_source = app
                    .download_picker
                    .sources
                    .first()
                    .map(|s| s.id.clone())
                    .unwrap_or_default();
                app.download_picker.error = first_error
                    .unwrap_or_else(|| "这组线路暂时没有可直接下载的播放列表".to_owned());
                app.picker_reset_selection();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn picker_reset_selection(&mut self) {
        let len = self.download_picker.episodes.len();
        self.download_picker.existing = vec![false; len];
        let mut existing = vec![false; len];
        for (index, ep) in self.download_picker.episodes.iter().enumerate() {
            let source_code = self
                .download_picker
                .sources
                .iter()
                .find(|s| s.id == self.download_picker.selected_source)
                .map(|s| s.result.source_code.as_str())
                .unwrap_or("");
            existing[index] = self.library.downloads.iter().any(|d| {
                d.title == self.download_picker.title
                    && d.source.as_deref() == Some(source_code)
                    && d.episode.as_deref() == Some(ep.episode.as_str())
            });
        }
        self.download_picker.existing = existing.clone();
        let mut chosen = vec![false; len];
        let available = existing.iter().filter(|e| !**e).count();
        if len == 1 && available == 1 {
            chosen[0] = true;
        }
        self.download_picker.chosen = chosen;
    }

    pub fn picker_estimate_size(&mut self, generation: u64, cx: &mut Context<Self>) {
        let Some(first) = self.download_picker.episodes.first().cloned() else {
            self.download_picker.estimated_episode_bytes = None;
            self.download_picker.estimating_size = false;
            return;
        };
        let expected_source = self.download_picker.selected_source.clone();
        let expected_url = first.url.clone();
        self.download_picker.estimated_episode_bytes = None;
        self.download_picker.estimating_size = true;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let size = api::estimate_hls_size(&expected_url).await;
            let _ = entity.update(cx, |app, cx| {
                if app.download_picker.generation != generation
                    || !app.download_picker.open
                    || app.download_picker.selected_source != expected_source
                    || app
                        .download_picker
                        .episodes
                        .first()
                        .map(|ep| ep.url.as_str())
                        != Some(expected_url.as_str())
                {
                    return;
                }
                app.download_picker.estimated_episode_bytes = size;
                app.download_picker.estimating_size = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn picker_select_source(&mut self, id: String, cx: &mut Context<Self>) {
        if self.download_picker.busy || self.download_picker.selected_source == id {
            return;
        }
        let Some(index) = self.download_picker.sources.iter().position(|s| s.id == id) else {
            return;
        };
        let id_for_task = id.clone();
        self.download_picker.selected_source = id.clone();
        self.download_picker.error.clear();
        if let Some(cached) = self.download_picker.sources[index].episodes.clone() {
            if cached.is_empty() {
                self.download_picker.episodes.clear();
                self.download_picker.error = "这条线路没有可直接下载的播放列表".to_owned();
                self.download_picker.loading = false;
                self.download_picker.estimated_episode_bytes = None;
                self.download_picker.estimating_size = false;
                cx.notify();
                return;
            }
            self.download_picker.episodes = cached;
            self.download_picker.loading = false;
            self.picker_reset_selection();
            let generation = self.download_picker.generation;
            self.picker_estimate_size(generation, cx);
            cx.notify();
            return;
        }
        let source = self.download_picker.sources[index].result.clone();
        let label = self.download_picker.sources[index].label.clone();
        self.download_picker.loading = true;
        self.download_picker.episodes.clear();
        self.download_picker.loading_text = format!("正在解析「{label}」…");
        let generation = self.download_picker.generation;
        let custom = self.settings.custom_apis.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let result = resolve_episodes_for(&source.vod_id, &source.source_code, &custom).await;
            let id = id_for_task;
            let _ = entity.update(cx, move |app, cx| {
                if app.download_picker.generation != generation
                    || app.download_picker.selected_source != id
                {
                    return;
                }
                app.download_picker.loading = false;
                match result {
                    Ok(eps) => {
                        if let Some(entry) =
                            app.download_picker.sources.iter_mut().find(|s| s.id == id)
                        {
                            entry.episodes = Some(eps.clone());
                        }
                        app.download_picker.episodes = eps;
                        app.picker_reset_selection();
                        app.picker_estimate_size(generation, cx);
                    }
                    Err(err) => {
                        if let Some(entry) =
                            app.download_picker.sources.iter_mut().find(|s| s.id == id)
                        {
                            entry.episodes = Some(Vec::new());
                        }
                        app.download_picker.episodes.clear();
                        app.download_picker.error = err;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn picker_confirm(&mut self, cx: &mut Context<Self>) {
        if self.download_picker.busy || self.download_picker.loading {
            return;
        }
        let selected_indices: Vec<usize> = self
            .download_picker
            .chosen
            .iter()
            .enumerate()
            .filter(|(index, chosen)| {
                **chosen
                    && !self
                        .download_picker
                        .existing
                        .get(*index)
                        .copied()
                        .unwrap_or(false)
            })
            .map(|(index, _)| index)
            .collect();
        if selected_indices.is_empty() {
            return;
        }
        let title = self.download_picker.title.clone();
        let cover = self.download_picker.cover.clone();
        let source_code = self
            .download_picker
            .sources
            .iter()
            .find(|s| s.id == self.download_picker.selected_source)
            .map(|s| s.result.source_code.clone())
            .unwrap_or_default();
        let episodes = self.download_picker.episodes.clone();
        let headers = self.download_picker.source_headers.clone();
        let mut requests: Vec<api::DownloadRequest> = Vec::new();
        let mut failed = 0usize;
        for index in selected_indices {
            let Some(ep) = episodes.get(index) else {
                failed += 1;
                continue;
            };
            if !ep.url.to_ascii_lowercase().contains("m3u8") {
                failed += 1;
                continue;
            }
            requests.push(api::DownloadRequest {
                url: ep.url.clone(),
                title: title.clone(),
                source: if source_code.is_empty() {
                    None
                } else {
                    Some(source_code.clone())
                },
                cover: if cover.is_empty() {
                    None
                } else {
                    Some(cover.clone())
                },
                episode: if ep.episode.is_empty() {
                    None
                } else {
                    Some(ep.episode.clone())
                },
                headers: headers
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            });
        }
        let generation = self.download_picker.generation;
        let entity = cx.entity().downgrade();
        self.download_picker.busy = true;
        cx.notify();
        cx.spawn(async move |_this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(40))
                .await;
            let queued = requests.len();
            for request in requests {
                let _ = api::start_download(request);
            }
            let _ = entity.update(cx, |app, cx| {
                if app.download_picker.generation != generation {
                    return;
                }
                app.download_picker.busy = false;
                if queued == 0 {
                    app.toast_error(
                        "无法开始下载",
                        Some("这些集没有可下载的播放列表。".to_owned()),
                        cx,
                    );
                } else {
                    let description = if failed > 0 {
                        Some(format!("{title} · {failed} 集无法下载"))
                    } else {
                        Some(format!("{title} · {queued} 集"))
                    };
                    let toast_title = if queued > 1 {
                        format!("已加入 {queued} 集下载")
                    } else {
                        "已加入下载".to_owned()
                    };
                    app.toast(
                        crate::state::ToastKind::Success,
                        toast_title,
                        description,
                        cx,
                    );
                }
                app.close_download_picker(cx);
                if queued > 0 {
                    app.refresh_downloads(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn render_download_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let state = &self.download_picker;
        let title = state.title.clone();
        let cover = state.cover.clone();
        let summary = state.summary.clone();
        let sources = state.sources.clone();
        let selected_source = state.selected_source.clone();
        let loading = state.loading;
        let loading_text = state.loading_text.clone();
        let error = state.error.clone();
        let episodes = state.episodes.clone();
        let chosen = state.chosen.clone();
        let existing = state.existing.clone();
        let busy = state.busy;
        let estimated = state.estimated_episode_bytes;
        let estimating = state.estimating_size;

        let cover_el = if cover.is_empty() {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(44.0))
                .rounded(theme.s(12.0))
                .border_1()
                .border_color(alpha(theme.sep, 0.7))
                .bg(theme.fill)
                .text_color(theme.label_2)
                .child(Icon::Film.el(20.0 * theme.scale, theme.label_2, false))
                .into_any_element()
        } else {
            let mut holder = div()
                .h(theme.s(56.0))
                .w(theme.s(40.0))
                .rounded(theme.s(8.0))
                .border_1()
                .border_color(alpha(theme.sep, 0.7))
                .bg(theme.fill);
            let referer = if cover.contains("douban") {
                Some("https://movie.douban.com/")
            } else {
                None
            };
            let image = self.image_element_rounded(&cover, referer, Some(theme.s(8.0)), cx);
            holder = holder.child(image);
            holder.into_any_element()
        };

        let active = sources
            .iter()
            .find(|s| s.id == selected_source)
            .or_else(|| sources.first())
            .cloned();
        let available = episodes
            .iter()
            .enumerate()
            .filter(|(i, _)| !existing.get(*i).copied().unwrap_or(false))
            .count();
        let count = chosen.iter().filter(|c| **c).count();
        let all_chosen = available > 0 && count == available;
        let button_label = if count == 0 {
            "开始下载".to_owned()
        } else if count == 1 && episodes.len() == 1 {
            "开始下载".to_owned()
        } else {
            format!("下载 {count} 集")
        };
        let footer_hint = if busy {
            "正在加入下载…".to_owned()
        } else if loading {
            loading_text.clone()
        } else if count == 0 {
            if !episodes.is_empty() && available == 0 {
                "所有集数均已在下载列表中".to_owned()
            } else if let Some(bytes) = estimated.filter(|b| *b > 0) {
                format!("单集预计 {}", api::format_estimated_size(bytes))
            } else {
                "选择要下载的集数".to_owned()
            }
        } else {
            let size_part = match (estimated.filter(|b| *b > 0), estimating) {
                (Some(bytes), _) => format!(
                    " · 预计 {}",
                    api::format_estimated_size(bytes * count as u64)
                ),
                (None, true) => " · 正在估算大小…".to_owned(),
                (None, false) => String::new(),
            };
            let source_part = if size_part.is_empty() {
                active
                    .as_ref()
                    .map(|s| format!(" · {}", s.label))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            format!("已选 {count} 集{size_part}{source_part}")
        };

        let mut dialog = div()
            .relative()
            .flex()
            .flex_col()
            .w(px(
                (self.width - f32::from(theme.s(24.0))).clamp(320.0, 544.0)
            ))
            .max_h(px(
                (self.height - f32::from(theme.s(24.0))).clamp(320.0, 704.0)
            ))
            .rounded(theme.s(22.0))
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

        // Header.
        let mut header = div()
            .flex()
            .items_start()
            .gap(theme.s(14.0))
            .px(theme.s(16.0))
            .py(theme.s(14.0))
            .border_b_1()
            .border_color(theme.sep)
            .child(cover_el)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.s(8.0))
                            .child(
                                div()
                                    .px(theme.s(8.0))
                                    .py(theme.s(2.0))
                                    .rounded_full()
                                    .bg(theme.accent_soft)
                                    .text_size(theme.s(10.5))
                                    .font_weight(FontWeight(600.0))
                                    .text_color(theme.accent_text)
                                    .child("下载配置"),
                            )
                            .children(active.as_ref().map(|s| {
                                div()
                                    .truncate()
                                    .text_size(theme.s(11.5))
                                    .text_color(theme.label_3)
                                    .child(s.label.clone())
                            })),
                    )
                    .child(
                        div()
                            .mt(theme.s(4.0))
                            .truncate()
                            .text_size(theme.s(16.0))
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label)
                            .child(title.clone()),
                    )
                    .children((!summary.is_empty()).then(|| {
                        div()
                            .mt(theme.s(2.0))
                            .truncate()
                            .text_size(theme.caption())
                            .text_color(theme.label_3)
                            .child(summary.clone())
                    })),
            );
        {
            let entity = cx.entity().downgrade();
            header = header.child(
                div()
                    .id("download-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(32.0))
                    .rounded_full()
                    .bg(theme.fill)
                    .text_color(theme.label_2)
                    .cursor(CursorStyle::PointingHand)
                    .motion_press(|s| s.opacity(0.86))
                    .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.close_download_picker(cx);
                        });
                    })
                    .child(Icon::Close.el(16.0 * theme.scale, theme.label_2, false)),
            );
        }
        dialog = dialog.child(header);

        // Body.
        let mut body = div()
            .id("download-body")
            .flex()
            .flex_col()
            .gap(theme.s(16.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(theme.s(16.0))
            .py(theme.s(14.0));

        if !sources.is_empty() {
            let mut section = div().flex().flex_col().gap(theme.s(8.0));
            let mut heading = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.s(8.0));
            let mut left = div()
                .flex()
                .items_center()
                .gap(theme.s(6.0))
                .text_size(theme.s(12.0))
                .font_weight(FontWeight(500.0))
                .text_color(theme.label_2);
            left = left
                .child(Icon::Drive.el(13.0 * theme.scale, theme.label_2, false))
                .child("下载线路");
            if sources.len() > 1 {
                left = left.child(
                    div()
                        .text_size(theme.s(11.0))
                        .text_color(theme.label_3)
                        .child(format!("({})", sources.len())),
                );
            }
            heading = heading.child(left);
            if sources.len() > 1 {
                heading = heading.child(
                    div()
                        .text_size(theme.s(11.0))
                        .text_color(theme.label_3)
                        .child("切换线路以对比片源和集数"),
                );
            }
            section = section.child(heading);
            let mut chips = div().flex().flex_wrap().gap(theme.s(6.0));
            for source in &sources {
                let is_active =
                    source.id == active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
                let entity = cx.entity().downgrade();
                let id = source.id.clone();
                let label = source.label.clone();
                let mut chip = div()
                    .id(SharedString::from(format!("dl-source-{}", source.id)))
                    .flex()
                    .items_center()
                    .gap(theme.s(6.0))
                    .h(theme.s(32.0))
                    .px(theme.s(12.0))
                    .rounded_full()
                    .border_1()
                    .text_size(theme.s(12.0))
                    .font_weight(FontWeight(500.0))
                    .cursor(CursorStyle::PointingHand)
                    .motion_press(|s| s.opacity(0.86));
                chip = if is_active {
                    chip.border_color(alpha(theme.accent, 0.45))
                        .bg(theme.accent_soft)
                        .text_color(theme.accent_text)
                } else {
                    chip.border_color(alpha(theme.sep, 0.7))
                        .bg(alpha(theme.fill, 0.7))
                        .text_color(theme.label_2)
                        .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
                };
                chip = chip
                    .child(div().max_w(theme.s(192.0)).truncate().child(label))
                    .children((!source.detail.is_empty()).then(|| {
                        div()
                            .text_size(theme.s(10.5))
                            .opacity(0.75)
                            .child(source.detail.clone())
                    }))
                    .on_click(move |_, _, app| {
                        let id = id.clone();
                        let _ = entity.update(app, |this, cx| this.picker_select_source(id, cx));
                    });
                chips = chips.child(chip);
            }
            section = section.child(chips);
            body = body.child(section);
        }

        let mut episodes_section = div().flex().flex_col().gap(theme.s(8.0));
        let mut heading = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.s(8.0));
        heading = heading.child(
            div()
                .flex()
                .items_center()
                .gap(theme.s(4.0))
                .text_size(theme.s(12.0))
                .font_weight(FontWeight(500.0))
                .text_color(theme.label_2)
                .child("选择集数")
                .children((!loading && !episodes.is_empty()).then(|| {
                    let mut label = format!("(共 {} 集", episodes.len());
                    if available < episodes.len() {
                        label.push_str(&format!("，{} 集已在列表", episodes.len() - available));
                    }
                    label.push(')');
                    div()
                        .text_size(theme.s(11.0))
                        .text_color(theme.label_3)
                        .child(label)
                })),
        );
        if !loading && available > 1 {
            let entity = cx.entity().downgrade();
            let entity_clear = cx.entity().downgrade();
            let mut controls = div().flex().items_center().gap(theme.s(4.0));
            if count > 0 && !all_chosen {
                controls = controls.child(
                    div()
                        .id("dl-clear")
                        .flex()
                        .items_center()
                        .h(theme.s(28.0))
                        .px(theme.s(10.0))
                        .rounded_full()
                        .text_size(theme.s(11.5))
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label_3)
                        .cursor(CursorStyle::PointingHand)
                        .motion_press(|s| s.opacity(0.86))
                        .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let _ = entity_clear.update(app, |this, cx| {
                                for c in this.download_picker.chosen.iter_mut() {
                                    *c = false;
                                }
                                cx.notify();
                            });
                        })
                        .child("清空"),
                );
            }
            controls = controls.child(
                div()
                    .id("dl-toggle-all")
                    .flex()
                    .items_center()
                    .h(theme.s(28.0))
                    .px(theme.s(10.0))
                    .rounded_full()
                    .bg(alpha(theme.fill, 0.8))
                    .text_size(theme.s(11.5))
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_2)
                    .cursor(CursorStyle::PointingHand)
                    .motion_press(|s| s.opacity(0.86))
                    .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            let all = {
                                let n_available = this
                                    .download_picker
                                    .chosen
                                    .iter()
                                    .enumerate()
                                    .filter(|(i, _)| {
                                        !this
                                            .download_picker
                                            .existing
                                            .get(*i)
                                            .copied()
                                            .unwrap_or(false)
                                    })
                                    .count();
                                let n_chosen =
                                    this.download_picker.chosen.iter().filter(|c| **c).count();
                                n_available > 0 && n_chosen == n_available
                            };
                            for (i, c) in this.download_picker.chosen.iter_mut().enumerate() {
                                let is_existing = this
                                    .download_picker
                                    .existing
                                    .get(i)
                                    .copied()
                                    .unwrap_or(false);
                                *c = !is_existing && !all;
                            }
                            cx.notify();
                        });
                    })
                    .child(if all_chosen {
                        "取消全选".to_owned()
                    } else {
                        format!("全选 {available} 集")
                    }),
            );
            heading = heading.child(controls);
        }
        episodes_section = episodes_section.child(heading);

        if loading {
            episodes_section = episodes_section.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(10.0))
                    .px(theme.s(16.0))
                    .py(theme.s(40.0))
                    .rounded(theme.s(14.0))
                    .border_1()
                    .border_color(alpha(theme.sep, 0.6))
                    .bg(alpha(theme.fill, 0.4))
                    .child(crate::ui::spinner(&theme, 20.0 * theme.scale))
                    .child(
                        div()
                            .text_size(theme.s(12.5))
                            .text_color(theme.label_2)
                            .child(loading_text.clone()),
                    ),
            );
        } else if !error.is_empty() {
            episodes_section = episodes_section.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(8.0))
                    .px(theme.s(16.0))
                    .py(theme.s(32.0))
                    .rounded(theme.s(14.0))
                    .border_1()
                    .border_color(alpha(theme.sep, 0.6))
                    .bg(alpha(theme.fill, 0.4))
                    .child(Icon::Alert.el(22.0 * theme.scale, theme.warn, true))
                    .child(
                        div()
                            .text_size(theme.s(13.0))
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label)
                            .child(error.clone()),
                    )
                    .children((sources.len() > 1).then(|| {
                        div()
                            .text_size(theme.footnote())
                            .text_color(theme.label_3)
                            .child("可以在上方切换其他线路重试")
                    })),
            );
        } else if episodes.is_empty() {
            episodes_section = episodes_section.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(6.0))
                    .px(theme.s(16.0))
                    .py(theme.s(32.0))
                    .rounded(theme.s(14.0))
                    .border_1()
                    .border_color(alpha(theme.sep, 0.6))
                    .bg(alpha(theme.fill, 0.4))
                    .child(
                        div()
                            .text_size(theme.s(13.0))
                            .text_color(theme.label_2)
                            .child("这条线路没有可直接下载的播放列表"),
                    )
                    .children((sources.len() > 1).then(|| {
                        div()
                            .text_size(theme.footnote())
                            .text_color(theme.label_3)
                            .child("请尝试在上方切换到其他线路")
                    })),
            );
        } else {
            let columns: usize = if self.width >= 640.0 { 3 } else { 2 };
            let gap = 6.0 * theme.scale;
            let dialog_w = (self.width - 24.0 * theme.scale).clamp(320.0, 544.0);
            let inner_w = (dialog_w - 32.0 * theme.scale).max(120.0);
            let cell_w =
                ((inner_w - gap * (columns.saturating_sub(1) as f32)) / columns as f32).max(48.0);
            let mut grid = div().flex().flex_wrap().gap(px(gap));
            for (index, episode) in episodes.iter().enumerate() {
                let is_existing = existing.get(index).copied().unwrap_or(false);
                let is_chosen = chosen.get(index).copied().unwrap_or(false);
                let entity = cx.entity().downgrade();
                let cell = div()
                    .id(SharedString::from(format!("dl-episode-{index}")))
                    .flex()
                    .items_center()
                    .gap(theme.s(8.0))
                    .h(theme.s(44.0))
                    .w(px(cell_w))
                    .px(theme.s(10.0))
                    .rounded(theme.s(11.0))
                    .border_1()
                    .border_color(if is_existing {
                        alpha(theme.sep, 0.4)
                    } else {
                        alpha(theme.sep, 0.65)
                    })
                    .bg(if is_existing {
                        alpha(theme.fill, 0.35)
                    } else {
                        alpha(theme.fill, 0.55)
                    })
                    .text_size(theme.s(12.5))
                    .font_weight(FontWeight(500.0))
                    .text_color(if is_existing {
                        theme.label_3
                    } else {
                        theme.label
                    })
                    .cursor(if is_existing || busy {
                        CursorStyle::Arrow
                    } else {
                        CursorStyle::PointingHand
                    })
                    .motion_state_with_id(
                        SharedString::from(format!("dl-episode-chosen-{index}")),
                        is_chosen && !is_existing,
                        move |s| {
                            s.border_color(alpha(theme.accent, 0.5))
                                .bg(alpha(theme.accent_soft, 0.85))
                        },
                    )
                    .motion_hover_with_id(
                        SharedString::from(format!("dl-episode-hover-{index}")),
                        move |s| {
                            if is_existing || is_chosen {
                                s
                            } else {
                                s.bg(theme.fill_2)
                            }
                        },
                    )
                    .motion_press_with_id(
                        SharedString::from(format!("dl-episode-press-{index}")),
                        move |s| if is_existing { s } else { s.opacity(0.86) },
                    );
                let box_el = if is_existing || is_chosen {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.s(18.0))
                        .rounded(theme.s(6.0))
                        .bg(if is_existing {
                            theme.fill_3
                        } else {
                            theme.accent
                        })
                        .child(Icon::Check.el(
                            11.0 * theme.scale,
                            if is_existing {
                                theme.label_3
                            } else {
                                theme.accent_label
                            },
                            false,
                        ))
                } else {
                    div()
                        .size(theme.s(18.0))
                        .rounded(theme.s(6.0))
                        .border_1()
                        .border_color(theme.sep_strong)
                };
                let cell = cell
                    .child(box_el)
                    .child(div().flex_1().truncate().child(episode.episode.clone()))
                    .children(is_existing.then(|| {
                        div()
                            .text_size(theme.s(10.0))
                            .text_color(theme.label_3)
                            .child("已有")
                    }))
                    .on_click(move |_, _, app| {
                        if is_existing || busy {
                            return;
                        }
                        let _ = entity.update(app, |this, cx| {
                            if let Some(slot) = this.download_picker.chosen.get_mut(index) {
                                *slot = !*slot;
                            }
                            cx.notify();
                        });
                    });
                grid = grid.child(cell);
            }
            episodes_section = episodes_section.child(grid);
        }
        body = body.child(episodes_section);
        dialog = dialog.child(body);

        // Footer.
        let confirm_entity = cx.entity().downgrade();
        let can_confirm = !busy && !loading && count > 0;
        let mut footer = div()
            .flex()
            .items_center()
            .gap(theme.s(12.0))
            .px(theme.s(16.0))
            .py(theme.s(12.0))
            .border_t_1()
            .border_color(alpha(theme.sep, 0.6))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(theme.s(12.0))
                    .text_color(theme.label_2)
                    .child(footer_hint),
            );
        let confirm_btn = div()
            .id("dl-confirm")
            .flex()
            .items_center()
            .gap(theme.s(6.0))
            .h(theme.s(36.0))
            .px(theme.s(16.0))
            .rounded_full()
            .bg(theme.accent)
            .text_size(theme.s(12.5))
            .font_weight(FontWeight(600.0))
            .text_color(theme.accent_label)
            .opacity(if can_confirm { 1.0 } else { 0.42 })
            .cursor(if can_confirm {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .motion_press_with_id("dl-confirm-press", move |s| {
                if can_confirm { s.opacity(0.86) } else { s }
            })
            .motion_hover_with_id("dl-confirm-hover", move |s| {
                if can_confirm { s.opacity(0.93) } else { s }
            })
            .on_click(move |_, _, app| {
                if !can_confirm {
                    return;
                }
                let _ = confirm_entity.update(app, |this, cx| this.picker_confirm(cx));
            })
            .child(if busy {
                crate::ui::spinner(&theme, 14.0 * theme.scale).into_any_element()
            } else {
                Icon::Download
                    .el(14.0 * theme.scale, theme.accent_label, false)
                    .into_any_element()
            })
            .child(if busy {
                "处理中…".to_owned()
            } else {
                button_label
            });
        footer = footer.child(confirm_btn);
        dialog = dialog.child(footer);

        let closing = self.download_picker.closing;
        let backdrop = div()
            .id("download-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.5))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.download_picker.busy {
                    return;
                }
                this.close_download_picker(cx);
            }));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("download-backdrop-exit", backdrop)
                .into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("download-backdrop-enter", backdrop)
                .into_any_element()
        };
        let dialog = if closing {
            crate::ui::effects::sheet_exit("download-sheet-exit", dialog).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("download-sheet-enter", dialog).into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(backdrop)
            .child(dialog)
            .into_any_element()
    }
    pub fn open_download_picker_for_player(&mut self, cx: &mut Context<Self>) {
        let title = self.player.title.clone();
        let cover = self.player.cover.clone();
        let source_code = self.player.source.clone();
        let source_label = self
            .player
            .available_sources
            .get(self.player.current_source_index)
            .map(|s| s.source_name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| source_code.clone());
        let episodes: Vec<Episode> = self
            .player
            .episodes
            .iter()
            .map(|ep| Episode {
                episode: if ep.episode.trim().is_empty() {
                    "正片".to_owned()
                } else {
                    ep.episode.clone()
                },
                url: ep
                    .url
                    .split("$$$")
                    .next()
                    .unwrap_or("")
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
            })
            .filter(|ep| ep.url.to_ascii_lowercase().contains("m3u8"))
            .collect();
        if episodes.is_empty() {
            self.toast_error(
                "无法开始下载",
                Some("这些集没有可以直接下载的播放列表。".to_owned()),
                cx,
            );
            return;
        }
        let id = format!("{}:{}", source_code, self.player.id);
        let source = DownloadPickerSource {
            id: id.clone(),
            label: source_label,
            detail: String::new(),
            result: SearchResult {
                vod_id: self.player.id.clone(),
                vod_name: title.clone(),
                vod_pic: cover.clone(),
                source_name: self
                    .player
                    .available_sources
                    .get(self.player.current_source_index)
                    .map(|s| s.source_name.clone())
                    .unwrap_or_default(),
                source_code,
                ..Default::default()
            },
            episodes: Some(episodes.clone()),
        };
        let generation = self.download_picker.generation + 1;
        let headers = self.player.source_headers.clone();
        self.download_picker = DownloadPickerState {
            open: true,
            title,
            cover,
            summary: self.player.episode_label.clone(),
            sources: vec![source],
            selected_source: id,
            loading: false,
            error: String::new(),
            episodes,
            generation,
            source_headers: headers,
            ..Default::default()
        };
        self.picker_reset_selection();
        self.picker_estimate_size(generation, cx);
        cx.notify();
    }
}
