//! 播放器：libmpv 软渲染画面、暂停幕布、紧凑控制条、播放设置与下载入口。

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, FontWeight, IntoElement, ObjectFit, ParentElement,
    Pixels, SharedString, StatefulInteractiveElement, Styled, StyledImage, canvas, div, img,
    prelude::*, px, relative,
};

use crate::api::{self, SearchGroup};
use crate::app::{AvailableSource, NeoApp, PlayerState, Route};
use crate::player::MpvPlayer;
use crate::state;
use crate::ui::SegmentedOption;
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionStateExt};

fn clean_url(url: &str) -> String {
    url.split("$$$")
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .to_owned()
}

fn custom_url_for(code: &str, custom_apis: &[api::ApiSite]) -> Option<String> {
    code.strip_prefix("custom_")
        .and_then(|n| n.parse::<usize>().ok())
        .and_then(|i| custom_apis.get(i))
        .map(|site| site.api.clone())
}

impl NeoApp {
    pub fn play_source_group(
        &mut self,
        title: &str,
        cover: &str,
        group: &SearchGroup,
        selected: Option<&api::ScoredSource>,
        cx: &mut Context<Self>,
    ) {
        let sources: Vec<AvailableSource> = group
            .sources
            .iter()
            .map(|scored| AvailableSource {
                source_code: scored.result.source_code.clone(),
                source_name: scored.result.source_name.clone(),
                vod_id: scored.result.vod_id.clone(),
            })
            .collect();
        let chosen = selected
            .map(|s| &s.result)
            .or_else(|| group.sources.first().map(|s| &s.result));
        let Some(chosen) = chosen else {
            return;
        };
        let title = if title.trim().is_empty() {
            chosen.vod_name.clone()
        } else {
            title.to_owned()
        };
        let cover = if cover.trim().is_empty() {
            chosen.vod_pic.clone()
        } else {
            cover.to_owned()
        };
        let source_index = sources
            .iter()
            .position(|s| s.source_code == chosen.source_code)
            .unwrap_or(0);
        self.start_player_inner(
            title,
            cover,
            chosen.vod_id.clone(),
            chosen.source_code.clone(),
            0,
            0.0,
            sources,
            source_index,
            cx,
        );
    }

    pub fn start_player(
        &mut self,
        title: String,
        cover: String,
        id: String,
        source: String,
        episode_index: usize,
        initial_position: f64,
        cx: &mut Context<Self>,
    ) {
        self.start_player_inner(
            title,
            cover,
            id,
            source,
            episode_index,
            initial_position,
            Vec::new(),
            0,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn start_player_inner(
        &mut self,
        title: String,
        cover: String,
        id: String,
        source: String,
        episode_index: usize,
        initial_position: f64,
        available_sources: Vec<AvailableSource>,
        current_source_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.route != Route::Player && self.route != Route::Settings {
            self.nav_back.push(self.route);
            self.nav_forward.clear();
        }
        self.route = Route::Player;
        self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        // Overlays live at the root so they would otherwise float over the
        // player after navigating from a source/anime sheet.
        self.source_overlay.open = false;
        self.source_overlay.closing = false;
        self.anime_overlay.open = false;
        self.anime_overlay.closing = false;
        self.browse.filters_open = false;
        self.browse.filters_closing = false;
        self.modal = None;
        self.modal_closing = false;
        self.menu = None;
        self.settings_state.open_select = None;
        let mut player = PlayerState::default();
        player.title = title;
        player.cover = cover;
        player.id = id;
        player.source = source;
        player.current_episode = episode_index;
        player.initial_position = initial_position;
        player.available_sources = available_sources;
        player.current_source_index = current_source_index;
        player.loading = true;
        player.show_controls = true;
        player.speed = 1.0;
        player.volume = 1.0;
        player.muted = false;
        player.request_token = self.player.request_token.wrapping_add(1);
        self.player = player;
        let token = self.player.request_token;
        let id = self.player.id.clone();
        let source = self.player.source.clone();
        let custom = self.settings.custom_apis.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let custom_url = custom_url_for(&source, &custom);
            let (code, custom_ref) = if custom_url.is_some() {
                ("custom", custom_url.as_deref())
            } else {
                (source.as_str(), None)
            };
            let detail = api::get_video_detail(&id, code, custom_ref).await;
            let _ = entity.update(cx, |app, cx| {
                if app.player.request_token != token || app.route != Route::Player {
                    return;
                }
                let Some(video) = detail.and_then(|d| d.list.into_iter().next()) else {
                    app.player.loading = false;
                    app.player.failure_message = Some("无法获取视频详情".to_owned());
                    cx.notify();
                    return;
                };
                if !video.vod_name.is_empty() {
                    app.player.title = video.vod_name.clone();
                }
                if !video.vod_pic.is_empty() {
                    app.player.cover = video.vod_pic.clone();
                }
                let episodes = api::parse_play_url(&video.vod_play_url);
                if episodes.is_empty() {
                    app.player.loading = false;
                    app.player.failure_message = Some("该视频暂无播放地址".to_owned());
                    cx.notify();
                    return;
                }
                app.player.episodes = episodes;
                if app.player.current_episode >= app.player.episodes.len() {
                    app.player.current_episode = 0;
                }
                app.player.episode_label = app
                    .player
                    .episodes
                    .get(app.player.current_episode)
                    .map(|e| e.episode.clone())
                    .unwrap_or_default();
                app.write_player_history(None, None);
                app.play_current_episode(cx);
            });
        })
        .detach();
        self.start_player_tick(cx);
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_player_resolved(
        &mut self,
        title: String,
        cover: String,
        id: String,
        source: String,
        episode_label: String,
        episode_index: usize,
        url: String,
        headers: BTreeMap<String, String>,
        rule_id: Option<String>,
        episode_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.route != Route::Player {
            self.nav_back.push(self.route);
            self.nav_forward.clear();
        }
        self.route = Route::Player;
        let mut player = PlayerState::default();
        player.title = title;
        player.cover = cover;
        player.id = id;
        player.source = source;
        player.current_episode = episode_index;
        player.episode_label = episode_label;
        player.rule_id = rule_id;
        player.episode_url = episode_url;
        player.source_headers = headers.clone();
        player.loading = false;
        player.show_controls = true;
        player.speed = 1.0;
        player.volume = 1.0;
        player.request_token = self.player.request_token.wrapping_add(1);
        self.player = player;
        self.write_player_history(None, None);
        self.load_into_mpv(url, headers, self.settings.autoplay_enabled, 0.0, cx);
        self.start_player_tick(cx);
        cx.notify();
    }

    fn play_current_episode(&mut self, cx: &mut Context<Self>) {
        let Some(episode) = self
            .player
            .episodes
            .get(self.player.current_episode)
            .cloned()
        else {
            self.player.loading = false;
            self.player.failure_message = Some("该视频暂无播放地址".to_owned());
            cx.notify();
            return;
        };
        let url = clean_url(&episode.url);
        if url.is_empty() {
            self.player.loading = false;
            self.player.failure_message = Some("该视频暂无播放地址".to_owned());
            cx.notify();
            return;
        }
        let autoplay = self.settings.autoplay_enabled;
        let seek = self.player.initial_position;
        self.player.initial_position = 0.0;
        let headers = self.player.source_headers.clone();
        self.load_into_mpv(url, headers, autoplay, seek, cx);
    }

    pub fn load_into_mpv(
        &mut self,
        url: String,
        headers: BTreeMap<String, String>,
        autoplay: bool,
        seek: f64,
        cx: &mut Context<Self>,
    ) {
        if self.player.mpv.is_none() {
            match MpvPlayer::new() {
                Ok(mut mpv) => {
                    mpv.set_fit(&self.settings.fit);
                    mpv.set_volume(self.player.volume);
                    mpv.set_speed(self.player.speed);
                    self.player.mpv = Some(mpv);
                }
                Err(err) => {
                    self.player.loading = false;
                    self.player.failure_message = Some("无法初始化播放器".to_owned());
                    self.player.error = Some(err);
                    return;
                }
            }
        }
        let is_hls = url.to_ascii_lowercase().contains("m3u8");
        self.player.src = url.clone();
        self.player.is_hls = is_hls;
        self.player.loading = false;
        self.player.failure_message = None;
        self.player.error = None;
        self.player.frame = None;
        self.player.last_ended = false;
        self.player.pending_seek = if seek > 0.5 { Some(seek) } else { None };
        self.player.playing = autoplay;
        self.player.show_controls = true;
        self.player.controls_hide_at = Some(Instant::now() + Duration::from_millis(3200));
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.set_fit(&self.settings.fit);
            mpv.set_volume(self.player.volume);
            mpv.set_speed(self.player.speed);
            mpv.set_muted(self.player.muted);
            mpv.set_headers(&headers);
            mpv.load(&url);
            if !autoplay {
                mpv.set_paused(true);
            }
        }
        cx.notify();
    }

    pub fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.player.src.is_empty() {
            return;
        }
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.toggle_pause();
            self.player.playing = !mpv.paused;
        } else {
            self.player.playing = !self.player.playing;
        }
        self.player.show_controls = true;
        self.player.controls_hide_at = Some(Instant::now() + Duration::from_millis(3200));
        cx.notify();
    }

    pub fn seek_to(&mut self, seconds: f64, cx: &mut Context<Self>) {
        let duration = self.player.mpv.as_ref().map(|m| m.duration).unwrap_or(0.0);
        let target = if duration > 0.0 {
            seconds.clamp(0.0, duration)
        } else {
            seconds.max(0.0)
        };
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.seek_absolute(target);
        }
        self.player.position = target;
        self.player.show_controls = true;
        self.player.controls_hide_at = Some(Instant::now() + Duration::from_millis(3200));
        cx.notify();
    }

    pub fn seek_relative(&mut self, delta: f64, cx: &mut Context<Self>) {
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.seek_relative(delta);
        }
        self.player.show_controls = true;
        self.player.controls_hide_at = Some(Instant::now() + Duration::from_millis(3200));
        cx.notify();
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.toggle_mute();
            self.player.muted = mpv.muted;
        } else {
            self.player.muted = !self.player.muted;
        }
        cx.notify();
    }

    pub fn set_volume(&mut self, volume: f64, cx: &mut Context<Self>) {
        let volume = volume.clamp(0.0, 1.0);
        self.player.volume = volume;
        self.player.muted = false;
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.set_volume(volume);
        }
        cx.notify();
    }

    pub fn set_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        let speed = speed.clamp(0.25, 4.0);
        self.player.speed = speed;
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.set_speed(speed);
        }
        cx.notify();
    }

    pub fn select_episode(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.player.episodes.len() {
            return;
        }
        self.save_history_progress_now();
        self.player.current_episode = index;
        self.player.episode_label = self
            .player
            .episodes
            .get(index)
            .map(|e| e.episode.clone())
            .unwrap_or_default();
        self.player.initial_position = 0.0;
        self.player.failed_sources.clear();
        self.player.history_position = 0.0;
        self.player.history_duration = 0.0;
        self.player.loading = false;
        self.player.failure_message = None;
        self.write_player_history(None, None);
        self.play_current_episode(cx);
    }

    pub fn pick_source(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.player.available_sources.len() || index == self.player.current_source_index
        {
            return;
        }
        self.player.failed_sources.clear();
        self.switch_source(index, cx);
    }

    fn switch_source(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(source) = self.player.available_sources.get(index).cloned() else {
            self.failover_next(cx);
            return;
        };
        self.player.current_source_index = index;
        self.player.loading = true;
        self.player.failure_message = None;
        self.player.request_token = self.player.request_token.wrapping_add(1);
        let token = self.player.request_token;
        let custom = self.settings.custom_apis.clone();
        let current_episode = self.player.current_episode;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let custom_url = custom_url_for(&source.source_code, &custom);
            let (code, custom_ref) = if custom_url.is_some() {
                ("custom", custom_url.as_deref())
            } else {
                (source.source_code.as_str(), None)
            };
            let detail = api::get_video_detail(&source.vod_id, code, custom_ref).await;
            let mut switched = false;
            let _ = entity.update(cx, |app, cx| {
                if app.player.request_token != token || app.route != Route::Player {
                    return;
                }
                app.player.loading = false;
                if let Some(video) = detail.and_then(|d| d.list.into_iter().next()) {
                    let episodes = api::parse_play_url(&video.vod_play_url);
                    if !episodes.is_empty() {
                        if !video.vod_name.is_empty() {
                            app.player.title = video.vod_name.clone();
                        }
                        if !video.vod_pic.is_empty() {
                            app.player.cover = video.vod_pic.clone();
                        }
                        app.player.id = source.vod_id.clone();
                        app.player.source = source.source_code.clone();
                        app.player.episodes = episodes;
                        let target =
                            current_episode.min(app.player.episodes.len().saturating_sub(1));
                        app.player.current_episode = target;
                        app.player.episode_label = app
                            .player
                            .episodes
                            .get(target)
                            .map(|e| e.episode.clone())
                            .unwrap_or_default();
                        app.player.initial_position = 0.0;
                        app.write_player_history(None, None);
                        switched = true;
                        app.play_current_episode(cx);
                        cx.notify();
                        return;
                    }
                }
                if !switched {
                    app.player.failed_sources.push(source.source_code.clone());
                    app.failover_next(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn failover_next(&mut self, cx: &mut Context<Self>) {
        let next = self
            .player
            .available_sources
            .iter()
            .enumerate()
            .find(|(_, entry)| !self.player.failed_sources.contains(&entry.source_code))
            .map(|(index, _)| index);
        if let Some(index) = next {
            self.switch_source(index, cx);
        } else if !self.player.available_sources.is_empty() {
            self.toast_error(
                "所有线路都无法播放",
                Some("可以重试，或在播放设置里换一条线路。".to_owned()),
                cx,
            );
        }
    }

    fn handle_player_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.player.error = Some(message);
        self.player.failure_message = Some("视频播放失败".to_owned());
        self.player.loading = false;
        let current = self
            .player
            .available_sources
            .get(self.player.current_source_index)
            .cloned();
        if let Some(current) = current {
            if !self.player.failed_sources.contains(&current.source_code) {
                self.player.failed_sources.push(current.source_code.clone());
            }
            let remaining = self
                .player
                .available_sources
                .iter()
                .filter(|s| !self.player.failed_sources.contains(&s.source_code))
                .cloned()
                .collect::<Vec<_>>();
            if let Some(next) = remaining.first() {
                self.toast_error(
                    "播放失败，正在切换线路…",
                    Some(next.source_name.clone()),
                    cx,
                );
                self.failover_next(cx);
            } else {
                self.toast_error(
                    "所有线路都无法播放",
                    Some("可以重试，或在播放设置里换一条线路。".to_owned()),
                    cx,
                );
            }
        } else {
            self.toast_error(
                "播放失败",
                Some("可以重试，或返回换一个片源。".to_owned()),
                cx,
            );
        }
        cx.notify();
    }

    pub fn retry_player(&mut self, cx: &mut Context<Self>) {
        self.player.failure_message = None;
        self.player.error = None;
        self.player.loading = true;
        self.player.failed_sources.clear();
        if self
            .player
            .episodes
            .get(self.player.current_episode)
            .is_some()
        {
            let seek = self.player.initial_position;
            self.player.initial_position = 0.0;
            self.play_current_episode(cx);
            if seek > 0.0 {
                self.player.pending_seek = Some(seek);
            }
            self.player.loading = false;
            cx.notify();
            return;
        }
        // No episode list (e.g. anime resolved stream): reload the resolved URL
        // when we still have it.
        if !self.player.src.is_empty() {
            let url = self.player.src.clone();
            let headers = self.player.source_headers.clone();
            let autoplay = self.settings.autoplay_enabled;
            self.load_into_mpv(url, headers, autoplay, self.player.initial_position, cx);
        } else {
            self.player.loading = false;
        }
        cx.notify();
    }

    pub fn switch_next_source(&mut self, cx: &mut Context<Self>) {
        if self.player.available_sources.len() <= 1 {
            return;
        }
        let next = (self.player.current_source_index + 1) % self.player.available_sources.len();
        self.pick_source(next, cx);
    }

    pub fn leave_player(&mut self, cx: &mut Context<Self>) {
        self.flush_history(cx);
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.stop();
        }
        if let Some(prev) = self.nav_back.pop() {
            self.nav_forward.push(Route::Player);
            self.route = prev;
        } else {
            self.route = Route::Home;
        }
        self.player.mpv = None;
        self.player.frame = None;
        self.player.src.clear();
        cx.notify();
    }

    pub fn write_player_history(&mut self, position: Option<f64>, duration: Option<f64>) {
        if self.player.id.is_empty() || self.player.source.is_empty() {
            return;
        }
        let episode = if self.player.episode_label.is_empty() {
            self.player
                .episodes
                .get(self.player.current_episode)
                .map(|e| e.episode.clone())
        } else {
            Some(self.player.episode_label.clone())
        };
        let episode_index = if self.player.episodes.is_empty() {
            None
        } else {
            Some(self.player.current_episode as i32)
        };
        let item = crate::state::HistoryItem {
            id: self.player.id.clone(),
            title: self.player.title.clone(),
            source: self.player.source.clone(),
            cover: if self.player.cover.is_empty() {
                None
            } else {
                Some(self.player.cover.clone())
            },
            episode,
            episode_index,
            rule_id: self.player.rule_id.clone(),
            episode_url: self.player.episode_url.clone(),
            position,
            duration,
        };
        self.user.storage.history_add(item);
        if self.route == Route::Player || self.route == Route::Library {
            self.refresh_user_data();
        }
    }

    fn save_history_progress_now(&mut self) {
        if self.player.history_position < 3.0 || self.player.history_duration <= 0.0 {
            return;
        }
        let pos = self.player.history_position;
        let dur = self.player.history_duration;
        self.write_player_history(Some(pos), Some(dur));
        self.player.history_write_at = Some(Instant::now());
    }

    pub fn flush_history(&mut self, _cx: &mut Context<Self>) {
        self.save_history_progress_now();
    }

    pub fn tick_player(&mut self, cx: &mut Context<Self>) {
        if self.route != Route::Player {
            return;
        }
        let mut notify = false;
        let mut error_toast: Option<String> = None;
        if let Some(mpv) = self.player.mpv.as_mut() {
            mpv.pump();
            self.player.position = mpv.position;
            self.player.duration = mpv.duration;
            let now_playing = !mpv.paused;
            if now_playing != self.player.playing {
                self.player.playing = now_playing;
                self.player.show_controls = true;
                self.player.controls_hide_at = if now_playing {
                    Some(Instant::now() + Duration::from_millis(3200))
                } else {
                    None
                };
                notify = true;
            }
            if mpv.loaded && self.player.pending_seek.is_some() {
                if let Some(seek) = self.player.pending_seek.take() {
                    mpv.seek_absolute(seek);
                }
            }
            if let Some(err) = mpv.error.take() {
                error_toast = Some(err);
            }
            if mpv.loaded {
                self.player.started = true;
            }
        }
        // Render a new frame when mpv signals one.
        let mut new_frame = None;
        if let Some(mpv) = self.player.mpv.as_mut() {
            let width = self.width.max(640.0);
            let height = self.height.max(360.0);
            if let Some(frame) = mpv.render_frame(width, height) {
                new_frame = Some(frame);
            }
        }
        if let Some(frame) = new_frame {
            self.player.frame = Some(frame);
            self.player.frame_size = (self.width, self.height);
            notify = true;
        }
        if let Some(message) = error_toast {
            self.handle_player_error(message, cx);
            return;
        }
        // Autoplay next episode on EOF.
        let ended = self.player.mpv.as_ref().map(|m| m.ended).unwrap_or(false);
        if ended && !self.player.last_ended {
            self.player.last_ended = true;
            if self.settings.autoplay_next_episode
                && self.player.current_episode + 1 < self.player.episodes.len()
            {
                self.select_episode(self.player.current_episode + 1, cx);
                return;
            }
        }
        // Controls auto-hide.
        if self.player.show_controls
            && self.player.playing
            && !self.player.show_settings
            && !self.player.show_debug
        {
            if let Some(at) = self.player.controls_hide_at {
                if Instant::now() >= at {
                    self.player.show_controls = false;
                    notify = true;
                }
            }
        }
        // Progress history heartbeat.
        if self.player.playing {
            if let Some(mpv) = self.player.mpv.as_ref() {
                if mpv.position >= 3.0 && mpv.duration > 0.0 {
                    self.player.history_position = mpv.position;
                    self.player.history_duration = mpv.duration;
                    let due = self
                        .player
                        .history_write_at
                        .map(|t| t.elapsed() >= Duration::from_secs(8))
                        .unwrap_or(true);
                    if due {
                        self.save_history_progress_now();
                    }
                }
            }
            notify = true;
        }
        if notify {
            cx.notify();
        }
    }

    pub fn start_player_tick(&mut self, cx: &mut Context<Self>) {
        if self.tick_loop_active {
            return;
        }
        self.tick_loop_active = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.route == Route::Player {
                            app.tick_player(cx);
                            true
                        } else {
                            app.tick_loop_active = false;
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

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    fn player_episode_downloaded(&self) -> bool {
        let episode = self
            .player
            .episodes
            .get(self.player.current_episode)
            .map(|e| e.episode.clone())
            .or_else(|| {
                (!self.player.episode_label.is_empty()).then(|| self.player.episode_label.clone())
            });
        self.library.downloads.iter().any(|d| {
            d.title == self.player.title
                && d.source.as_deref() == Some(self.player.source.as_str())
                && d.episode == episode
        })
    }

    pub fn render_player(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        /* The player is always dark, whatever the app theme is. */
        let theme = crate::theme::Theme::dark(self.theme.scale);
        let width = self.width;
        let _height = self.height;
        let fit = match self.settings.fit.as_str() {
            "cover" => ObjectFit::Cover,
            "fill" => ObjectFit::Fill,
            _ => ObjectFit::Contain,
        };
        let src_empty = self.player.src.is_empty();
        let loading = self.player.loading;
        let failure = self.player.failure_message.clone();
        let has_frame = self.player.frame.is_some();
        let frame = self.player.frame.clone();
        let cover = self.player.cover.clone();
        let poster = if !has_frame && !cover.is_empty() {
            Some(self.image_element(&cover, None, cx))
        } else {
            None
        };

        let mut root = div()
            .relative()
            .size_full()
            .bg(gpui::black())
            .overflow_hidden()
            .child(
                // Backdrop / picture.
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(
                        frame
                            .map(|frame| img(frame).size_full().object_fit(fit).into_any_element()),
                    )
                    .children((!has_frame && poster.is_some()).then(|| {
                        div()
                            .size_full()
                            .opacity(0.65)
                            .child(poster.unwrap())
                            .into_any_element()
                    })),
            );

        // Click surface: double click seeks, single click toggles chrome.
        root = root.child(
            div()
                .id("player-surface")
                .absolute()
                .inset_0()
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    let click_count = match event {
                        gpui::ClickEvent::Mouse(mouse) => mouse.down.click_count,
                        gpui::ClickEvent::Touch(touch) => touch.tap_count,
                        _ => 1,
                    };
                    if click_count >= 2 {
                        let x = f32::from(event.position().x);
                        if x < width / 2.0 {
                            this.seek_relative(-10.0, cx);
                        } else {
                            this.seek_relative(10.0, cx);
                        }
                        this.player.show_controls = true;
                        this.player.controls_hide_at =
                            Some(Instant::now() + Duration::from_millis(3200));
                    } else if this.player.show_controls {
                        this.player.show_controls = false;
                    } else {
                        this.player.show_controls = true;
                        this.player.controls_hide_at =
                            Some(Instant::now() + Duration::from_millis(3200));
                    }
                    cx.notify();
                }))
                .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, cx| {
                    if !this.player.show_controls && this.player.playing {
                        this.player.show_controls = true;
                        cx.notify();
                    }
                    if this.player.show_controls
                        && this.player.playing
                        && !this.player.show_settings
                    {
                        this.player.controls_hide_at =
                            Some(Instant::now() + Duration::from_millis(3200));
                    }
                })),
        );

        // Failure chip.
        if let Some(failure) = failure.clone() {
            let has_sources = !self.player.available_sources.is_empty();
            let chip = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.s(8.0))
                        .py(theme.s(6.0))
                        .pr(theme.s(6.0))
                        .pl(theme.s(8.0))
                        .rounded_full()
                        .bg(crate::ui::ha(0x121214, 0.82))
                        .border_1()
                        .border_color(theme.glass_line)
                        .shadow(vec![
                            gpui::BoxShadow::new(px(0.0), px(10.0), crate::ui::ha(0x000000, 0.5))
                                .blur_radius(theme.s(28.0)),
                        ])
                        .occlude()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(theme.s(32.0))
                                .rounded_full()
                                .bg(crate::ui::ha(0xffffff, 0.10))
                                .child(Icon::Alert.el(18.0 * theme.scale, gpui::white(), false)),
                        )
                        .child(
                            div()
                                .max_w(theme.s(320.0))
                                .text_size(theme.subhead())
                                .line_height(relative(1.35))
                                .text_color(crate::ui::ha(0xffffff, 0.86))
                                .child(failure),
                        )
                        .children(has_sources.then(|| {
                            let entity = cx.entity().downgrade();
                            div()
                                .id("player-next-source")
                                .flex()
                                .items_center()
                                .h(theme.s(30.0))
                                .px(theme.s(12.0))
                                .rounded_full()
                                .bg(theme.accent)
                                .text_size(theme.footnote())
                                .font_weight(FontWeight(600.0))
                                .text_color(theme.accent_label)
                                .cursor(CursorStyle::PointingHand)
                                .on_click(move |_, _, app| {
                                    let _ =
                                        entity.update(app, |this, cx| this.switch_next_source(cx));
                                })
                                .child("换一条线路")
                        }))
                        .child(
                            div()
                                .id("player-retry")
                                .flex()
                                .items_center()
                                .h(theme.s(30.0))
                                .px(theme.s(12.0))
                                .rounded_full()
                                .bg(crate::ui::ha(0xffffff, 0.14))
                                .text_size(theme.footnote())
                                .font_weight(FontWeight(600.0))
                                .text_color(gpui::white())
                                .cursor(CursorStyle::PointingHand)
                                .motion_hover(|s| s.bg(crate::ui::ha(0xffffff, 0.20)))
                                .on_click(cx.listener(|this, _, _, cx| this.retry_player(cx)))
                                .child("重试"),
                        ),
                );
            root = root.child(chip);
        } else if loading || (src_empty && self.player.error.is_none()) {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.s(44.0))
                            .rounded_full()
                            .bg(crate::ui::ha(0x121214, 0.72))
                            .child(crate::ui::spinner(&theme, 20.0 * theme.scale)),
                    ),
            );
        }

        // HUD.
        if self.player.show_controls && !self.player.show_settings {
            if self.player.show_debug {
                root = root.child(self.render_player_debug(&theme, cx));
            }
            let ready = !self.player.loading;
            let paused = !self.player.playing;
            let curtain = paused && ready && self.player.failure_message.is_none();
            if curtain {
                root = root.child(self.render_player_curtain(&theme, cx));
            } else if self.player.failure_message.is_none() {
                root = root.child(self.render_player_compact(&theme, cx));
            }
            // Back and settings chips live above both layers.
            let entity_settings = cx.entity().downgrade();
            let edge_x = (self.width * 0.045).clamp(16.0, 56.0) * theme.scale;
            root = root.child(
                div()
                    .absolute()
                    .top(theme.s(12.0))
                    .left(px(edge_x))
                    .right(px(edge_x))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("player-back")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.s(36.0))
                            .rounded_full()
                            .text_color(crate::ui::ha(0xffffff, 0.8))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| {
                                s.bg(crate::ui::ha(0xffffff, 0.14))
                                    .text_color(gpui::white())
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.flush_history(cx);
                                this.leave_player(cx);
                            }))
                            .child(Icon::CaretLeft.el(18.0 * theme.scale, gpui::white(), false)),
                    )
                    .children((!curtain).then(|| {
                        div()
                            .id("player-open-settings")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.s(36.0))
                            .rounded_full()
                            .text_color(crate::ui::ha(0xffffff, 0.8))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| {
                                s.bg(crate::ui::ha(0xffffff, 0.14))
                                    .text_color(gpui::white())
                            })
                            .on_click(move |_, _, app| {
                                let _ = entity_settings.update(app, |this, cx| {
                                    this.player.show_settings = true;
                                    this.player.settings_closing = false;
                                    this.player.settings_section = "top".to_owned();
                                    this.player.show_controls = true;
                                    this.player
                                        .settings_scroll
                                        .set_offset(gpui::point(px(0.0), px(0.0)));
                                    cx.notify();
                                });
                            })
                            .child(Icon::Sliders.el(18.0 * theme.scale, gpui::white(), false))
                    })),
            );
        }

        if self.player.show_settings {
            root = root.child(self.render_player_settings(&theme, cx));
        }

        root.into_any_element()
    }

    fn render_player_curtain(
        &self,
        theme: &crate::theme::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self.player.title.clone();
        let source_name = self
            .player
            .available_sources
            .get(self.player.current_source_index)
            .map(|s| s.source_name.clone())
            .unwrap_or_default();
        let episode_label = self
            .player
            .episodes
            .get(self.player.current_episode)
            .map(|e| e.episode.clone())
            .unwrap_or_else(|| self.player.episode_label.clone());
        let meta = [source_name, episode_label]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let position = self.player.position;
        let duration = self.player.duration;
        let fraction = if duration > 0.0 {
            (position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let title_fs = (self.width * 0.044).clamp(28.0, 56.0);
        let has_episodes = !self.player.episodes.is_empty();
        let download_available = self.player.is_hls
            || self
                .player
                .episodes
                .get(self.player.current_episode)
                .map(|e| clean_url(&e.url).to_ascii_lowercase().contains("m3u8"))
                .unwrap_or(false);

        let edge_x = (self.width * 0.045).clamp(16.0, 56.0) * theme.scale;
        let mut content = div()
            .relative()
            .flex()
            .flex_col()
            .justify_end()
            .h_full()
            .px(px(edge_x))
            .pb(theme.s(20.0));

        if !title.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(theme.s(title_fs))
                            .line_height(relative(1.05))
                            .font_weight(FontWeight(700.0))
                            .text_color(gpui::white())
                            .child(title),
                    )
                    .children((!meta.is_empty()).then(|| {
                        div()
                            .mt(theme.s(8.0))
                            .text_size(theme.s(13.0))
                            .font_weight(FontWeight(500.0))
                            .text_color(crate::ui::ha(0xffffff, 0.72))
                            .child(meta)
                    })),
            );
        }

        // Transport.
        let mut transport = div()
            .flex()
            .items_center()
            .gap(theme.s(12.0))
            .mt(theme.s(20.0));
        transport = transport
            .child(
                div()
                    .id("curtain-rewind")
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(1.0))
                    .size(theme.s(36.0))
                    .rounded_full()
                    .text_color(crate::ui::ha(0xffffff, 0.8))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| {
                        s.bg(crate::ui::ha(0xffffff, 0.14))
                            .text_color(gpui::white())
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.seek_relative(-10.0, cx)))
                    .child(Icon::Rewind.el(16.0 * theme.scale, gpui::white(), false))
                    .child(
                        div()
                            .text_size(theme.s(8.0))
                            .font_weight(FontWeight(700.0))
                            .child("10"),
                    ),
            )
            .child(
                div()
                    .id("curtain-play")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(56.0))
                    .rounded_full()
                    .bg(theme.accent)
                    .text_color(theme.accent_label)
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.opacity(0.93))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx)))
                    .child(if self.player.playing {
                        Icon::Pause.el(20.0 * theme.scale, theme.accent_label, true)
                    } else {
                        Icon::Play.el(20.0 * theme.scale, theme.accent_label, true)
                    }),
            )
            .child(
                div()
                    .id("curtain-forward")
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(1.0))
                    .size(theme.s(36.0))
                    .rounded_full()
                    .text_color(crate::ui::ha(0xffffff, 0.8))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| {
                        s.bg(crate::ui::ha(0xffffff, 0.14))
                            .text_color(gpui::white())
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.seek_relative(10.0, cx)))
                    .child(Icon::Forward.el(16.0 * theme.scale, gpui::white(), false))
                    .child(
                        div()
                            .text_size(theme.s(8.0))
                            .font_weight(FontWeight(700.0))
                            .child("10"),
                    ),
            );
        content = content.child(transport);

        // Scrubber.
        content = content.child(
            div()
                .flex()
                .items_center()
                .gap(theme.s(12.0))
                .mt(theme.s(24.0))
                .child(
                    div()
                        .w(theme.s(48.0))
                        .flex_none()
                        .text_size(theme.s(11.0))
                        .font_weight(FontWeight(500.0))
                        .text_color(crate::ui::ha(0xffffff, 0.72))
                        .child(api::format_duration(position)),
                )
                .child(self.render_progress_rail(theme, fraction, cx))
                .child(
                    div()
                        .w(theme.s(48.0))
                        .flex_none()
                        .text_size(theme.s(11.0))
                        .font_weight(FontWeight(500.0))
                        .text_color(crate::ui::ha(0xffffff, 0.72))
                        .child(if duration > 0.0 {
                            api::format_duration(duration)
                        } else {
                            "--:--".to_owned()
                        }),
                ),
        );

        // Curtain actions.
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.s(8.0))
            .mt(theme.s(16.0));
        if has_episodes {
            let entity = cx.entity().downgrade();
            row = row.child(
                pill_button(theme, "curtain-episodes", Icon::Episodes, "选集").on_click(
                    move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.player.show_settings = true;
                            this.player.settings_closing = false;
                            this.player.settings_section = "episodes".to_owned();
                            let section = if this.player.available_sources.is_empty() {
                                2
                            } else {
                                3
                            };
                            this.player.settings_scroll.scroll_to_top_of_item(section);
                            cx.notify();
                        });
                    },
                ),
            );
        }
        {
            let entity = cx.entity().downgrade();
            row = row.child(
                pill_button(theme, "curtain-settings", Icon::Sliders, "播放设置").on_click(
                    move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.player.show_settings = true;
                            this.player.settings_closing = false;
                            this.player.settings_section = "top".to_owned();
                            this.player
                                .settings_scroll
                                .set_offset(gpui::point(px(0.0), px(0.0)));
                            cx.notify();
                        });
                    },
                ),
            );
        }
        if download_available {
            let entity = cx.entity().downgrade();
            let downloaded = self.player_episode_downloaded();
            let icon = if downloaded {
                Icon::Check
            } else {
                Icon::Download
            };
            row = row.child(
                pill_button(theme, "curtain-download", icon, "下载").on_click(move |_, _, app| {
                    let _ = entity.update(app, |this, cx| this.open_download_picker_for_player(cx));
                }),
            );
        }
        row = row.child(div().flex_1());
        row = row.child(self.render_sound_and_fullscreen(theme, cx));
        content = content.child(row);

        let root = div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .h(px(self.height * 0.72))
                    .bg(gpui::linear_gradient(
                        0.0,
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.92), 0.0),
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.0), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .top(px(0.0))
                    .h(theme.s(96.0))
                    .bg(gpui::linear_gradient(
                        180.0,
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.55), 0.0),
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.0), 1.0),
                    )),
            )
            .child(content);
        crate::ui::fade_in("player-curtain-enter", root, 180).into_any_element()
    }

    fn render_player_compact(
        &self,
        theme: &crate::theme::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self.player.title.clone();
        let source_name = self
            .player
            .available_sources
            .get(self.player.current_source_index)
            .map(|s| s.source_name.clone())
            .unwrap_or_default();
        let episode_label = self
            .player
            .episodes
            .get(self.player.current_episode)
            .map(|e| e.episode.clone())
            .unwrap_or_else(|| self.player.episode_label.clone());
        let meta = [source_name, episode_label]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let position = self.player.position;
        let duration = self.player.duration;
        let fraction = if duration > 0.0 {
            (position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let remaining = if duration > 0.0 {
            format!("-{}", api::format_duration((duration - position).max(0.0)))
        } else {
            "--:--".to_owned()
        };

        let edge_x = (self.width * 0.045).clamp(16.0, 56.0) * theme.scale;
        // Top title.
        let mut top = div()
            .absolute()
            .top(theme.s(12.0))
            .left(px(edge_x + 56.0))
            .right(px(edge_x + 56.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(theme.s(8.0));
        if !title.is_empty() {
            top = top
                .child(
                    div()
                        .truncate()
                        .text_size(theme.s(12.5))
                        .font_weight(FontWeight(600.0))
                        .text_color(gpui::white())
                        .child(title),
                )
                .children((!meta.is_empty()).then(|| {
                    div()
                        .size(theme.s(4.0))
                        .rounded_full()
                        .bg(crate::ui::ha(0xffffff, 0.35))
                }))
                .children((!meta.is_empty()).then(|| {
                    div()
                        .truncate()
                        .text_size(theme.s(11.5))
                        .text_color(crate::ui::ha(0xffffff, 0.62))
                        .child(meta)
                }));
        }

        // Bottom controls. Under 640px the rail drops to its own row, like the Svelte breakpoint.
        let narrow = self.width < 640.0;
        let play_btn = div()
            .id("compact-play")
            .flex()
            .items_center()
            .justify_center()
            .size(theme.s(36.0))
            .flex_none()
            .rounded_full()
            .bg(theme.accent)
            .text_color(theme.accent_label)
            .cursor(CursorStyle::PointingHand)
            .motion_hover(|s| s.opacity(0.93))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx)))
            .child(if self.player.playing {
                Icon::Pause.el(17.0 * theme.scale, theme.accent_label, true)
            } else {
                Icon::Play.el(17.0 * theme.scale, theme.accent_label, true)
            });
        let rewind = seek_button(theme, "compact-rewind", Icon::Rewind, cx, -10.0);
        let forward = seek_button(theme, "compact-forward", Icon::Forward, cx, 10.0);

        let mut rail_row = div().flex().items_center().gap(theme.s(8.0)).min_w(px(0.0));
        rail_row = if narrow {
            rail_row.w_full()
        } else {
            rail_row.flex_1()
        };
        rail_row = rail_row
            .child(
                div()
                    .w(theme.s(48.0))
                    .flex_none()
                    .text_size(theme.s(11.0))
                    .font_weight(FontWeight(500.0))
                    .text_color(crate::ui::ha(0xffffff, 0.80))
                    .child(api::format_duration(position)),
            )
            .child(self.render_progress_rail(theme, fraction, cx))
            .child(
                div()
                    .w(theme.s(48.0))
                    .flex_none()
                    .text_size(theme.s(11.0))
                    .font_weight(FontWeight(500.0))
                    .text_color(crate::ui::ha(0xffffff, 0.80))
                    .child(remaining),
            );
        let sound = self.render_sound_and_fullscreen(theme, cx);
        let bar = if narrow {
            div()
                .absolute()
                .left(px(edge_x))
                .right(px(edge_x))
                .bottom(theme.s(12.0))
                .flex()
                .flex_col()
                .gap(theme.s(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.s(8.0))
                        .child(play_btn)
                        .child(rewind)
                        .child(forward)
                        .child(div().flex_1())
                        .child(sound),
                )
                .child(rail_row)
        } else {
            div()
                .absolute()
                .left(px(edge_x))
                .right(px(edge_x))
                .bottom(theme.s(12.0))
                .flex()
                .items_center()
                .gap(theme.s(10.0))
                .child(play_btn)
                .child(rewind)
                .child(forward)
                .child(rail_row)
                .child(sound)
        };

        let root = div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .top(px(0.0))
                    .h(theme.s(84.0))
                    .bg(gpui::linear_gradient(
                        180.0,
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.55), 0.0),
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.0), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .h(theme.s(120.0))
                    .bg(gpui::linear_gradient(
                        180.0,
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.0), 0.0),
                        gpui::linear_color_stop(crate::ui::ha(0x000000, 0.78), 1.0),
                    )),
            )
            .child(top)
            .child(bar);
        crate::ui::fade_in("player-compact-enter", root, 160).into_any_element()
    }

    fn render_progress_rail(
        &self,
        theme: &crate::theme::Theme,
        fraction: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let prepaint_cell = bounds_cell.clone();
        let click_cell = bounds_cell.clone();
        let drag_cell = bounds_cell.clone();
        let dragging = self.player.progress_dragging.clone();
        let down_dragging = dragging.clone();
        let move_dragging = dragging.clone();
        let up_dragging = dragging.clone();
        let up_out_dragging = dragging.clone();
        div()
            .id("player-progress")
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w(px(24.0))
            .h(theme.s(28.0))
            .cursor(CursorStyle::PointingHand)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    down_dragging.set(true);
                    if let Some(bounds) = click_cell.get() {
                        let width = f32::from(bounds.size.width);
                        if width > 0.0 {
                            let x = f32::from(event.position.x) - f32::from(bounds.origin.x);
                            let frac = (x / width).clamp(0.0, 1.0);
                            let duration = this.player.duration;
                            if duration > 0.0 {
                                this.seek_to(duration * frac as f64, cx);
                            }
                        }
                    }
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                    if !move_dragging.get() || event.pressed_button != Some(gpui::MouseButton::Left)
                    {
                        return;
                    }
                    if let Some(bounds) = drag_cell.get() {
                        let width = f32::from(bounds.size.width);
                        if width > 0.0 {
                            let x = f32::from(event.position.x) - f32::from(bounds.origin.x);
                            let frac = (x / width).clamp(0.0, 1.0);
                            let duration = this.player.duration;
                            if duration > 0.0 {
                                this.seek_to(duration * frac as f64, cx);
                            }
                        }
                    }
                }),
            )
            .on_mouse_up(gpui::MouseButton::Left, move |_, _, _| {
                up_dragging.set(false);
            })
            .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, _| {
                up_out_dragging.set(false);
            })
            .child(
                canvas(
                    move |bounds, _, _| prepaint_cell.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .left(px(6.0))
                .right(px(6.0))
                .top(px(0.0))
                .bottom(px(0.0)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(6.0))
                    .right(px(6.0))
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(theme.s(4.0))
                            .rounded_full()
                            .bg(crate::ui::ha(0xffffff, 0.18))
                            .child(
                                div()
                                    .absolute()
                                    .left(px(0.0))
                                    .top(px(0.0))
                                    .bottom(px(0.0))
                                    .w(relative(fraction.clamp(0.0, 1.0)))
                                    .rounded_full()
                                    .bg(theme.accent),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-4.0))
                                    .left(relative(fraction.clamp(0.0, 1.0)))
                                    .ml(px(-6.0))
                                    .size(theme.s(12.0))
                                    .rounded_full()
                                    .bg(gpui::white())
                                    .shadow(vec![
                                        gpui::BoxShadow::new(
                                            px(0.0),
                                            px(1.0),
                                            crate::ui::ha(0x000000, 0.5),
                                        )
                                        .blur_radius(px(4.0)),
                                    ]),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_sound_and_fullscreen(
        &self,
        theme: &crate::theme::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = self.player.muted || self.player.volume <= 0.001;
        let volume = if muted { 0.0 } else { self.player.volume } as f32;
        let mut group = div().flex().items_center().gap(theme.s(6.0));
        group = group.child(
            div()
                .id("player-mute")
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(36.0))
                .rounded_full()
                .text_color(crate::ui::ha(0xffffff, 0.8))
                .cursor(CursorStyle::PointingHand)
                .motion_hover(|s| {
                    s.bg(crate::ui::ha(0xffffff, 0.14))
                        .text_color(gpui::white())
                })
                .on_click(cx.listener(|this, _, _, cx| this.toggle_mute(cx)))
                .child(if muted {
                    Icon::Mute.el(16.0 * theme.scale, gpui::white(), false)
                } else {
                    Icon::Volume.el(16.0 * theme.scale, gpui::white(), false)
                }),
        );
        if self.width >= 640.0 {
            let volume_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
            let volume_prepaint = volume_bounds.clone();
            let volume_click = volume_bounds.clone();
            let volume_drag = volume_bounds.clone();
            let volume_dragging = self.player.volume_dragging.clone();
            let volume_down_dragging = volume_dragging.clone();
            let volume_move_dragging = volume_dragging.clone();
            let volume_up_dragging = volume_dragging.clone();
            let volume_up_out_dragging = volume_dragging.clone();
            group = group.child(
                div()
                    .id("player-volume")
                    .relative()
                    .flex()
                    .items_center()
                    .w(theme.s(80.0))
                    .h(theme.s(24.0))
                    .cursor(CursorStyle::PointingHand)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            volume_down_dragging.set(true);
                            if let Some(bounds) = volume_click.get() {
                                let width = f32::from(bounds.size.width);
                                if width > 0.0 {
                                    let x =
                                        f32::from(event.position.x) - f32::from(bounds.origin.x);
                                    let frac = (x / width).clamp(0.0, 1.0);
                                    this.set_volume(frac as f64, cx);
                                }
                            }
                        }),
                    )
                    .on_mouse_move(
                        cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                            if !volume_move_dragging.get()
                                || event.pressed_button != Some(gpui::MouseButton::Left)
                            {
                                return;
                            }
                            if let Some(bounds) = volume_drag.get() {
                                let width = f32::from(bounds.size.width);
                                if width > 0.0 {
                                    let x =
                                        f32::from(event.position.x) - f32::from(bounds.origin.x);
                                    let frac = (x / width).clamp(0.0, 1.0);
                                    this.set_volume(frac as f64, cx);
                                }
                            }
                        }),
                    )
                    .on_mouse_up(gpui::MouseButton::Left, move |_, _, _| {
                        volume_up_dragging.set(false);
                    })
                    .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, _| {
                        volume_up_out_dragging.set(false);
                    })
                    .child(
                        canvas(
                            move |bounds, _, _| volume_prepaint.set(Some(bounds)),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .left(px(6.0))
                        .right(px(6.0))
                        .top(px(0.0))
                        .bottom(px(0.0)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(6.0))
                            .right(px(6.0))
                            .top(px(0.0))
                            .bottom(px(0.0))
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(theme.s(4.0))
                                    .rounded_full()
                                    .bg(crate::ui::ha(0xffffff, 0.18))
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(0.0))
                                            .top(px(0.0))
                                            .bottom(px(0.0))
                                            .w(relative(volume.clamp(0.0, 1.0)))
                                            .rounded_full()
                                            .bg(gpui::white()),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(-4.0))
                                            .left(relative(volume.clamp(0.0, 1.0)))
                                            .ml(px(-6.0))
                                            .size(theme.s(12.0))
                                            .rounded_full()
                                            .bg(gpui::white())
                                            .shadow(vec![
                                                gpui::BoxShadow::new(
                                                    px(0.0),
                                                    px(1.0),
                                                    crate::ui::ha(0x000000, 0.5),
                                                )
                                                .blur_radius(px(4.0)),
                                            ]),
                                    ),
                            ),
                    ),
            );
        }

        if self.width >= 640.0 || self.player.show_debug {
            group = group.child(
                div()
                    .id("player-debug-toggle")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(36.0))
                    .rounded_full()
                    .text_color(crate::ui::ha(0xffffff, 0.8))
                    .cursor(CursorStyle::PointingHand)
                    .motion_state_with_id("player-debug-active", self.player.show_debug, move |s| {
                        s.text_color(gpui::white())
                    })
                    .motion_hover_with_id("player-debug-hover", move |s| {
                        s.bg(crate::ui::ha(0xffffff, 0.14))
                            .text_color(gpui::white())
                    })
                    .motion_press_with_id("player-debug-press", |s| s.opacity(0.86))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.player.show_debug = !this.player.show_debug;
                        this.player.show_controls = true;
                        cx.notify();
                    }))
                    .child(Icon::Bug.el(16.0 * theme.scale, gpui::white(), false)),
            );
        }
        group = group.child(
            div()
                .id("player-fullscreen")
                .flex()
                .items_center()
                .justify_center()
                .size(theme.s(36.0))
                .rounded_full()
                .text_color(crate::ui::ha(0xffffff, 0.8))
                .cursor(CursorStyle::PointingHand)
                .motion_hover(|s| {
                    s.bg(crate::ui::ha(0xffffff, 0.14))
                        .text_color(gpui::white())
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    window.toggle_fullscreen();
                    this.player.fullscreen = window.is_fullscreen();
                    cx.notify();
                }))
                .child(crate::ui::effects::svg_pop(
                    SharedString::from(format!(
                        "player-fullscreen-icon-{}",
                        self.player.fullscreen
                    )),
                    if self.player.fullscreen {
                        Icon::FullscreenExit.el(16.0 * theme.scale, gpui::white(), false)
                    } else {
                        Icon::FullscreenEnter.el(16.0 * theme.scale, gpui::white(), false)
                    },
                    crate::ui::effects::spring_bouncy(),
                )),
        );
        group.into_any_element()
    }

    fn render_player_settings(
        &mut self,
        theme: &crate::theme::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let speed = self.player.speed;
        let fit = self.settings.fit.clone();
        let entity_speed = cx.entity();
        let entity_fit = cx.entity();
        let sources = self.player.available_sources.clone();
        let current_source = self.player.current_source_index;
        let episodes = self.player.episodes.clone();
        let current_episode = self.player.current_episode;
        let meta_line = [
            sources
                .get(current_source)
                .map(|s| s.source_name.clone())
                .unwrap_or_default(),
            episodes
                .get(current_episode)
                .map(|e| e.episode.clone())
                .unwrap_or_else(|| self.player.episode_label.clone()),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let panel_w = (368.0 * theme.scale).min((self.width - 24.0).max(300.0));

        let mut header = div()
            .flex()
            .items_start()
            .gap(theme.s(10.0))
            .px(theme.s(16.0))
            .pt(theme.s(16.0))
            .pb(theme.s(12.0));
        let mut title_col = div().flex().flex_col().flex_1().min_w(px(0.0)).child(
            div()
                .text_size(theme.s(13.0))
                .font_weight(FontWeight(600.0))
                .text_color(theme.label)
                .child("线路与播放设置"),
        );
        if !meta_line.is_empty() {
            title_col = title_col.child(
                div()
                    .mt(theme.s(2.0))
                    .truncate()
                    .text_size(theme.s(11.0))
                    .text_color(theme.label_3)
                    .child(meta_line),
            );
        }
        header = header.child(title_col);
        // Download button.
        {
            let download_available = self.player.is_hls
                || episodes
                    .get(current_episode)
                    .map(|e| clean_url(&e.url).to_ascii_lowercase().contains("m3u8"))
                    .unwrap_or(false);
            if download_available {
                let entity = cx.entity().downgrade();
                let downloaded = self.player_episode_downloaded();
                let icon_color = if downloaded {
                    theme.accent
                } else {
                    theme.label_2
                };
                header = header.child(
                    div()
                        .id("settings-download")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.s(28.0))
                        .rounded_full()
                        .text_color(theme.label_2)
                        .cursor(CursorStyle::PointingHand)
                        .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                        .on_click(move |_, _, app| {
                            let _ = entity
                                .update(app, |this, cx| this.open_download_picker_for_player(cx));
                        })
                        .child(if downloaded {
                            Icon::Check.el(14.0 * theme.scale, icon_color, true)
                        } else {
                            Icon::Download.el(14.0 * theme.scale, icon_color, false)
                        }),
                );
            }
        }
        {
            let entity = cx.entity().downgrade();
            header = header.child(
                div()
                    .id("settings-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(28.0))
                    .rounded_full()
                    .text_color(theme.label_2)
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.close_player_settings(cx);
                            this.player.controls_hide_at =
                                Some(Instant::now() + Duration::from_millis(3200));
                        });
                    })
                    .child(Icon::Close.el(14.0 * theme.scale, theme.label_2, false)),
            );
        }

        let settings_scroll = self.player.settings_scroll.clone();
        let mut body = div()
            .id("player-settings-body")
            .flex()
            .flex_col()
            .gap(theme.s(20.0))
            .px(theme.s(16.0))
            .pb(theme.s(16.0))
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&settings_scroll);

        // Speed.
        let speeds = vec![0.5f64, 0.75, 1.0, 1.25, 1.5, 2.0]
            .into_iter()
            .map(|s| SegmentedOption {
                value: s,
                label: if (s - 1.0).abs() < f64::EPSILON {
                    "正常".to_owned()
                } else {
                    format!("{s}×")
                },
            })
            .collect();
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(theme.s(8.0))
                .child(section_label(theme, "播放速度"))
                .child(
                    crate::ui::segmented(
                        theme,
                        "player-speed",
                        speeds,
                        speed,
                        move |value, _, app| {
                            let _ =
                                entity_speed.update(app, |this, cx| this.set_speed(value, cx));
                        },
                    )
                    .fill(),
                ),
        );
        // Fit.
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(theme.s(8.0))
                .child(section_label(theme, "画面"))
                .child(
                    crate::ui::segmented(
                        theme,
                        "player-fit",
                        vec![
                            SegmentedOption {
                                value: "contain".to_owned(),
                                label: "适应".to_owned(),
                            },
                            SegmentedOption {
                                value: "cover".to_owned(),
                                label: "裁切".to_owned(),
                            },
                            SegmentedOption {
                                value: "fill".to_owned(),
                                label: "拉伸".to_owned(),
                            },
                        ],
                        fit,
                        move |value, _, app| {
                            let _ = entity_fit.update(app, |this, cx| {
                                this.settings.fit = value;
                                if let Some(mpv) = this.player.mpv.as_ref() {
                                    mpv.set_fit(&this.settings.fit);
                                }
                                state::save_settings(&this.settings);
                                cx.notify();
                            });
                        },
                    )
                    .fill(),
                ),
        );

        if !sources.is_empty() {
            let mut section = div().flex().flex_col().gap(theme.s(8.0));
            let mut head = div().flex().items_baseline().justify_between();
            head = head.child(section_label(theme, "线路")).child(
                div()
                    .text_size(theme.s(11.0))
                    .text_color(theme.label_3)
                    .child(format!("{} 条", sources.len())),
            );
            section = section.child(head);
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(theme.s(14.0))
                .border_1()
                .border_color(theme.sep)
                .bg(crate::ui::ha(0xffffff, if theme.dark { 0.03 } else { 0.4 }))
                .overflow_hidden();
            for (index, source) in sources.iter().enumerate() {
                let active = index == current_source;
                let entity = cx.entity().downgrade();
                let row = div()
                    .id(SharedString::from(format!("settings-source-{index}")))
                    .flex()
                    .items_center()
                    .gap(theme.s(8.0))
                    .h(theme.s(40.0))
                    .px(theme.s(14.0))
                    .text_size(theme.s(12.5))
                    .cursor(CursorStyle::PointingHand)
                    .rounded_t(if index == 0 { theme.s(13.0) } else { px(0.0) })
                    .rounded_b(if index + 1 == sources.len() {
                        theme.s(13.0)
                    } else {
                        px(0.0)
                    })
                    .bg(gpui::transparent_black())
                    .text_color(theme.label_2)
                    .font_weight(FontWeight(400.0))
                    .when(index + 1 < sources.len(), |el| {
                        el.border_b_1().border_color({
                            let mut sep = theme.sep;
                            sep.a *= 0.6;
                            sep
                        })
                    })
                    .motion_state_with_id(
                        SharedString::from(format!("settings-source-active-{index}")),
                        active,
                        move |s| {
                            s.bg(theme.accent_soft)
                                .text_color(theme.label)
                                .font_weight(FontWeight(600.0))
                        },
                    )
                    .motion_hover_with_id(
                        SharedString::from(format!("settings-source-hover-{index}")),
                        move |s| {
                            if active {
                                s
                            } else {
                                s.bg(theme.fill).text_color(theme.label)
                            }
                        },
                    )
                    .child(div().flex_1().truncate().child(source.source_name.clone()))
                    .children(active.then(|| {
                        crate::ui::effects::svg_pop(
                            SharedString::from(format!("settings-source-check-{index}")),
                            Icon::Check.el(13.0 * theme.scale, theme.accent_text, false),
                            crate::ui::effects::spring_bouncy(),
                        )
                    }))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| this.pick_source(index, cx));
                    });
                list = list.child(row);
            }
            section = section.child(list);
            body = body.child(section);
        }

        if !episodes.is_empty() {
            let mut section = div().flex().flex_col().gap(theme.s(8.0));
            let mut head = div().flex().items_baseline().justify_between();
            head = head.child(section_label(theme, "选集")).child(
                div()
                    .text_size(theme.s(11.0))
                    .text_color(theme.label_3)
                    .child(format!("{} 集", episodes.len())),
            );
            section = section.child(head);
            let mut grid = div()
                .grid()
                .grid_cols(4)
                .gap(theme.s(4.0))
                .p(theme.s(6.0))
                .w_full()
                .rounded(theme.s(14.0))
                .border_1()
                .border_color(theme.sep)
                .bg(crate::ui::ha(0xffffff, if theme.dark { 0.03 } else { 0.4 }));
            for (index, episode) in episodes.iter().enumerate() {
                let active = index == current_episode;
                let entity = cx.entity().downgrade();
                let cell = div()
                    .id(SharedString::from(format!("settings-episode-{index}")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(theme.s(36.0))
                    .w_full()
                    .min_w(px(0.0))
                    .px(theme.s(4.0))
                    .rounded(theme.s(9.0))
                    .text_size(theme.s(11.5))
                    .cursor(CursorStyle::PointingHand)
                    .bg(gpui::transparent_black())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_2)
                    .motion_state_with_id(
                        SharedString::from(format!("settings-episode-active-{index}")),
                        active,
                        move |s| {
                            s.bg(theme.accent)
                                .font_weight(FontWeight(600.0))
                                .text_color(theme.accent_label)
                        },
                    )
                    .motion_hover_with_id(
                        SharedString::from(format!("settings-episode-hover-{index}")),
                        move |s| {
                            if active {
                                s
                            } else {
                                s.bg(theme.fill_2).text_color(theme.label)
                            }
                        },
                    )
                    .child(div().truncate().child(episode.episode.clone()))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.close_player_settings(cx);
                            this.select_episode(index, cx);
                        });
                    });
                grid = grid.child(cell);
            }
            section = section.child(grid);
            body = body.child(section);
        }

        let panel = div()
            .relative()
            .flex()
            .flex_col()
            .absolute()
            .top(theme.s(12.0))
            .right(theme.s(12.0))
            .w(px(panel_w))
            .max_h(px((self.height - 24.0).max(240.0)))
            .rounded(theme.s(18.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(16.0), crate::ui::ha(0x000000, 0.55))
                    .blur_radius(theme.s(40.0)),
            ])
            .overflow_hidden()
            .occlude()
            .child(header)
            .child(body);

        // Click outside the panel closes it; a transparent sibling overlay
        // beneath the panel catches the click.
        let closing = self.player.settings_closing;
        let top_base = 12.0 * theme.scale;
        let panel = panel.top(px(top_base));
        let panel = if closing {
            crate::ui::effects::menu_exit("player-settings-exit", panel).into_any_element()
        } else {
            crate::ui::effects::menu_enter("player-settings-enter", panel).into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("settings-backdrop")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(|this, _, _, cx| this.close_player_settings(cx))),
            )
            .child(panel)
            .into_any_element()
    }

    fn render_player_debug(
        &self,
        theme: &crate::theme::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (count, bytes) = crate::backend::media::preloader::PRELOADER.stats();
        let worker_count = self.settings.preloader_worker_count;
        let mut panel = div()
            .id("player-debug-panel")
            .absolute()
            .top(theme.s(64.0))
            .right(theme.s(12.0))
            .w(theme.s(304.0))
            .max_h(theme.s(448.0))
            .flex()
            .flex_col()
            .gap(theme.s(8.0))
            .p(theme.s(12.0))
            .rounded(theme.s(16.0))
            .bg(crate::ui::ha(0x121214, 0.92))
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(12.0), crate::ui::ha(0x000000, 0.5))
                    .blur_radius(theme.s(30.0)),
            ])
            .occlude();
        let mut head = div().flex().items_center().justify_between();
        head = head
            .child(
                div()
                    .text_size(theme.s(12.5))
                    .font_weight(FontWeight(600.0))
                    .text_color(gpui::white())
                    .child("预加载"),
            )
            .child(
                div()
                    .id("debug-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(28.0))
                    .rounded_full()
                    .text_color(crate::ui::ha(0xffffff, 0.7))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| {
                        s.bg(crate::ui::ha(0xffffff, 0.12))
                            .text_color(gpui::white())
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.player.show_debug = false;
                        cx.notify();
                    }))
                    .child(Icon::Close.el(12.0 * theme.scale, gpui::white(), false)),
            );
        panel = panel.child(head);
        for (label, value) in [
            ("线程", worker_count.to_string()),
            ("已缓存片段", count.to_string()),
            ("缓存占用", api::format_bytes(bytes as u64)),
        ] {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(theme.s(11.5))
                    .text_color(crate::ui::ha(0xffffff, 0.7))
                    .child(label)
                    .child(div().text_color(crate::ui::ha(0xffffff, 0.9)).child(value)),
            );
        }
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap(theme.s(6.0))
                .child(
                    div()
                        .id("debug-refresh")
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .h(theme.s(28.0))
                        .rounded_full()
                        .bg(crate::ui::ha(0xffffff, 0.10))
                        .text_size(theme.footnote())
                        .font_weight(FontWeight(500.0))
                        .text_color(crate::ui::ha(0xffffff, 0.85))
                        .cursor(CursorStyle::PointingHand)
                        .motion_hover(|s| {
                            s.bg(crate::ui::ha(0xffffff, 0.16))
                                .text_color(gpui::white())
                        })
                        .on_click(cx.listener(|_, _, _, cx| cx.notify()))
                        .child("刷新"),
                )
                .child(
                    div()
                        .id("debug-stop")
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .h(theme.s(28.0))
                        .rounded_full()
                        .bg(crate::ui::ha(0xffffff, 0.10))
                        .text_size(theme.footnote())
                        .font_weight(FontWeight(500.0))
                        .text_color(crate::ui::ha(0xffffff, 0.85))
                        .cursor(CursorStyle::PointingHand)
                        .motion_hover(|s| {
                            s.bg(crate::ui::ha(0xffffff, 0.16))
                                .text_color(gpui::white())
                        })
                        .on_click(move |_, _, app| {
                            app.background_executor()
                                .spawn(async {
                                    crate::backend::run(async {
                                        crate::backend::media::preloader::PRELOADER.stop().await;
                                    })
                                    .await;
                                })
                                .detach();
                        })
                        .child("停止"),
                ),
        );
        let mut workers = div().flex().items_center().gap(theme.s(6.0));
        for count in [4usize, 6, 8, 12] {
            let entity = cx.entity();
            let active = worker_count == count;
            let button = div()
                .id(SharedString::from(format!("debug-workers-{count}")))
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .h(theme.s(28.0))
                .rounded_full()
                .text_size(theme.footnote())
                .font_weight(FontWeight(500.0))
                .cursor(CursorStyle::PointingHand)
                .bg(crate::ui::ha(0xffffff, 0.10))
                .text_color(crate::ui::ha(0xffffff, 0.75))
                .motion_state_with_id(
                    SharedString::from(format!("debug-workers-active-{count}")),
                    active,
                    move |s| s.bg(theme.accent).text_color(theme.accent_label),
                )
                .motion_hover_with_id(
                    SharedString::from(format!("debug-workers-hover-{count}")),
                    move |s| {
                        if active {
                            s
                        } else {
                            s.bg(crate::ui::ha(0xffffff, 0.16))
                                .text_color(gpui::white())
                        }
                    },
                )
                .child(count.to_string())
                .on_click(move |_, _, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.settings.preloader_worker_count = count;
                        crate::backend::media::preloader::PRELOADER.set_worker_count(count);
                        state::save_settings(&this.settings);
                        cx.notify();
                    });
                });
            workers = workers.child(button);
        }
        panel = panel.child(workers);
        if self.player.logs.is_empty() {
            panel = panel.child(
                div()
                    .px(theme.s(8.0))
                    .py(theme.s(8.0))
                    .rounded(theme.s(10.0))
                    .bg(crate::ui::ha(0x000000, 0.30))
                    .text_size(theme.footnote())
                    .text_color(crate::ui::ha(0xffffff, 0.65))
                    .child("暂无日志"),
            );
        } else {
            let mut logs = div()
                .flex()
                .flex_col()
                .gap(theme.s(2.0))
                .px(theme.s(8.0))
                .py(theme.s(8.0))
                .rounded(theme.s(10.0))
                .bg(crate::ui::ha(0x000000, 0.45))
                .text_size(theme.s(10.5));
            for line in self.player.logs.iter().rev().take(20) {
                logs = logs.child(
                    div()
                        .text_color(crate::ui::ha(0xffffff, 0.8))
                        .child(line.clone()),
                );
            }
            panel = panel.child(logs);
        }
        crate::ui::fade_in("player-debug-enter", panel, 140).into_any_element()
    }
}

fn section_label(theme: &crate::theme::Theme, label: &str) -> AnyElement {
    div()
        .text_size(theme.s(11.0))
        .font_weight(FontWeight(600.0))
        .text_color(theme.label_3)
        .child(label.to_owned())
        .into_any_element()
}

fn pill_button(
    theme: &crate::theme::Theme,
    id: impl Into<SharedString>,
    icon: Icon,
    label: &str,
) -> crate::ui::effects::MotionElement<gpui::Stateful<gpui::Div>> {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(theme.s(6.0))
        .h(theme.s(36.0))
        .px(theme.s(14.0))
        .rounded_full()
        .text_size(theme.s(12.5))
        .font_weight(FontWeight(600.0))
        .text_color(crate::ui::ha(0xffffff, 0.85))
        .cursor(CursorStyle::PointingHand)
        .motion_hover(|s| {
            s.bg(crate::ui::ha(0xffffff, 0.14))
                .text_color(gpui::white())
        })
        .child(icon.el(14.0 * theme.scale, gpui::white(), false))
        .child(label.to_owned())
}

fn seek_button(
    theme: &crate::theme::Theme,
    id: impl Into<SharedString>,
    icon: Icon,
    cx: &mut Context<NeoApp>,
    delta: f64,
) -> crate::ui::effects::MotionElement<gpui::Stateful<gpui::Div>> {
    div()
        .id(id.into())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(theme.s(1.0))
        .size(theme.s(36.0))
        .rounded_full()
        .text_color(crate::ui::ha(0xffffff, 0.8))
        .cursor(CursorStyle::PointingHand)
        .motion_hover(|s| {
            s.bg(crate::ui::ha(0xffffff, 0.14))
                .text_color(gpui::white())
        })
        .on_click(cx.listener(move |this, _, _, cx| this.seek_relative(delta, cx)))
        .child(icon.el(16.0 * theme.scale, gpui::white(), false))
        .child(
            div()
                .text_size(theme.s(8.0))
                .font_weight(FontWeight(700.0))
                .child("10"),
        )
}
