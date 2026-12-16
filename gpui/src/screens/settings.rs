//! 设置：外观、播放、下载、片源、番剧规则与关于。

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::api;
use crate::app::NeoApp;
use crate::state::{self, ModalAction, ModalInfo, ThemeChoice, UI_SCALE_OPTIONS};
use crate::ui::SegmentedOption;
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionPressExt, MotionStateExt};

impl NeoApp {
    pub fn refresh_cache_stats(&mut self, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let stats = crate::backend::cache::stats().await;
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.cache_info =
                    Some((stats.mem_size, stats.disk_size, stats.disk_count));
                cx.notify();
            });
        })
        .detach();
    }

    pub fn clear_cache(&mut self, cx: &mut Context<Self>) {
        if self.settings_state.cache_busy {
            return;
        }
        self.settings_state.cache_busy = true;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            crate::backend::cache::clear().await;
            crate::backend::cache::speed_clear();
            let stats = crate::backend::cache::stats().await;
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.cache_busy = false;
                app.settings_state.cache_info =
                    Some((stats.mem_size, stats.disk_size, stats.disk_count));
                app.toast_success("缓存已清除", cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_anime_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings_state.anime_loading {
            return;
        }
        self.settings_state.anime_loading = true;
        self.settings_state.anime_error = None;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let settings = api::anime::get_settings().await;
            let rules = api::anime::list_rules().await;
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.anime_loading = false;
                match settings {
                    Ok(settings) => {
                        let repo = settings.repo_url.clone();
                        app.settings_state.anime_settings = settings;
                        app.anime_repo_input
                            .update(cx, |input, cx| input.set_value(repo, cx));
                    }
                    Err(err) => app.settings_state.anime_error = Some(err),
                }
                match rules {
                    Ok(rules) => app.settings_state.anime_rules = rules,
                    Err(err) => app.settings_state.anime_error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_anime_rule(&mut self, id: String, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let outcome = api::anime::delete_rule(id.clone()).await;
            let _ = entity.update(cx, |app, cx| {
                match outcome {
                    Ok(()) => {
                        app.settings_state.anime_rules.retain(|r| r.id != id);
                        app.toast_success("已删除", cx);
                    }
                    Err(err) => {
                        let (title, _) = api::anime::describe_error(Some(&err));
                        app.toast_error("无法删除规则", Some(title.to_owned()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn add_custom_source_from_inputs(&mut self, cx: &mut Context<Self>) {
        let name = self.custom_name_input.read(cx).value().trim().to_owned();
        let mut url = self.custom_url_input.read(cx).value().trim().to_owned();
        if name.is_empty() || url.is_empty() {
            self.toast_warning("名称和接口地址都需要填写", cx);
            return;
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            url = format!("https://{url}");
        }
        let url = url.trim_end_matches('/').to_owned();
        if url::Url::parse(&url).is_err() {
            self.toast_warning("接口地址不是有效的网址", cx);
            return;
        }
        self.settings.custom_apis.push(api::ApiSite {
            api: url,
            name,
            detail: None,
            adult: None,
        });
        state::save_settings(&self.settings);
        self.custom_name_input
            .update(cx, |i, cx| i.set_value("", cx));
        self.custom_url_input
            .update(cx, |i, cx| i.set_value("", cx));
        self.toast_success("已添加自定义片源", cx);
        cx.notify();
    }

    pub fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.settings_state.cache_info.is_none() && !self.settings_state.cache_busy {
            self.refresh_cache_stats(cx);
            self.load_anime_settings(cx);
            let folder = api::download_folder();
            self.library.downloads_dir = folder.path;
            self.library.downloads_custom = folder.custom;
        }
        let theme = self.theme.clone();
        let entity = cx.entity();
        let mut page = div().flex().flex_col().w_full();
        page = page.child(div().mb(theme.s(16.0)).child(crate::ui::page_title(
            &theme,
            "设置",
            Some("外观、播放与片源"),
        )));

        // ---- 外观 ----
        let mut appearance: Vec<AnyElement> = Vec::new();
        {
            let entity = entity.clone();
            let current = self.theme_choice;
            appearance.push(
                crate::ui::settings_row(
                    &theme,
                    "主题",
                    None,
                    Some(
                        crate::ui::segmented(
                            &theme,
                            "theme-choice",
                            vec![
                                SegmentedOption {
                                    value: ThemeChoice::Light,
                                    label: "浅色".to_owned(),
                                },
                                SegmentedOption {
                                    value: ThemeChoice::Dark,
                                    label: "深色".to_owned(),
                                },
                                SegmentedOption {
                                    value: ThemeChoice::System,
                                    label: "跟随系统".to_owned(),
                                },
                            ],
                            current,
                            move |value, _, app| {
                                let _ = entity.update(app, |this, cx| {
                                    this.theme_choice = value;
                                    state::save_theme_choice(value);
                                    this.theme = state::resolve_theme(
                                        value,
                                        this.system_dark,
                                        this.settings.ui_scale,
                                    );
                                    cx.notify();
                                });
                            },
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
            let scale = self.settings.ui_scale;
            let scale_label = UI_SCALE_OPTIONS
                .iter()
                .find(|(v, _)| (*v - scale).abs() < 0.001)
                .map(|(_, l)| (*l).to_owned())
                .unwrap_or_else(|| format!("{}%", (scale * 100.0).round()));
            let scale_options: Vec<(String, String)> = UI_SCALE_OPTIONS
                .iter()
                .map(|(v, l)| (v.to_string(), (*l).to_owned()))
                .collect();
            appearance.push(
                crate::ui::settings_row(
                    &theme,
                    "界面缩放",
                    Some("按比例放大文字、控件与间距，适合平板与远距离观看"),
                    Some(self.select_control(
                        &theme,
                        "ui-scale",
                        "界面缩放",
                        &scale_label,
                        scale_options,
                        &format!("{scale}"),
                        crate::app::SelectKind::UiScale,
                        cx,
                    )),
                )
                .into_any_element(),
            );
        }
        if cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        )) {
            let entity = entity.clone();
            let enabled = self.settings.use_system_decorations;
            appearance.push(
                crate::ui::settings_row(
                    &theme,
                    "系统窗口装饰",
                    Some("使用系统标题栏与窗口按钮，并隐藏左上角自绘的红绿灯"),
                    Some(
                        crate::ui::switch(
                            &theme,
                            "system-decorations",
                            enabled,
                            "系统窗口装饰",
                            move |value, window, app| {
                                window.request_decorations(if value {
                                    gpui::WindowDecorations::Server
                                } else {
                                    gpui::WindowDecorations::Client
                                });
                                let _ = entity.update(app, |this, cx| {
                                    this.settings.use_system_decorations = value;
                                    state::save_settings(&this.settings);
                                    this.toast_success(
                                        if value {
                                            "已启用系统窗口装饰"
                                        } else {
                                            "已使用应用内窗口控件"
                                        },
                                        cx,
                                    );
                                    cx.notify();
                                });
                            },
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        {
            let entity = entity.clone();
            let effects = self.settings.reduce_effects.clone();
            appearance.push(
                crate::ui::settings_row(
                    &theme,
                    "视觉效果",
                    Some("精简会关闭透明材质与页面转场，Linux 下明显更流畅"),
                    Some(
                        crate::ui::segmented(
                            &theme,
                            "effects-profile",
                            vec![
                                SegmentedOption {
                                    value: "auto".to_owned(),
                                    label: "自动".to_owned(),
                                },
                                SegmentedOption {
                                    value: "on".to_owned(),
                                    label: "精简".to_owned(),
                                },
                                SegmentedOption {
                                    value: "off".to_owned(),
                                    label: "完整".to_owned(),
                                },
                            ],
                            effects,
                            move |value, _, app| {
                                let _ = entity.update(app, |this, cx| {
                                    this.settings.reduce_effects = value;
                                    state::save_settings(&this.settings);
                                    cx.notify();
                                });
                            },
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        page = page.child(crate::ui::settings_group(&theme, "外观", appearance));

        // ---- 播放 ----
        let mut playback: Vec<AnyElement> = Vec::new();
        macro_rules! switch_row {
            ($label:expr, $desc:expr, $id:expr, $field:ident) => {{
                let entity = entity.clone();
                let checked = self.settings.$field;
                playback.push(
                    crate::ui::settings_row(
                        &theme,
                        $label,
                        Some($desc),
                        Some(
                            crate::ui::switch(
                                &theme,
                                $id,
                                checked,
                                $label,
                                move |value, _, app| {
                                    let _ = entity.update(app, |this, cx| {
                                        this.settings.$field = value;
                                        state::save_settings(&this.settings);
                                        cx.notify();
                                    });
                                },
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element(),
                );
            }};
        }
        switch_row!(
            "自动播放",
            "打开影片后立即开始播放",
            "autoplay",
            autoplay_enabled
        );
        switch_row!(
            "自动连播",
            "一集结束后接着播放下一集",
            "autoplay-next",
            autoplay_next_episode
        );
        {
            let entity = entity.clone();
            let fit = self.settings.fit.clone();
            playback.push(
                crate::ui::settings_row(
                    &theme,
                    "画面",
                    Some("适应不裁边，裁切裁边，拉伸变形"),
                    Some(
                        crate::ui::segmented(
                            &theme,
                            "fit-mode",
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
                                let _ = entity.update(app, |this, cx| {
                                    this.settings.fit = value;
                                    if let Some(mpv) = this.player.mpv.as_ref() {
                                        mpv.set_fit(&this.settings.fit);
                                    }
                                    state::save_settings(&this.settings);
                                    cx.notify();
                                });
                            },
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        switch_row!(
            "广告过滤",
            "播放列表中的广告片段会被跳过",
            "ad-filter",
            ad_filtering_enabled
        );
        switch_row!(
            "内容过滤",
            "隐藏搜索结果中的成人内容",
            "yellow-filter",
            yellow_filter_enabled
        );
        switch_row!(
            "解说过滤",
            "跳过预告片、解说与片段类结果",
            "commentary-filter",
            commentary_filter_enabled
        );
        {
            let mb = self.settings.preloader_cache_size_mb;
            let label = format!("{mb} MB");
            let options: Vec<(String, String)> = [128u64, 256, 512, 1024]
                .into_iter()
                .map(|v| (v.to_string(), format!("{v} MB")))
                .collect();
            playback.push(
                crate::ui::settings_row(
                    &theme,
                    "缓存上限",
                    Some("预取片段占用的内存上限"),
                    Some(self.select_control(
                        &theme,
                        "cache-size",
                        "缓存上限",
                        &label,
                        options,
                        &mb.to_string(),
                        crate::app::SelectKind::CacheSize,
                        cx,
                    )),
                )
                .into_any_element(),
            );
        }
        {
            let workers = self.settings.preloader_worker_count;
            let options: Vec<(String, String)> = [2usize, 4, 6, 8, 12]
                .into_iter()
                .map(|v| (v.to_string(), v.to_string()))
                .collect();
            playback.push(
                crate::ui::settings_row(
                    &theme,
                    "预加载线程",
                    Some("同时预取片段的并发数"),
                    Some(self.select_control(
                        &theme,
                        "preload-workers",
                        "预加载线程",
                        &workers.to_string(),
                        options,
                        &workers.to_string(),
                        crate::app::SelectKind::Workers,
                        cx,
                    )),
                )
                .into_any_element(),
            );
        }
        {
            let entity = entity.clone();
            let info = self.settings_state.cache_info;
            let desc = match info {
                Some((mem, disk, count)) => format!(
                    "{} 内存 · {} 磁盘（{} 项）",
                    api::format_bytes(mem as u64),
                    api::format_bytes(disk as u64),
                    count
                ),
                None => "正在读取缓存信息…".to_owned(),
            };
            let busy = self.settings_state.cache_busy;
            playback.push(
                crate::ui::settings_row(
                    &theme,
                    "缓存占用",
                    Some(&desc),
                    Some(
                        div()
                            .id("clear-cache")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(theme.s(28.0))
                            .px(theme.s(10.0))
                            .rounded(theme.s(7.0))
                            .bg(theme.fill)
                            .text_size(theme.s(11.5))
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label)
                            .opacity(if busy { 0.42 } else { 1.0 })
                            .motion_press(move |s| if busy { s } else { s.opacity(0.86) })
                            .cursor(if busy {
                                CursorStyle::Arrow
                            } else {
                                CursorStyle::PointingHand
                            })
                            .motion_hover(move |s| if busy { s } else { s.bg(theme.fill_2) })
                            .on_click(move |_, _, app| {
                                let entity = entity.clone();
                                let _ = entity.update(app, |this, cx| this.clear_cache(cx));
                            })
                            .child("清除")
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        page = page.child(crate::ui::settings_group(&theme, "播放", playback));

        // ---- 下载 ----
        let mut downloads: Vec<AnyElement> = Vec::new();
        {
            let folder = self.library.downloads_dir.clone();
            let custom = self.library.downloads_custom;
            let editing = self.settings_state.editing_folder;
            let entity = entity.clone();
            let trailing = if editing {
                let entity_save = entity.clone();
                let entity_cancel = entity.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(theme.s(6.0))
                    .w(theme.s(320.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(self.folder_input.clone().into_any_element()),
                    )
                    .child(
                        div()
                            .id("folder-save")
                            .flex()
                            .items_center()
                            .h(theme.s(28.0))
                            .px(theme.s(10.0))
                            .rounded(theme.s(7.0))
                            .bg(theme.accent)
                            .text_color(theme.accent_label)
                            .text_size(theme.footnote())
                            .font_weight(FontWeight(500.0))
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(move |_, _, app| {
                                let _ = entity_save.update(app, |this, cx| {
                                    let path = this.folder_input.read(cx).value().trim().to_owned();
                                    match api::set_download_directory(if path.is_empty() {
                                        None
                                    } else {
                                        Some(path.as_str())
                                    }) {
                                        Ok(folder) => {
                                            this.library.downloads_dir = folder;
                                            this.library.downloads_custom =
                                                !this.library.downloads_dir.is_empty()
                                                    && api::download_folder().custom;
                                            this.settings_state.editing_folder = false;
                                            this.toast_success("下载位置已更新", cx);
                                        }
                                        Err(err) => {
                                            this.toast_error("无法设置下载位置", Some(err), cx)
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .child("保存"),
                    )
                    .child(
                        div()
                            .id("folder-cancel")
                            .flex()
                            .items_center()
                            .h(theme.s(28.0))
                            .px(theme.s(8.0))
                            .rounded(theme.s(7.0))
                            .text_size(theme.footnote())
                            .text_color(theme.label_2)
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(move |_, _, app| {
                                let _ = entity_cancel.update(app, |this, cx| {
                                    this.settings_state.editing_folder = false;
                                    cx.notify();
                                });
                            })
                            .child("取消"),
                    )
                    .into_any_element()
            } else {
                let entity_default = entity.clone();
                let mut group = div().flex().items_center().gap(theme.s(6.0));
                if custom {
                    group = group.child(
                        div()
                            .id("folder-default")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(theme.s(28.0))
                            .px(theme.s(8.0))
                            .rounded(theme.s(7.0))
                            .text_size(theme.s(11.5))
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                            .on_click(move |_, _, app| {
                                let _ = entity_default.update(app, |this, cx| {
                                    match api::set_download_directory(None) {
                                        Ok(folder) => {
                                            this.library.downloads_dir = folder;
                                            this.library.downloads_custom = false;
                                            this.toast_success("已恢复默认下载位置", cx);
                                        }
                                        Err(err) => {
                                            this.toast_error("无法恢复默认下载位置", Some(err), cx)
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .child("默认"),
                    );
                }
                let entity_edit = entity.clone();
                group = group.child(
                    div()
                        .id("folder-change")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(theme.s(28.0))
                        .px(theme.s(10.0))
                        .rounded(theme.s(7.0))
                        .bg(theme.fill)
                        .text_size(theme.s(11.5))
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label)
                        .motion_press(|s| s.opacity(0.86))
                        .cursor(CursorStyle::PointingHand)
                        .motion_hover(|s| s.bg(theme.fill_2))
                        .on_click(move |_, _, app| {
                            let _ = entity_edit.update(app, |this, cx| {
                                this.folder_input.update(cx, |input, cx| {
                                    input.set_value(this.library.downloads_dir.clone(), cx)
                                });
                                this.settings_state.editing_folder = true;
                                cx.notify();
                            });
                        })
                        .child("更改…"),
                );
                group.into_any_element()
            };
            downloads.push(
                crate::ui::settings_row(
                    &theme,
                    "保存位置",
                    Some(if folder.is_empty() {
                        "正在读取下载位置…"
                    } else {
                        &folder
                    }),
                    Some(trailing),
                )
                .into_any_element(),
            );
            downloads.push(
                crate::ui::settings_row(
                    &theme,
                    "已下载的文件",
                    Some("改到新文件夹只影响之后的下载；已完成的文件留在原来的位置，仍会出现在下载列表里"),
                    None,
                )
                .into_any_element(),
            );
        }
        page = page.child(crate::ui::settings_group(&theme, "下载", downloads));

        // ---- 片源 ----
        let mut sources: Vec<AnyElement> = Vec::new();
        for (key, site) in api::builtin_apis() {
            let selected = self.settings.is_api_selected(&key);
            let entity = entity.clone();
            let key_clone = key.clone();
            let desc = site
                .api
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .to_owned();
            sources.push(
                crate::ui::settings_row(
                    &theme,
                    &site.name,
                    Some(&desc),
                    Some(
                        crate::ui::switch(
                            &theme,
                            SharedString::from(format!("api-{key}")),
                            selected,
                            site.name.clone(),
                            move |value, _, app| {
                                let key = key_clone.clone();
                                let _ = entity.update(app, |this, cx| {
                                    let mut apis = this.settings.selected_apis();
                                    if value {
                                        if !apis.contains(&key) {
                                            apis.push(key.clone());
                                        }
                                    } else {
                                        apis.retain(|k| k != &key);
                                    }
                                    this.settings.selected_apis = Some(apis);
                                    state::save_settings(&this.settings);
                                    cx.notify();
                                });
                            },
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        page = page.child(crate::ui::settings_group(&theme, "片源", sources));

        // ---- 自定义片源 ----
        let mut custom_rows: Vec<AnyElement> = Vec::new();
        for (index, site) in self.settings.custom_apis.clone().into_iter().enumerate() {
            let entity = entity.clone();
            let name = site.name.clone();
            custom_rows.push(
                crate::ui::settings_row(
                    &theme,
                    &site.name,
                    Some(&site.api),
                    Some(
                        div()
                            .id(SharedString::from(format!("custom-del-{index}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.s(28.0))
                            .rounded(theme.s(8.0))
                            .bg(theme.fill)
                            .text_color(theme.label_2)
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.text_color(theme.bad_text))
                            .on_click(move |_, _, app| {
                                let name = name.clone();
                                let _ = entity.update(app, |this, cx| {
                                    this.show_modal(
                                        ModalInfo {
                                            title: format!("删除自定义片源「{name}」"),
                                            content: "删除后需要重新填写接口地址才能再次使用。"
                                                .to_owned(),
                                            confirm_text: Some("删除片源".to_owned()),
                                            cancel_text: Some("取消".to_owned()),
                                            action: ModalAction::RemoveCustomApi(
                                                index,
                                                name.clone(),
                                            ),
                                        },
                                        cx,
                                    );
                                });
                            })
                            .child(Icon::Trash.el(12.0 * theme.scale, theme.label_2, false))
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        {
            let entity = entity.clone();
            custom_rows.push(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(theme.s(12.0))
                    .px(theme.s(16.0))
                    .pt(theme.s(12.0))
                    .pb(theme.s(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.s(4.0))
                            .w(theme.s(176.0))
                            .child(
                                div()
                                    .text_size(theme.footnote())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label_2)
                                    .child("片源名称"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .h(theme.s(32.0))
                                    .rounded(theme.s(8.0))
                                    .bg(theme.fill)
                                    .border_1()
                                    .border_color(theme.sep_strong)
                                    .child(self.custom_name_input.clone().into_any_element()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.s(4.0))
                            .flex_1()
                            .min_w(theme.s(240.0))
                            .child(
                                div()
                                    .text_size(theme.footnote())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label_2)
                                    .child("接口地址"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .h(theme.s(32.0))
                                    .rounded(theme.s(8.0))
                                    .bg(theme.fill)
                                    .border_1()
                                    .border_color(theme.sep_strong)
                                    .child(self.custom_url_input.clone().into_any_element()),
                            ),
                    )
                    .child(
                        div()
                            .id("custom-add")
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(theme.s(6.0))
                            .h(theme.s(32.0))
                            .px(theme.s(14.0))
                            .rounded(theme.s(8.0))
                            .bg(theme.accent)
                            .text_color(theme.accent_label)
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(600.0))
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.opacity(0.93))
                            .on_click(move |_, _, app| {
                                let entity = entity.clone();
                                let _ = entity.update(app, |this, cx| {
                                    this.add_custom_source_from_inputs(cx);
                                });
                            })
                            .child(Icon::Plus.el(11.0 * theme.scale, theme.accent_label, false))
                            .child("添加"),
                    )
                    .into_any_element(),
            );
        }
        page = page.child(crate::ui::settings_group(&theme, "自定义片源", custom_rows));

        // ---- 番剧 ----
        let mut anime_rows: Vec<AnyElement> = Vec::new();
        {
            let rules = self.settings_state.anime_rules.clone();
            let enabled_count = rules.iter().filter(|r| r.enabled).count();
            let entity_shop = entity.clone();
            let entity_manager = entity.clone();
            let rules_desc = if self.settings_state.anime_loading && rules.is_empty() {
                "正在读取已安装的规则…".to_owned()
            } else {
                format!("已安装 {} 条 · 启用 {} 条", rules.len(), enabled_count)
            };
            anime_rows.push(
                crate::ui::settings_row(
                    &theme,
                    "规则",
                    Some(&rules_desc),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.s(6.0))
                            .child(
                                div()
                                    .id("anime-shop-open")
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(6.0))
                                    .h(theme.s(32.0))
                                    .px(theme.s(14.0))
                                    .rounded(theme.s(8.0))
                                    .bg(theme.glass)
                                    .border_1()
                                    .border_color(theme.glass_line)
                                    .text_size(theme.subhead())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label)
                                    .motion_press(|s| s.opacity(0.86))
                                    .cursor(CursorStyle::PointingHand)
                                    .motion_hover(|s| s.bg(theme.glass_strong))
                                    .on_click(move |_, _, app| {
                                        let entity = entity_shop.clone();
                                        let _ =
                                            entity.update(app, |this, cx| this.open_rule_shop(cx));
                                    })
                                    .child(Icon::Store.el(12.0 * theme.scale, theme.label_2, false))
                                    .child("规则库"),
                            )
                            .child(
                                div()
                                    .id("anime-manager-open")
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(6.0))
                                    .h(theme.s(32.0))
                                    .px(theme.s(14.0))
                                    .rounded(theme.s(8.0))
                                    .bg(theme.glass)
                                    .border_1()
                                    .border_color(theme.glass_line)
                                    .text_size(theme.subhead())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label)
                                    .motion_press(|s| s.opacity(0.86))
                                    .cursor(CursorStyle::PointingHand)
                                    .motion_hover(|s| s.bg(theme.glass_strong))
                                    .on_click(move |_, _, app| {
                                        let entity = entity_manager.clone();
                                        let _ = entity
                                            .update(app, |this, cx| this.open_rule_manager(cx));
                                    })
                                    .child(Icon::SlidersHorizontal.el(
                                        12.0 * theme.scale,
                                        theme.label_2,
                                        false,
                                    ))
                                    .child("管理"),
                            )
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );

            let settings = self.settings_state.anime_settings.clone();
            let default_repo =
                "https://raw.githubusercontent.com/Predidit/KazumiRules/main/".to_owned();
            let entity_default_repo = entity.clone();
            let repo_input = self.anime_repo_input.clone();
            let default_repo_label = default_repo.clone();
            anime_rows.push(
                div()
                    .flex()
                    .flex_col()
                    .px(theme.s(16.0))
                    .pt(theme.s(12.0))
                    .pb(theme.s(12.0))
                    .child(
                        div()
                            .text_size(theme.footnote())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .mb(theme.s(4.0))
                            .child("规则仓库"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(theme.s(32.0))
                            .rounded(theme.s(8.0))
                            .bg(theme.fill)
                            .border_1()
                            .border_color(theme.sep_strong)
                            .child(repo_input.into_any_element()),
                    )
                    .child(
                        div()
                            .mt(theme.s(4.0))
                            .text_size(theme.footnote())
                            .text_color(theme.label_3)
                            .child("Kazumi 兼容仓库的 index.json 所在目录"),
                    )
                    .child(
                        div()
                            .mt(theme.s(6.0))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(theme.s(8.0))
                            .gap_y(theme.s(4.0))
                            .child(
                                div()
                                    .id("anime-repo-default")
                                    .flex()
                                    .items_center()
                                    .h(theme.s(28.0))
                                    .px(theme.s(8.0))
                                    .rounded(theme.s(7.0))
                                    .text_size(theme.footnote())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label_2)
                                    .motion_press(|s| s.opacity(0.86))
                                    .cursor(CursorStyle::PointingHand)
                                    .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                                    .on_click(move |_, _, app| {
                                        let repo = default_repo.clone();
                                        let entity = entity_default_repo.clone();
                                        let _ = entity.update(app, |this, cx| {
                                            this.anime_repo_input.update(cx, |input, cx| {
                                                input.set_value(repo.clone(), cx)
                                            });
                                            let mirror =
                                                this.settings_state.anime_settings.mirror.clone();
                                            this.settings_state.anime_settings.repo_url =
                                                repo.clone();
                                            let entity2 = cx.entity().downgrade();
                                            cx.spawn(async move |_this, cx| {
                                                let outcome = api::anime::set_settings(
                                                    Some(repo),
                                                    Some(mirror),
                                                )
                                                .await;
                                                let _ =
                                                    entity2.update(cx, |app, cx| match outcome {
                                                        Ok(()) => app.toast_success("已保存", cx),
                                                        Err(err) => {
                                                            let (title, _) =
                                                                api::anime::describe_error(Some(
                                                                    &err,
                                                                ));
                                                            app.toast_error(
                                                                "无法保存仓库地址",
                                                                Some(title.to_owned()),
                                                                cx,
                                                            );
                                                        }
                                                    });
                                            })
                                            .detach();
                                            cx.notify();
                                        });
                                    })
                                    .child("恢复默认"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .font_family("monospace")
                                    .text_size(theme.s(10.5))
                                    .text_color(theme.label_3)
                                    .child(default_repo_label),
                            ),
                    )
                    .into_any_element(),
            );

            let mirror = settings.mirror.clone();
            let mirror_label = match mirror.as_str() {
                "ghProxy" => "ghProxy",
                "ghfast" => "ghfast",
                _ => "直连",
            };
            let mirror_desc = match mirror.as_str() {
                "ghProxy" => "经 gh-proxy.org 转发",
                "ghfast" => "经 ghfast.top 转发",
                _ => "直接访问 GitHub",
            };
            let mirror_options = vec![
                ("direct".to_owned(), "直连".to_owned()),
                ("ghProxy".to_owned(), "ghProxy".to_owned()),
                ("ghfast".to_owned(), "ghfast".to_owned()),
            ];
            anime_rows.push(
                crate::ui::settings_row(
                    &theme,
                    "下载镜像",
                    Some(mirror_desc),
                    Some(self.select_control(
                        &theme,
                        "anime-mirror",
                        "下载镜像",
                        mirror_label,
                        mirror_options,
                        &mirror,
                        crate::app::SelectKind::AnimeMirror,
                        cx,
                    )),
                )
                .into_any_element(),
            );

            let entity_update = entity.clone();
            let updating = self.settings_state.anime_busy;
            let no_rules = rules.is_empty();
            anime_rows.push(
                crate::ui::settings_row(
                    &theme,
                    "更新全部",
                    Some("从仓库取回每条已安装规则的最新版本"),
                    Some(
                        div()
                            .id("anime-update")
                            .flex()
                            .items_center()
                            .gap(theme.s(6.0))
                            .h(theme.s(32.0))
                            .px(theme.s(14.0))
                            .rounded(theme.s(8.0))
                            .bg(theme.glass)
                            .border_1()
                            .border_color(theme.glass_line)
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label)
                            .opacity(if updating || no_rules { 0.42 } else { 1.0 })
                            .cursor(if updating || no_rules {
                                CursorStyle::Arrow
                            } else {
                                CursorStyle::PointingHand
                            })
                            .motion_hover_with_id("anime-update-hover", move |s| {
                                if updating || no_rules {
                                    s
                                } else {
                                    s.bg(theme.glass_strong)
                                }
                            })
                            .on_click(move |_, _, app| {
                                let entity = entity_update.clone();
                                if updating || no_rules {
                                    return;
                                }
                                let _ = entity.update(app, |this, cx| {
                                    if this.settings_state.anime_busy {
                                        return;
                                    }
                                    this.settings_state.anime_busy = true;
                                    let repo = this.settings_state.anime_settings.repo_url.clone();
                                    let mirror = this.settings_state.anime_settings.mirror.clone();
                                    cx.spawn(async move |this, cx| {
                                        let outcome = api::anime::update_all(
                                            Some(repo.clone()),
                                            Some(mirror),
                                        )
                                        .await;
                                        let rules = api::anime::list_rules().await;
                                        let _ = this.update(cx, |app, cx| {
                                            app.settings_state.anime_busy = false;
                                            match outcome {
                                                Ok(updated) => app.toast_success(
                                                    if updated.is_empty() {
                                                        "规则已是最新".to_owned()
                                                    } else {
                                                        format!("已更新 {} 条规则", updated.len())
                                                    },
                                                    cx,
                                                ),
                                                Err(err) => {
                                                    let (title, _) =
                                                        api::anime::describe_error(Some(&err));
                                                    app.toast_error(
                                                        "无法更新规则",
                                                        Some(title.to_owned()),
                                                        cx,
                                                    );
                                                }
                                            }
                                            if let Ok(rules) = rules {
                                                app.settings_state.anime_rules = rules;
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                    cx.notify();
                                });
                            })
                            .child(if updating {
                                crate::ui::spinner(&theme, 12.0 * theme.scale).into_any_element()
                            } else {
                                Icon::Refresh
                                    .el(12.0 * theme.scale, theme.label_2, false)
                                    .into_any_element()
                            })
                            .child(if updating {
                                "正在更新…".to_owned()
                            } else {
                                "更新全部".to_owned()
                            })
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );

            if self.settings_state.anime_loading && rules.is_empty() {
                for index in 0..2 {
                    let skeleton = div()
                        .px(theme.s(16.0))
                        .py(theme.s(14.0))
                        .child(
                            div()
                                .w(relative(0.33))
                                .h(theme.s(12.0))
                                .rounded_full()
                                .bg(theme.fill),
                        )
                        .child(
                            div()
                                .mt(theme.s(8.0))
                                .w(relative(0.5))
                                .h(theme.s(10.0))
                                .rounded_full()
                                .bg(theme.fill),
                        );
                    anime_rows.push(
                        crate::ui::pulse(
                            SharedString::from(format!("anime-rule-skeleton-{index}")),
                            skeleton,
                            1500,
                        )
                        .into_any_element(),
                    );
                }
            } else if rules.is_empty() {
                if let Some(err) = self.settings_state.anime_error.clone() {
                    let (title, detail) = api::anime::describe_error(Some(&err));
                    let entity_retry = entity.clone();
                    anime_rows.push(
                        div()
                            .flex()
                            .items_start()
                            .gap(theme.s(12.0))
                            .px(theme.s(16.0))
                            .py(theme.s(16.0))
                            .child(Icon::Alert.el(17.0 * theme.scale, theme.bad, false))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_size(theme.body())
                                            .text_color(theme.label)
                                            .child(title.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .mt(theme.s(4.0))
                                            .text_size(theme.s(11.5))
                                            .line_height(relative(1.625))
                                            .text_color(theme.label_3)
                                            .child(detail.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .id("anime-retry")
                                            .mt(theme.s(8.0))
                                            .flex()
                                            .items_center()
                                            .h(theme.s(28.0))
                                            .px(theme.s(12.0))
                                            .rounded(theme.s(8.0))
                                            .bg(theme.glass)
                                            .border_1()
                                            .border_color(theme.glass_line)
                                            .text_size(theme.footnote())
                                            .font_weight(FontWeight(500.0))
                                            .text_color(theme.label)
                                            .motion_press(|s| s.opacity(0.86))
                                            .cursor(CursorStyle::PointingHand)
                                            .on_click(move |_, _, app| {
                                                let _ = entity_retry.update(app, |this, cx| {
                                                    this.load_anime_settings(cx)
                                                });
                                            })
                                            .child("重试"),
                                    ),
                            )
                            .into_any_element(),
                    );
                } else {
                    let entity_shop = entity.clone();
                    anime_rows.push(
                        div()
                            .flex()
                            .flex_col()
                            .px(theme.s(16.0))
                            .py(theme.s(16.0))
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(theme.s(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(theme.s(36.0))
                                            .rounded_full()
                                            .bg(theme.fill_2)
                                            .text_color(theme.label_2)
                                            .child(Icon::Store.el(
                                                17.0 * theme.scale,
                                                theme.label_2,
                                                false,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .text_size(theme.body())
                                                    .text_color(theme.label)
                                                    .child("还没有安装番剧规则"),
                                            )
                                            .child(
                                                div()
                                                    .mt(theme.s(4.0))
                                                    .text_size(theme.s(11.5))
                                                    .line_height(relative(1.625))
                                                    .text_color(theme.label_3)
                                                    .child("一条番剧规则指向一个站点：它决定去哪里搜索、怎么解析剧集和播放地址。"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .mt(theme.s(12.0))
                                    .ml(theme.s(48.0))
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(theme.s(8.0))
                                    .child(
                                        div()
                                            .id("anime-shop-empty")
                                            .flex()
                                            .items_center()
                                            .gap(theme.s(6.0))
                                            .h(theme.s(32.0))
                                            .px(theme.s(14.0))
                                            .rounded(theme.s(8.0))
                                            .bg(theme.accent)
                                            .text_color(theme.accent_label)
                                            .text_size(theme.subhead())
                                            .font_weight(FontWeight(500.0))
                                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                                            .on_click(move |_, _, app| {
                                                let _ = entity_shop.update(app, |this, cx| {
                                                    this.open_rule_shop(cx)
                                                });
                                            })
                                            .child(Icon::Store.el(
                                                12.0 * theme.scale,
                                                theme.accent_label,
                                                true,
                                            ))
                                            .child("从规则库安装"),
                                    )
                                    .child(
                                        div()
                                            .id("anime-import-empty")
                                            .flex()
                                            .items_center()
                                            .h(theme.s(32.0))
                                            .px(theme.s(14.0))
                                            .rounded(theme.s(8.0))
                                            .bg(theme.glass)
                                            .border_1()
                                            .border_color(theme.glass_line)
                                            .text_size(theme.subhead())
                                            .font_weight(FontWeight(500.0))
                                            .text_color(theme.label)
                                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                                            .on_click({
                                                let entity_import = entity.clone();
                                                move |_, _, app| {
                                                    let _ = entity_import.update(app, |this, cx| {
                                                        this.open_rule_manager_import(cx)
                                                    });
                                                }
                                            })
                                            .child("导入 JSON"),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            } else {
                for entry in rules {
                    let entity = entity.clone();
                    let id = entry.id.clone();
                    let name = entry.rule.name.clone();
                    let desc = format!(
                        "v{} · {}",
                        if entry.rule.version.is_empty() {
                            "?"
                        } else {
                            entry.rule.version.as_str()
                        },
                        entry.source_repo.as_deref().unwrap_or("本地导入")
                    );
                    let enabled = entry.enabled;
                    let entity_del = entity.clone();
                    let id_del = id.clone();
                    let name_del = name.clone();
                    let busy = updating;
                    anime_rows.push(
                        crate::ui::settings_row(
                            &theme,
                            &name,
                            Some(&desc),
                            Some(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(6.0))
                                    .children(busy.then(|| {
                                        crate::ui::spinner(&theme, 14.0 * theme.scale)
                                            .into_any_element()
                                    }))
                                    .child(
                                        crate::ui::switch(
                                            &theme,
                                            SharedString::from(format!("anime-rule-{id}")),
                                            enabled,
                                            format!("启用 {name}"),
                                            move |value, _, app| {
                                                let id = id.clone();
                                                let _ = entity.update(app, |_this, cx| {
                                                    let entity2 = cx.entity().downgrade();
                                                    cx.spawn(async move |_this, cx| {
                                                        let outcome = api::anime::set_rule_enabled(
                                                            id.clone(),
                                                            value,
                                                        )
                                                        .await;
                                                        let _ = entity2.update(cx, |app, cx| {
                                                            match outcome {
                                                                Ok(saved) => {
                                                                    if let Some(rule) = app
                                                                        .settings_state
                                                                        .anime_rules
                                                                        .iter_mut()
                                                                        .find(|r| r.id == id)
                                                                    {
                                                                        *rule = saved;
                                                                    }
                                                                }
                                                                Err(err) => {
                                                                    let (title, _) =
                                                                        api::anime::describe_error(Some(&err));
                                                                    app.toast_error(
                                                                        "无法切换规则",
                                                                        Some(title.to_owned()),
                                                                        cx,
                                                                    );
                                                                }
                                                            }
                                                            cx.notify();
                                                        });
                                                    })
                                                    .detach();
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .into_any_element(),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "anime-rule-del-{id_del}"
                                            )))
                                            .flex()
                                            .items_center()
                                            .gap(theme.s(4.0))
                                            .h(theme.s(28.0))
                                            .px(theme.s(8.0))
                                            .rounded_full()
                                            .text_size(theme.footnote())
                                            .font_weight(FontWeight(500.0))
                                            .text_color(theme.label_2)
                                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                                            .motion_hover(|s| s.bg(theme.fill).text_color(theme.bad))
                                            .on_click(move |_, _, app| {
                                                let id = id_del.clone();
                                                let name = name_del.clone();
                                                let _ = entity_del.update(app, |this, cx| {
                                                    this.show_modal(
                                                        ModalInfo {
                                                            title: format!("删除「{name}」？"),
                                                            content: "规则文件会从本地移除，随时可以从规则库重新安装。".to_owned(),
                                                            confirm_text: Some("删除".to_owned()),
                                                            cancel_text: Some("取消".to_owned()),
                                                            action: ModalAction::DeleteAnimeRule(id.clone()),
                                                        },
                                                        cx,
                                                    );
                                                });
                                            })
                                            .child(Icon::Trash.el(
                                                12.0 * theme.scale,
                                                theme.label_2,
                                                false,
                                            ))
                                            .child("删除"),
                                    )
                                    .into_any_element(),
                            ),
                        )
                        .into_any_element(),
                    );
                }
            }
        }
        page = page.child(crate::ui::settings_group(&theme, "番剧", anime_rows));

        // ---- 关于 ----
        let mut about: Vec<AnyElement> = Vec::new();
        about.push(
            crate::ui::settings_row(
                &theme,
                "NeoTV",
                Some("免费、无账号的在线视频搜索与播放客户端"),
                Some(
                    div()
                        .text_size(theme.footnote())
                        .text_color(theme.label_3)
                        .child(api::APP_VERSION.to_owned())
                        .into_any_element(),
                ),
            )
            .into_any_element(),
        );
        {
            let entity = entity.clone();
            about.push(
                crate::ui::settings_row(
                    &theme,
                    "开源项目",
                    Some("github.com/wqLouis/NeoTV"),
                    Some(
                        div()
                            .id("about-open-github")
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(theme.s(8.0))
                            .py(theme.s(2.0))
                            .rounded(theme.s(5.0))
                            .border_1()
                            .border_color(theme.sep_strong)
                            .bg(theme.fill)
                            .text_size(theme.footnote())
                            .text_color(theme.label_2)
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.text_color(theme.label))
                            .on_click(move |_, _, app| {
                                let _ = entity.update(app, |this, cx| {
                                    if !open_url("https://github.com/wqLouis/NeoTV") {
                                        this.toast_error(
                                            "无法打开链接",
                                            Some("https://github.com/wqLouis/NeoTV".to_owned()),
                                            cx,
                                        );
                                    }
                                });
                            })
                            .child("打开")
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        about.push(
            crate::ui::settings_row(
                &theme,
                "内容来源",
                Some("视频来自第三方接口，本应用不存储任何影片"),
                Some(
                    div()
                        .text_size(theme.footnote())
                        .text_color(theme.label_3)
                        .child("开源声明")
                        .into_any_element(),
                ),
            )
            .into_any_element(),
        );
        {
            let entity = entity.clone();
            about.push(
                div()
                    .id("reset-settings")
                    .flex()
                    .items_center()
                    .w_full()
                    .px(theme.s(16.0))
                    .py(theme.s(10.0))
                    .rounded_b(theme.s(16.0))
                    .text_size(theme.subhead())
                    .text_color(theme.bad_text)
                    .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.bg({
                        let mut c = theme.fill;
                        c.a *= 0.5;
                        c
                    }))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.show_modal(
                                ModalInfo {
                                    title: "恢复默认设置？".to_owned(),
                                    content: "主题、片源选择和播放偏好都会回到初始状态。收藏与观看记录不会被删除。".to_owned(),
                                    confirm_text: Some("恢复默认".to_owned()),
                                    cancel_text: Some("取消".to_owned()),
                                    action: ModalAction::ResetSettings,
                                },
                                cx,
                            );
                        });
                    })
                    .child("恢复默认设置")
                    .into_any_element(),
            );
        }
        page = page.child(crate::ui::settings_group(&theme, "关于", about));

        page.into_any_element()
    }

    fn select_control(
        &self,
        theme: &crate::theme::Theme,
        id: &str,
        label: &str,
        current_label: &str,
        options: Vec<(String, String)>,
        current: &str,
        kind: crate::app::SelectKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity();
        let current_owned = current.to_owned();
        let bounds_cell: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>> =
            std::rc::Rc::new(std::cell::Cell::new(None));
        let prepaint_cell = bounds_cell.clone();
        let click_cell = bounds_cell.clone();
        let scale = theme.scale;
        let trigger_width =
            (12.0 + 8.0 + 6.0 + 9.0 + estimate_text_width(current_label, 12.0)) * scale;
        div()
            .id(SharedString::from(format!("select-{id}")))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(theme.s(6.0))
            .h(theme.s(28.0))
            .pl(theme.s(12.0))
            .pr(theme.s(8.0))
            .rounded_full()
            .bg(theme.fill)
            .border_1()
            .border_color(theme.sep_strong)
            .aria_label(label.to_owned())
            .text_size(theme.subhead())
            .text_color(theme.label)
            .motion_press(|s| s.opacity(0.86))
            .cursor(CursorStyle::PointingHand)
            .motion_hover(|s| s.bg(theme.fill_2))
            .child(
                gpui::canvas(
                    move |bounds, _, _| prepaint_cell.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_click(move |event: &gpui::ClickEvent, _, app| {
                let position = event.position();
                let (trigger_left, trigger_top, trigger_bottom, trigger_width) =
                    match click_cell.get() {
                        Some(bounds) => (
                            f32::from(bounds.origin.x),
                            f32::from(bounds.origin.y),
                            f32::from(bounds.bottom()),
                            f32::from(bounds.size.width),
                        ),
                        None => {
                            let x = f32::from(position.x);
                            let y = f32::from(position.y);
                            (
                                x - trigger_width / 2.0,
                                y - 14.0 * scale,
                                y + 14.0 * scale,
                                trigger_width,
                            )
                        }
                    };
                let options = options.clone();
                let current = current_owned.clone();
                let kind = kind.clone();
                let _ = entity.update(app, |this, cx| {
                    this.settings_state.open_select = Some(crate::app::SelectOverlay {
                        kind,
                        closing: false,
                        trigger_left,
                        trigger_top,
                        trigger_bottom,
                        trigger_width,
                        options,
                        current,
                    });
                    cx.notify();
                });
            })
            .child(div().truncate().child(current_label.to_owned()))
            .child(Icon::CaretDown.el(9.0 * theme.scale, theme.label_3, true))
            .into_any_element()
    }

    pub fn render_select_overlay(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(overlay) = self.settings_state.open_select.clone() else {
            return div().into_any_element();
        };
        let theme = self.theme.clone();
        let max_label_width = overlay
            .options
            .iter()
            .map(|(_, label)| estimate_text_width(label, 13.0))
            .fold(0.0_f32, f32::max);
        let trigger_width = overlay.trigger_width;
        let width_f = (trigger_width.max((47.0 + max_label_width) * theme.scale))
            .clamp(104.0 * theme.scale, 260.0 * theme.scale);
        let width = px(width_f);
        let raw_left = if width_f > trigger_width {
            overlay.trigger_left + trigger_width / 2.0 - width_f / 2.0
        } else {
            overlay.trigger_left
        };
        let left = raw_left.clamp(8.0, (self.width - width_f - 8.0).max(8.0));
        let count = overlay.options.len().max(1) as f32;
        let panel_height = (count * 28.0 + (count - 1.0) * 2.0 + 10.0) * theme.scale;
        let trigger_top = overlay.trigger_top;
        let trigger_bottom = overlay.trigger_bottom;
        let gap = 6.0 * theme.scale;
        let below = trigger_bottom + gap;
        let top_raw = if below + panel_height > self.height - 8.0 {
            trigger_top - panel_height - gap
        } else {
            below
        };
        let top = top_raw.clamp(8.0, (self.height - panel_height - 8.0).max(8.0));
        let entity = cx.entity();
        let mut panel = div()
            .relative()
            .flex()
            .flex_col()
            .gap(theme.s(2.0))
            .p(theme.s(5.0))
            .w(width)
            .rounded(theme.s(12.0))
            .overflow_hidden()
            .bg(theme.bg_elev_2)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone()).inset(),
                gpui::BoxShadow::new(px(0.0), px(10.0), theme.glass_shadow.clone())
                    .blur_radius(theme.s(24.0)),
                gpui::BoxShadow::new(px(0.0), px(28.0), theme.glass_shadow.clone())
                    .blur_radius(theme.s(48.0)),
            ])
            .occlude();
        for (value, label) in overlay.options.clone() {
            let selected = value == overlay.current;
            let kind = overlay.kind.clone();
            let value_owned = value.clone();
            let entity = entity.clone();
            let mut row = div()
                .id(SharedString::from(format!("select-opt-{}-{value}", label)))
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .h(theme.s(28.0))
                .px(theme.s(8.0))
                .rounded(theme.s(8.0))
                .text_size(theme.body())
                .motion_press(|s| s.opacity(0.86))
                .cursor(CursorStyle::PointingHand)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.s(13.0))
                        .child(if selected {
                            Icon::Check
                                .el(11.0 * theme.scale, theme.accent_text, true)
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                )
                .child(div().truncate().child(label))
                .on_click(move |_, _, app| {
                    let value = value_owned.clone();
                    let kind = kind.clone();
                    let _ = entity.update(app, |this, cx| {
                        this.choose_select(kind.clone(), value.clone(), cx);
                        this.close_select_overlay(cx);
                    });
                });
            row = if selected {
                let mut bg = theme.fill;
                bg.a *= 0.7;
                row.bg(bg).text_color(theme.accent_text)
            } else {
                row.text_color(theme.label)
                    .motion_hover(|s| s.bg(theme.accent).text_color(theme.accent_label))
            };
            panel = panel.child(row);
        }
        let closing = overlay.closing;
        let backdrop = div()
            .id("select-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_select_overlay(cx)),
            );
        let panel = if closing {
            crate::ui::effects::menu_exit("select-menu-exit", panel).into_any_element()
        } else {
            crate::ui::effects::menu_enter("select-menu-enter", panel).into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(backdrop)
            .child(div().absolute().left(px(left)).top(px(top)).child(panel))
            .into_any_element()
    }

    pub fn choose_select(
        &mut self,
        kind: crate::app::SelectKind,
        value: String,
        cx: &mut Context<Self>,
    ) {
        match kind {
            crate::app::SelectKind::UiScale => {
                let parsed = value.parse::<f32>().unwrap_or(1.0);
                self.settings.ui_scale = state::clamp_ui_scale(parsed);
                self.apply_settings(cx);
            }
            crate::app::SelectKind::CacheSize => {
                let mb = value.parse::<u64>().unwrap_or(512);
                self.settings.preloader_cache_size_mb = mb;
                crate::backend::media::preloader::PRELOADER.set_max_cache_size(mb * 1024 * 1024);
                state::save_settings(&self.settings);
            }
            crate::app::SelectKind::Workers => {
                let count = value.parse::<usize>().unwrap_or(6);
                self.settings.preloader_worker_count = count;
                crate::backend::media::preloader::PRELOADER.set_worker_count(count);
                state::save_settings(&self.settings);
            }
            crate::app::SelectKind::AnimeMirror => {
                let previous = self.settings_state.anime_settings.mirror.clone();
                if previous == value {
                    cx.notify();
                    return;
                }
                self.settings_state.anime_settings.mirror = value.clone();
                let repo = self.settings_state.anime_settings.repo_url.clone();
                let entity = cx.entity().downgrade();
                cx.spawn(async move |_this, cx| {
                    let outcome = api::anime::set_settings(Some(repo), Some(value.clone())).await;
                    let _ = entity.update(cx, |app, cx| match outcome {
                        Ok(()) => app.toast_success("已保存", cx),
                        Err(err) => {
                            app.settings_state.anime_settings.mirror = previous;
                            let (title, _) = api::anime::describe_error(Some(&err));
                            app.toast_error("无法保存下载镜像", Some(title.to_owned()), cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub fn open_rule_manager(&mut self, cx: &mut Context<Self>) {
        self.settings_state.manager_open = true;
        self.settings_state.manager_closing = false;
        self.settings_state.manager_json_mode = "none".to_owned();
        self.settings_state.manager_json_error = None;
        self.settings_state.manager_busy_id = None;
        self.settings_state.manager_copied = false;
        self.rule_json_input
            .update(cx, |input, cx| input.set_value("", cx));
        if self.settings_state.anime_rules.is_empty() && !self.settings_state.anime_loading {
            self.load_anime_settings(cx);
        }
        cx.notify();
    }

    pub fn open_rule_manager_import(&mut self, cx: &mut Context<Self>) {
        self.open_rule_manager(cx);
        self.settings_state.manager_json_mode = "import".to_owned();
        cx.notify();
    }

    pub fn manager_open_import(&mut self, cx: &mut Context<Self>) {
        self.settings_state.manager_json_mode = "import".to_owned();
        self.settings_state.manager_json_error = None;
        self.settings_state.manager_copied = false;
        self.rule_json_input
            .update(cx, |input, cx| input.set_value("", cx));
        cx.notify();
    }

    pub fn manager_export(
        &mut self,
        ids: Option<Vec<String>>,
        busy_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.settings_state.manager_json_busy {
            return;
        }
        self.settings_state.manager_json_busy = true;
        self.settings_state.manager_json_error = None;
        self.settings_state.manager_json_mode = "export".to_owned();
        self.settings_state.manager_copied = false;
        self.settings_state.manager_busy_id = busy_id;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let outcome = api::anime::export_rules(ids).await;
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.manager_json_busy = false;
                app.settings_state.manager_busy_id = None;
                match outcome {
                    Ok(json) => {
                        app.settings_state.manager_json_error = None;
                        app.rule_json_input
                            .update(cx, |input, cx| input.set_value(json.clone(), cx));
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(json));
                        app.settings_state.manager_copied = true;
                        app.toast_success("已复制 JSON", cx);
                    }
                    Err(err) => {
                        app.settings_state.manager_json_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn manager_copy_json(&mut self, cx: &mut Context<Self>) {
        let text = self.rule_json_input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.settings_state.manager_copied = true;
        self.toast_success("已复制 JSON", cx);
        cx.notify();
    }

    pub fn manager_import(&mut self, cx: &mut Context<Self>) {
        if self.settings_state.manager_json_busy {
            return;
        }
        let text = self.rule_json_input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.settings_state.manager_json_busy = true;
        self.settings_state.manager_json_error = None;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let outcome = api::anime::import_rules(text).await;
            let rules = api::anime::list_rules().await;
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.manager_json_busy = false;
                match outcome {
                    Ok(saved) => {
                        app.settings_state.manager_json_mode = "none".to_owned();
                        app.rule_json_input
                            .update(cx, |input, cx| input.set_value("", cx));
                        app.settings_state.manager_json_error = None;
                        if let Ok(rules) = rules {
                            app.settings_state.anime_rules = rules;
                        }
                        app.toast_success(
                            if saved.is_empty() {
                                "没有导入任何规则".to_owned()
                            } else {
                                format!("已导入 {} 条规则", saved.len())
                            },
                            cx,
                        );
                    }
                    Err(err) => app.settings_state.manager_json_error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn toggle_anime_rule(&mut self, id: String, value: bool, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let outcome = api::anime::set_rule_enabled(id.clone(), value).await;
            let _ = entity.update(cx, |app, cx| {
                match outcome {
                    Ok(saved) => {
                        if let Some(rule) = app
                            .settings_state
                            .anime_rules
                            .iter_mut()
                            .find(|r| r.id == id)
                        {
                            *rule = saved;
                        }
                    }
                    Err(err) => {
                        let (title, _) = api::anime::describe_error(Some(&err));
                        app.toast_error("无法切换规则", Some(title.to_owned()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_rule_trace(&mut self, rule: api::anime::RuleEntry, cx: &mut Context<Self>) {
        self.settings_state.trace_open = true;
        self.settings_state.trace_closing = false;
        self.settings_state.trace_rule = Some(rule);
        self.settings_state.trace = None;
        self.settings_state.trace_error = None;
        self.settings_state.trace_loading = false;
        self.trace_keyword_input
            .update(cx, |input, cx| input.set_value("", cx));
        cx.notify();
    }

    pub fn run_rule_trace(&mut self, cx: &mut Context<Self>) {
        if self.settings_state.trace_loading {
            return;
        }
        let term = self.trace_keyword_input.read(cx).value().trim().to_owned();
        let Some(rule) = self.settings_state.trace_rule.clone() else {
            return;
        };
        if term.is_empty() {
            return;
        }
        self.settings_state.trace_loading = true;
        self.settings_state.trace_error = None;
        self.settings_state.trace = None;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let outcome = api::anime::trace_rule(rule.id, term).await;
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.trace_loading = false;
                match outcome {
                    Ok(trace) => app.settings_state.trace = Some(trace),
                    Err(err) => app.settings_state.trace_error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn render_rule_manager(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let rules = self.settings_state.anime_rules.clone();
        let enabled = rules.iter().filter(|r| r.enabled).count();
        let mode = self.settings_state.manager_json_mode.clone();
        let busy = self.settings_state.manager_json_busy;
        let error = self.settings_state.manager_json_error.clone();
        let copied = self.settings_state.manager_copied;
        let busy_id = self.settings_state.manager_busy_id.clone();
        let json_text = self.rule_json_input.read(cx).value().to_owned();

        let mut dialog = div()
            .relative()
            .flex()
            .flex_col()
            .w(px((self.width - 48.0 * theme.scale).clamp(340.0, 672.0)))
            .max_h(px((self.height - 64.0 * theme.scale).clamp(340.0, 736.0)))
            .rounded(theme.s(16.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.sep)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(24.0), crate::ui::ha(0x000000, 0.5))
                    .blur_radius(theme.s(60.0)),
            ])
            .overflow_hidden()
            .occlude();

        let import_entity = cx.entity();
        let export_entity = cx.entity();
        let done_entity = cx.entity();
        let export_disabled = busy || rules.is_empty();
        let header = div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_x(theme.s(12.0))
            .gap_y(theme.s(8.0))
            .px(theme.s(20.0))
            .pt(theme.s(16.0))
            .pb(theme.s(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_size(theme.headline())
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label)
                            .child("规则管理"),
                    )
                    .child(
                        div()
                            .mt(theme.s(2.0))
                            .truncate()
                            .text_size(theme.footnote())
                            .text_color(theme.label_3)
                            .child(format!("{enabled} / {} 条规则已启用", rules.len())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(theme.s(4.0))
                    .child(
                        div()
                            .id("manager-import-open")
                            .flex()
                            .items_center()
                            .gap(theme.s(6.0))
                            .h(theme.s(32.0))
                            .px(theme.s(10.0))
                            .rounded_full()
                            .text_size(theme.s(11.5))
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                            .on_click(move |_, _, app| {
                                let _ = import_entity
                                    .update(app, |this, cx| this.manager_open_import(cx));
                            })
                            .child(Icon::Download.el(13.0 * theme.scale, theme.label_2, false))
                            .child("导入"),
                    )
                    .child(
                        div()
                            .id("manager-export-all")
                            .flex()
                            .items_center()
                            .gap(theme.s(6.0))
                            .h(theme.s(32.0))
                            .px(theme.s(10.0))
                            .rounded_full()
                            .text_size(theme.s(11.5))
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .opacity(if export_disabled { 0.42 } else { 1.0 })
                            .cursor(if export_disabled {
                                CursorStyle::Arrow
                            } else {
                                CursorStyle::PointingHand
                            })
                            .motion_hover_with_id("manager-export-all-hover", move |s| {
                                if export_disabled {
                                    s
                                } else {
                                    s.bg(theme.fill).text_color(theme.label)
                                }
                            })
                            .on_click(move |_, _, app| {
                                let _ = export_entity.update(app, |this, cx| {
                                    if this.settings_state.manager_json_busy
                                        || this.settings_state.anime_rules.is_empty()
                                    {
                                        return;
                                    }
                                    this.manager_export(None, None, cx);
                                });
                            })
                            .child(Icon::External.el(13.0 * theme.scale, theme.label_2, false))
                            .child("导出"),
                    )
                    .child(
                        div()
                            .id("manager-done")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(theme.s(32.0))
                            .px(theme.s(16.0))
                            .rounded_full()
                            .bg(theme.accent)
                            .text_size(theme.s(12.5))
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.accent_label)
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .motion_hover(|s| s.opacity(0.93))
                            .on_click(move |_, _, app| {
                                let _ = done_entity.update(app, |this, cx| {
                                    this.close_rule_manager(cx);
                                });
                            })
                            .child("完成"),
                    ),
            );
        dialog = dialog.child(header);

        let mut body = div()
            .id("manager-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(theme.s(20.0))
            .pt(theme.s(4.0))
            .pb(theme.s(20.0));

        if mode != "none" {
            let close_entity = cx.entity();
            let action_entity = cx.entity();
            let mut section = div()
                .flex()
                .flex_col()
                .p(theme.s(12.0))
                .mb(theme.s(16.0))
                .rounded(theme.s(14.0))
                .border_1()
                .border_color({
                    let mut c = theme.sep;
                    c.a *= 0.6;
                    c
                })
                .bg({
                    let mut c = theme.fill;
                    c.a *= 0.4;
                    c
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme.s(8.0))
                        .mb(theme.s(8.0))
                        .child(
                            div()
                                .text_size(theme.subhead())
                                .font_weight(FontWeight(600.0))
                                .text_color(theme.label)
                                .child(if mode == "import" {
                                    "导入规则 JSON"
                                } else {
                                    "规则 JSON"
                                }),
                        )
                        .child(
                            div()
                                .id("manager-json-close")
                                .flex()
                                .items_center()
                                .h(theme.s(28.0))
                                .px(theme.s(8.0))
                                .rounded_full()
                                .text_size(theme.footnote())
                                .font_weight(FontWeight(500.0))
                                .text_color(theme.label_3)
                                .motion_press(|s| s.opacity(0.86))
                                .cursor(CursorStyle::PointingHand)
                                .motion_hover(|s| s.text_color(theme.label))
                                .on_click(move |_, _, app| {
                                    let _ = close_entity.update(app, |this, cx| {
                                        this.settings_state.manager_json_mode = "none".to_owned();
                                        this.settings_state.manager_json_error = None;
                                        cx.notify();
                                    });
                                })
                                .child("关闭"),
                        ),
                );
            if mode == "import" {
                section = section.child(
                    div()
                        .flex()
                        .items_center()
                        .h(theme.s(40.0))
                        .rounded(theme.s(10.0))
                        .bg(theme.fill)
                        .border_1()
                        .border_color(theme.sep_strong)
                        .child(self.rule_json_input.clone().into_any_element()),
                );
            } else {
                section = section.child(
                    div()
                        .id("manager-json-scroll")
                        .h(theme.s(160.0))
                        .w_full()
                        .overflow_y_scroll()
                        .p(theme.s(10.0))
                        .rounded(theme.s(10.0))
                        .bg(theme.fill)
                        .border_1()
                        .border_color(theme.sep_strong)
                        .font_family("monospace")
                        .text_size(theme.footnote())
                        .line_height(relative(1.5))
                        .text_color(theme.label)
                        .child(if json_text.is_empty() {
                            "（空）".to_owned()
                        } else {
                            json_text.clone()
                        }),
                );
            }
            if let Some(err) = error.clone() {
                let (title, detail) = api::anime::describe_error(Some(&err));
                section = section.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(theme.s(8.0))
                        .mt(theme.s(8.0))
                        .child(Icon::Alert.el(13.0 * theme.scale, theme.bad, false))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(theme.s(11.5))
                                        .font_weight(FontWeight(500.0))
                                        .text_color(theme.label)
                                        .child(title.to_owned()),
                                )
                                .child(
                                    div()
                                        .mt(theme.s(2.0))
                                        .text_size(theme.s(10.5))
                                        .line_height(relative(1.625))
                                        .text_color(theme.label_3)
                                        .child(detail.to_owned()),
                                ),
                        ),
                );
            }
            let can_act = if mode == "import" {
                !busy && !json_text.trim().is_empty()
            } else {
                !json_text.is_empty()
            };
            let action_mode = mode.clone();
            let action_label = if mode == "import" {
                if busy { "导入中…" } else { "导入" }
            } else if copied {
                "已复制"
            } else {
                "复制"
            };
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.s(8.0))
                    .mt(theme.s(10.0))
                    .child(
                        div()
                            .id("manager-json-action")
                            .flex()
                            .items_center()
                            .gap(theme.s(6.0))
                            .h(theme.s(36.0))
                            .px(theme.s(16.0))
                            .rounded_full()
                            .bg(theme.bg_elev)
                            .border_1()
                            .border_color(theme.sep)
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label)
                            .opacity(if can_act { 1.0 } else { 0.42 })
                            .cursor(if can_act {
                                CursorStyle::PointingHand
                            } else {
                                CursorStyle::Arrow
                            })
                            .motion_state_with_id("manager-json-mode", mode == "import", move |s| {
                                s.bg(theme.accent)
                                    .border_color(theme.accent)
                                    .text_color(theme.accent_label)
                                    .font_weight(FontWeight(600.0))
                            })
                            .on_click(move |_, _, app| {
                                let _ = action_entity.update(app, |this, cx| {
                                    if action_mode == "import" {
                                        this.manager_import(cx);
                                    } else {
                                        this.manager_copy_json(cx);
                                    }
                                });
                            })
                            .children((mode == "import" && busy).then(|| {
                                crate::ui::spinner(&theme, 13.0 * theme.scale).into_any_element()
                            }))
                            .child(action_label.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(theme.s(10.5))
                            .text_color(theme.label_3)
                            .child(if mode == "import" {
                                "未知字段会原样保留"
                            } else {
                                "Kazumi 插件结构"
                            }),
                    ),
            );
            body = body.child(section);
        }

        if self.settings_state.anime_loading && rules.is_empty() {
            let mut list = div().flex().flex_col().gap(theme.s(8.0));
            for _ in 0..3 {
                list = list.child(
                    div()
                        .px(theme.s(16.0))
                        .py(theme.s(14.0))
                        .rounded(theme.s(14.0))
                        .border_1()
                        .border_color({
                            let mut c = theme.sep;
                            c.a *= 0.6;
                            c
                        })
                        .child(
                            div()
                                .w(relative(0.33))
                                .h(theme.s(12.0))
                                .rounded_full()
                                .bg(theme.fill),
                        )
                        .child(
                            div()
                                .mt(theme.s(8.0))
                                .w(relative(0.5))
                                .h(theme.s(10.0))
                                .rounded_full()
                                .bg(theme.fill),
                        ),
                );
            }
            body = body.child(crate::ui::pulse(
                SharedString::from("manager-rule-skeleton"),
                list,
                1500,
            ));
        } else if rules.is_empty() {
            let shop_entity = cx.entity();
            body = body.child(
                crate::ui::empty_state(
                    &theme,
                    Some(Icon::Store),
                    "还没有安装规则",
                    Some("规则决定去哪个站点搜索、怎么解析剧集。去规则库挑一条装上，就能开始搜番剧。"),
                )
                .child(
                    div()
                        .id("manager-open-shop")
                        .mt(theme.s(16.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(theme.s(36.0))
                        .px(theme.s(16.0))
                        .rounded_full()
                        .bg(theme.accent)
                        .text_color(theme.accent_label)
                        .text_size(theme.s(12.5))
                        .font_weight(FontWeight(600.0))
                        .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                        .on_click(move |_, _, app| {
                            let _ = shop_entity.update(app, |this, cx| {
                                this.settings_state.manager_open = false;
                                this.open_rule_shop(cx);
                            });
                        })
                        .child("打开规则库"),
                ),
            );
        } else {
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(theme.s(16.0))
                .border_1()
                .border_color({
                    let mut c = theme.sep;
                    c.a *= 0.6;
                    c
                })
                .bg({
                    let mut c = theme.bg_elev;
                    c.a *= 0.4;
                    c
                });
            for (index, entry) in rules.into_iter().enumerate() {
                let entry_for_toggle = entry.clone();
                let toggle_entity = cx.entity();
                let trace_entry = entry.clone();
                let trace_entity = cx.entity();
                let export_entity = cx.entity();
                let export_id = entry.id.clone();
                let delete_entity = cx.entity();
                let delete_id = entry.id.clone();
                let delete_name = entry.rule.name.clone();
                let is_exporting = busy_id.as_deref() == Some(entry.id.as_str());
                let mut row = div()
                    .flex()
                    .flex_col()
                    .px(theme.s(16.0))
                    .py(theme.s(12.0))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(theme.s(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(theme.s(6.0))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(theme.body())
                                                    .font_weight(FontWeight(500.0))
                                                    .text_color(theme.label)
                                                    .child(entry.rule.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px(theme.s(6.0))
                                                    .rounded_full()
                                                    .bg(theme.fill)
                                                    .text_size(theme.caption())
                                                    .text_color(theme.label_3)
                                                    .child(format!(
                                                        "v{}",
                                                        if entry.rule.version.is_empty() {
                                                            "?"
                                                        } else {
                                                            entry.rule.version.as_str()
                                                        }
                                                    )),
                                            )
                                            .children((!entry.enabled).then(|| {
                                                div()
                                                    .px(theme.s(6.0))
                                                    .rounded_full()
                                                    .bg(theme.fill)
                                                    .text_size(theme.caption())
                                                    .text_color(theme.label_3)
                                                    .child("已停用")
                                            })),
                                    )
                                    .child(
                                        div()
                                            .mt(theme.s(2.0))
                                            .truncate()
                                            .text_size(theme.s(10.5))
                                            .text_color(theme.label_3)
                                            .child(format!(
                                                "{} · 更新于 {}",
                                                if entry.rule.search_mode == "api" {
                                                    "API 搜索"
                                                } else {
                                                    "XPath 搜索"
                                                },
                                                format_day(entry.updated_at)
                                            )),
                                    ),
                            )
                            .child(
                                crate::ui::switch(
                                    &theme,
                                    SharedString::from(format!("manager-rule-{}", entry.id)),
                                    entry.enabled,
                                    format!("启用 {}", entry.rule.name),
                                    move |value, _, app| {
                                        let id = entry_for_toggle.id.clone();
                                        let _ = toggle_entity.update(app, |this, cx| {
                                            this.toggle_anime_rule(id.clone(), value, cx);
                                        });
                                    },
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.s(6.0))
                            .mt(theme.s(8.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "manager-trace-{}",
                                        trace_entry.id
                                    )))
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(6.0))
                                    .h(theme.s(32.0))
                                    .px(theme.s(10.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(theme.sep)
                                    .bg({
                                        let mut c = theme.fill;
                                        c.a *= 0.6;
                                        c
                                    })
                                    .text_size(theme.footnote())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label_2)
                                    .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                                    .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                                    .on_click(move |_, _, app| {
                                        let entry = trace_entry.clone();
                                        let _ = trace_entity.update(app, |this, cx| {
                                            this.open_rule_trace(entry.clone(), cx)
                                        });
                                    })
                                    .child(Icon::Bug.el(12.0 * theme.scale, theme.label_2, false))
                                    .child("测试"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "manager-export-{}",
                                        export_id
                                    )))
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(6.0))
                                    .h(theme.s(32.0))
                                    .px(theme.s(10.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(theme.sep)
                                    .bg({
                                        let mut c = theme.fill;
                                        c.a *= 0.6;
                                        c
                                    })
                                    .text_size(theme.footnote())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label_2)
                                    .motion_state_with_id(
                                        SharedString::from(format!(
                                            "manager-export-enabled-{export_id}"
                                        )),
                                        !busy,
                                        move |s| s.opacity(1.0),
                                    )
                                    .motion_press(|s| s.opacity(0.86))
                                    .cursor(CursorStyle::PointingHand)
                                    .motion_hover(|s| s.bg(theme.fill).text_color(theme.label))
                                    .on_click(move |_, _, app| {
                                        let id = export_id.clone();
                                        let _ = export_entity.update(app, |this, cx| {
                                            if this.settings_state.manager_json_busy {
                                                return;
                                            }
                                            this.manager_export(
                                                Some(vec![id.clone()]),
                                                Some(id),
                                                cx,
                                            );
                                        });
                                    })
                                    .children((is_exporting).then(|| {
                                        crate::ui::spinner(&theme, 12.0 * theme.scale)
                                            .into_any_element()
                                    }))
                                    .children((!is_exporting).then(|| {
                                        Icon::External
                                            .el(12.0 * theme.scale, theme.label_2, false)
                                            .into_any_element()
                                    }))
                                    .child("导出"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "manager-delete-{}",
                                        delete_id
                                    )))
                                    .flex()
                                    .items_center()
                                    .gap(theme.s(6.0))
                                    .h(theme.s(32.0))
                                    .px(theme.s(10.0))
                                    .rounded_full()
                                    .text_size(theme.footnote())
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label_3)
                                    .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                                    .motion_hover(|s| s.bg(theme.fill).text_color(theme.bad))
                                    .on_click(move |_, _, app| {
                                        let id = delete_id.clone();
                                        let name = delete_name.clone();
                                        let _ = delete_entity.update(app, |this, cx| {
                                            this.show_modal(
                                                ModalInfo {
                                                    title: format!("删除「{name}」？"),
                                                    content: "规则文件会从本地移除，随时可以从规则库重新安装。".to_owned(),
                                                    confirm_text: Some("删除".to_owned()),
                                                    cancel_text: Some("取消".to_owned()),
                                                    action: ModalAction::DeleteAnimeRule(id.clone()),
                                                },
                                                cx,
                                            );
                                        });
                                    })
                                    .child(Icon::Trash.el(12.0 * theme.scale, theme.label_3, false))
                                    .child("删除"),
                            ),
                    );
                if index > 0 {
                    let mut border = theme.sep;
                    border.a *= 0.5;
                    row = row.border_t_1().border_color(border);
                }
                list = list.child(row);
            }
            body = body.child(list);
        }
        dialog = dialog.child(body);

        let closing = self.settings_state.manager_closing;
        let backdrop = div()
            .id("manager-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.42))
            .on_click(cx.listener(|this, _, _, cx| this.close_rule_manager(cx)));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("manager-backdrop-exit", backdrop).into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("manager-backdrop-enter", backdrop).into_any_element()
        };
        let dialog = if closing {
            crate::ui::effects::dialog_exit("manager-sheet-exit", dialog).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("manager-sheet-enter", dialog).into_any_element()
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

    pub fn render_rule_trace(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let Some(rule) = self.settings_state.trace_rule.clone() else {
            return div().into_any_element();
        };
        let loading = self.settings_state.trace_loading;
        let error = self.settings_state.trace_error.clone();
        let trace = self.settings_state.trace.clone();
        let term = self.trace_keyword_input.read(cx).value().to_owned();
        let mut dialog = div()
            .relative()
            .flex()
            .flex_col()
            .w(px((self.width - 48.0 * theme.scale).clamp(340.0, 608.0)))
            .max_h(px((self.height - 64.0 * theme.scale).clamp(340.0, 672.0)))
            .rounded(theme.s(16.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.sep)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(24.0), crate::ui::ha(0x000000, 0.5))
                    .blur_radius(theme.s(60.0)),
            ])
            .overflow_hidden()
            .occlude();
        let done_entity = cx.entity();
        dialog = dialog.child(
            div()
                .flex()
                .items_start()
                .gap(theme.s(12.0))
                .px(theme.s(20.0))
                .pt(theme.s(16.0))
                .pb(theme.s(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_size(theme.headline())
                                .font_weight(FontWeight(600.0))
                                .text_color(theme.label)
                                .child("测试规则"),
                        )
                        .child(
                            div()
                                .mt(theme.s(2.0))
                                .truncate()
                                .text_size(theme.footnote())
                                .text_color(theme.label_3)
                                .child(format!(
                                    "{} · 看规则抓到了什么、在哪一步停下",
                                    rule.rule.name
                                )),
                        ),
                )
                .child(
                    div()
                        .id("trace-done")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(theme.s(32.0))
                        .px(theme.s(16.0))
                        .rounded_full()
                        .bg(theme.accent)
                        .text_size(theme.s(12.5))
                        .font_weight(FontWeight(600.0))
                        .text_color(theme.accent_label)
                        .motion_press(|s| s.opacity(0.86))
                        .cursor(CursorStyle::PointingHand)
                        .on_click(move |_, _, app| {
                            let _ = done_entity.update(app, |this, cx| {
                                this.close_rule_trace(cx);
                            });
                        })
                        .child("完成"),
                ),
        );

        let mut body = div()
            .id("trace-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(theme.s(20.0))
            .pt(theme.s(4.0))
            .pb(theme.s(20.0));

        let run_entity = cx.entity();
        let can_run = !loading && !term.trim().is_empty();
        let form =
            div()
                .flex()
                .items_end()
                .gap(theme.s(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme.s(4.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_size(theme.footnote())
                                .font_weight(FontWeight(500.0))
                                .text_color(theme.label_2)
                                .child("关键词"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .h(theme.s(32.0))
                                .rounded(theme.s(8.0))
                                .bg(theme.fill)
                                .border_1()
                                .border_color(theme.sep_strong)
                                .child(self.trace_keyword_input.clone().into_any_element()),
                        ),
                )
                .child(
                    div()
                        .id("trace-run")
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(theme.s(6.0))
                        .h(theme.s(36.0))
                        .px(theme.s(16.0))
                        .rounded_full()
                        .bg(theme.accent)
                        .text_size(theme.subhead())
                        .font_weight(FontWeight(600.0))
                        .text_color(theme.accent_label)
                        .opacity(if can_run { 1.0 } else { 0.42 })
                        .cursor(if can_run {
                            CursorStyle::PointingHand
                        } else {
                            CursorStyle::Arrow
                        })
                        .motion_press_with_id("trace-run-press", move |s| {
                            if can_run { s.opacity(0.86) } else { s }
                        })
                        .on_click(move |_, _, app| {
                            let _ = run_entity.update(app, |this, cx| {
                                if !this.settings_state.trace_loading {
                                    this.run_rule_trace(cx);
                                }
                            });
                        })
                        .children((loading).then(|| {
                            crate::ui::spinner(&theme, 13.0 * theme.scale).into_any_element()
                        }))
                        .children((!loading).then(|| {
                            Icon::Play
                                .el(12.0 * theme.scale, theme.accent_label, true)
                                .into_any_element()
                        }))
                        .child("运行"),
                );
        body = body.child(form);

        if let Some(err) = error.clone() {
            let (title, detail) = api::anime::describe_error(Some(&err));
            let retry_entity = cx.entity();
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(theme.s(10.0))
                    .mt(theme.s(16.0))
                    .px(theme.s(14.0))
                    .py(theme.s(12.0))
                    .rounded(theme.s(12.0))
                    .border_1()
                    .border_color({
                        let mut c = theme.sep;
                        c.a *= 0.6;
                        c
                    })
                    .bg({
                        let mut c = theme.fill;
                        c.a *= 0.4;
                        c
                    })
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
                                    .child(title.to_owned()),
                            )
                            .child(
                                div()
                                    .mt(theme.s(2.0))
                                    .text_size(theme.footnote())
                                    .line_height(relative(1.625))
                                    .text_color(theme.label_3)
                                    .child(detail.to_owned()),
                            )
                            .child(
                                div()
                                    .id("trace-retry")
                                    .mt(theme.s(8.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(theme.s(32.0))
                                    .px(theme.s(12.0))
                                    .rounded_full()
                                    .bg(theme.fill)
                                    .text_size(theme.s(11.5))
                                    .font_weight(FontWeight(500.0))
                                    .text_color(theme.label)
                                    .motion_press(|s| s.opacity(0.86))
                                    .cursor(CursorStyle::PointingHand)
                                    .on_click(move |_, _, app| {
                                        let _ = retry_entity
                                            .update(app, |this, cx| this.run_rule_trace(cx));
                                    })
                                    .child("重试"),
                            ),
                    ),
            );
        } else if loading {
            let mut sk = div().flex().flex_col().gap(theme.s(8.0)).mt(theme.s(24.0));
            for width in [0.4_f32, 0.6, 0.5] {
                sk = sk.child(
                    div()
                        .w(relative(width))
                        .h(theme.s(12.0))
                        .rounded_full()
                        .bg(theme.fill),
                );
            }
            body = body.child(crate::ui::pulse(
                SharedString::from("trace-skeleton"),
                sk,
                1500,
            ));
        } else if let Some(trace) = trace.clone() {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.s(8.0))
                    .mt(theme.s(16.0))
                    .child(Icon::CheckCircle.el(14.0 * theme.scale, theme.good, true))
                    .child(
                        div()
                            .text_size(theme.subhead())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label)
                            .child(format!("抓到 {} 个条目", trace.items.len())),
                    )
                    .child(
                        div()
                            .px(theme.s(6.0))
                            .rounded_full()
                            .bg(theme.fill)
                            .text_size(theme.caption())
                            .text_color(theme.label_3)
                            .child(if trace.json {
                                "JSON 接口"
                            } else {
                                "HTML 页面"
                            }),
                    ),
            );
            if !trace.diagnostics.is_empty() {
                let mut list = div().flex().flex_col().gap(theme.s(4.0)).mt(theme.s(12.0));
                for line in &trace.diagnostics {
                    list = list.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(theme.s(6.0))
                            .text_size(theme.s(11.5))
                            .line_height(relative(1.625))
                            .text_color(theme.label_2)
                            .child(
                                div()
                                    .mt(theme.s(7.0))
                                    .size(theme.s(4.0))
                                    .rounded_full()
                                    .bg(theme.label_4),
                            )
                            .child(div().flex_1().child(line.clone())),
                    );
                }
                body = body.child(list);
            }
            if !trace.items.is_empty() {
                let mut list = div()
                    .flex()
                    .flex_col()
                    .mt(theme.s(12.0))
                    .rounded(theme.s(12.0))
                    .border_1()
                    .border_color({
                        let mut c = theme.sep;
                        c.a *= 0.6;
                        c
                    });
                for (index, item) in trace.items.iter().take(8).enumerate() {
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .px(theme.s(14.0))
                        .py(theme.s(8.0))
                        .child(
                            div()
                                .truncate()
                                .text_size(theme.subhead())
                                .text_color(theme.label)
                                .child(item.name.clone()),
                        )
                        .child(
                            div()
                                .mt(theme.s(2.0))
                                .truncate()
                                .font_family("monospace")
                                .text_size(theme.caption())
                                .text_color(theme.label_3)
                                .child(item.source.clone()),
                        );
                    if index > 0 {
                        let mut border = theme.sep;
                        border.a *= 0.5;
                        row = row.border_t_1().border_color(border);
                    }
                    list = list.child(row);
                }
                body = body.child(list);
                if trace.items.len() > 8 {
                    body = body.child(
                        div()
                            .mt(theme.s(6.0))
                            .text_size(theme.s(10.5))
                            .text_color(theme.label_3)
                            .child(format!("还有 {} 个条目未列出", trace.items.len() - 8)),
                    );
                }
            }
            let raw_chars = trace.raw.chars().count();
            let raw: String = trace.raw.chars().take(12000).collect();
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .mt(theme.s(16.0))
                    .rounded(theme.s(12.0))
                    .border_1()
                    .border_color({
                        let mut c = theme.sep;
                        c.a *= 0.6;
                        c
                    })
                    .bg({
                        let mut c = theme.fill;
                        c.a *= 0.4;
                        c
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.s(8.0))
                            .px(theme.s(14.0))
                            .h(theme.s(44.0))
                            .text_size(theme.s(11.5))
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .child("原始响应")
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(theme.caption())
                                    .text_color(theme.label_3)
                                    .child(format!("{raw_chars} 字符")),
                            ),
                    )
                    .child(
                        div()
                            .id("trace-raw")
                            .max_h(theme.s(256.0))
                            .overflow_y_scroll()
                            .border_t_1()
                            .border_color({
                                let mut c = theme.sep;
                                c.a *= 0.6;
                                c
                            })
                            .px(theme.s(14.0))
                            .py(theme.s(10.0))
                            .font_family("monospace")
                            .text_size(theme.s(10.5))
                            .line_height(relative(1.625))
                            .text_color(theme.label_2)
                            .child(raw),
                    ),
            );
        } else {
            body = body.child(
                div()
                    .mt(theme.s(24.0))
                    .text_size(theme.s(11.5))
                    .line_height(relative(1.625))
                    .text_color(theme.label_3)
                    .child(
                        "输入关键词运行一次，就能看到规则请求到的页面结构、命中的条目和诊断信息。",
                    ),
            );
        }
        dialog = dialog.child(body);

        let closing = self.settings_state.trace_closing;
        let backdrop = div()
            .id("trace-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.42))
            .on_click(cx.listener(|this, _, _, cx| this.close_rule_trace(cx)));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("trace-backdrop-exit", backdrop).into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("trace-backdrop-enter", backdrop).into_any_element()
        };
        let dialog = if closing {
            crate::ui::effects::dialog_exit("trace-sheet-exit", dialog).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("trace-sheet-enter", dialog).into_any_element()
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

    pub fn open_rule_shop(&mut self, cx: &mut Context<Self>) {
        self.settings_state.shop_open = true;
        self.settings_state.shop_closing = false;
        self.settings_state.shop_error = None;
        let repo = self.settings_state.anime_settings.repo_url.clone();
        self.anime_repo_input
            .update(cx, |input, cx| input.set_value(repo, cx));
        if self.settings_state.anime_settings.repo_url.is_empty() {
            self.load_anime_settings(cx);
        }
        self.shop_load_catalog(cx);
        cx.notify();
    }

    pub fn shop_load_catalog(&mut self, cx: &mut Context<Self>) {
        if self.settings_state.shop_loading {
            return;
        }
        self.settings_state.shop_loading = true;
        self.settings_state.shop_error = None;
        let draft = self.anime_repo_input.read(cx).value().trim().to_owned();
        let repo = if draft.is_empty() {
            self.settings_state.anime_settings.repo_url.clone()
        } else {
            draft
        };
        if !repo.starts_with("http://") && !repo.starts_with("https://") {
            self.settings_state.shop_loading = false;
            self.settings_state.shop_error = Some(api::anime::AnimeError {
                code: "bad_rule".to_owned(),
                message: "仓库地址要以 http:// 或 https:// 开头".to_owned(),
                details: None,
            });
            cx.notify();
            return;
        }
        let mirror = self.settings_state.anime_settings.mirror.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let save = api::anime::set_settings(Some(repo.clone()), Some(mirror.clone())).await;
            let catalog = match save {
                Ok(()) => Ok(api::anime::catalog(Some(repo), Some(mirror)).await),
                Err(err) => Err(err),
            };
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.shop_loading = false;
                match catalog {
                    Ok(Ok(catalog)) => {
                        app.settings_state.anime_settings.repo_url = catalog.repo.clone();
                        app.settings_state.anime_settings.mirror = catalog.mirror.clone();
                        app.settings_state.shop_catalog = Some(catalog);
                        app.settings_state.shop_error = None;
                    }
                    Ok(Err(err)) | Err(err) => app.settings_state.shop_error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn shop_install(&mut self, name: String, cx: &mut Context<Self>) {
        if self.settings_state.shop_installing.is_some() || self.settings_state.shop_updating {
            return;
        }
        self.settings_state.shop_installing = Some(name.clone());
        let repo = self.settings_state.anime_settings.repo_url.clone();
        let mirror = self.settings_state.anime_settings.mirror.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let outcome = api::anime::install_rule(name.clone(), Some(repo), Some(mirror)).await;
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.shop_installing = None;
                match outcome {
                    Ok(saved) => {
                        if let Some(catalog) = app.settings_state.shop_catalog.as_mut() {
                            if let Some(entry) = catalog.entries.iter_mut().find(|e| e.name == name)
                            {
                                entry.installed = true;
                                entry.installed_version = Some(saved.rule.version.clone());
                            }
                        }
                        if let Some(existing) = app
                            .settings_state
                            .anime_rules
                            .iter_mut()
                            .find(|r| r.id == saved.id)
                        {
                            *existing = saved.clone();
                        } else {
                            app.settings_state.anime_rules.push(saved.clone());
                        }
                        app.toast_success(format!("已安装 {name}"), cx);
                    }
                    Err(err) => {
                        let (title, _) = api::anime::describe_error(Some(&err));
                        app.toast_error(format!("无法安装 {name}"), Some(title.to_owned()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn shop_update_all(&mut self, cx: &mut Context<Self>) {
        if self.settings_state.shop_updating || self.settings_state.shop_loading {
            return;
        }
        self.settings_state.shop_updating = true;
        let repo = self.settings_state.anime_settings.repo_url.clone();
        let mirror = self.settings_state.anime_settings.mirror.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let outcome = api::anime::update_all(Some(repo.clone()), Some(mirror.clone())).await;
            let rules = api::anime::list_rules().await;
            let catalog = api::anime::catalog(Some(repo), Some(mirror)).await.ok();
            let _ = entity.update(cx, |app, cx| {
                app.settings_state.shop_updating = false;
                if let Ok(rules) = rules {
                    app.settings_state.anime_rules = rules;
                }
                if let Some(catalog) = catalog {
                    app.settings_state.shop_catalog = Some(catalog);
                }
                match outcome {
                    Ok(updated) => app.toast_success(
                        if updated.is_empty() {
                            "规则已是最新".to_owned()
                        } else {
                            format!("已更新 {} 条规则", updated.len())
                        },
                        cx,
                    ),
                    Err(err) => {
                        let (title, _) = api::anime::describe_error(Some(&err));
                        app.toast_error("更新失败", Some(title.to_owned()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn render_rule_shop(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let loading = self.settings_state.shop_loading;
        let error = self.settings_state.shop_error.clone();
        let catalog = self.settings_state.shop_catalog.clone();
        let installing = self.settings_state.shop_installing.clone();
        let updating = self.settings_state.shop_updating;
        let mirror = self.settings_state.anime_settings.mirror.clone();

        let mut dialog = div()
            .relative()
            .flex()
            .flex_col()
            .w(px((self.width - 48.0 * theme.scale).clamp(340.0, 640.0)))
            .max_h(px((self.height - 48.0 * theme.scale).clamp(320.0, 704.0)))
            .rounded(theme.s(16.0))
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(24.0), crate::ui::ha(0x000000, 0.5))
                    .blur_radius(theme.s(60.0)),
            ])
            .overflow_hidden()
            .occlude();

        let mut header = div()
            .flex()
            .items_start()
            .gap(theme.s(12.0))
            .px(theme.s(20.0))
            .pt(theme.s(16.0))
            .pb(theme.s(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_size(theme.headline())
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label)
                            .child("规则库"),
                    )
                    .child(
                        div()
                            .mt(theme.s(2.0))
                            .truncate()
                            .text_size(theme.footnote())
                            .text_color(theme.label_3)
                            .child("从 Kazumi 兼容仓库安装规则，装好就能搜索"),
                    ),
            );
        {
            let entity = cx.entity().downgrade();
            header = header.child(
                div()
                    .id("shop-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(theme.s(30.0))
                    .px(theme.s(14.0))
                    .rounded_full()
                    .bg(theme.accent)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.accent_label)
                    .motion_press(|s| s.opacity(0.86))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.opacity(0.93))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.close_rule_shop(cx);
                        });
                    })
                    .child("完成"),
            );
        }
        dialog = dialog.child(header);

        let mut body = div()
            .id("shop-body")
            .flex()
            .flex_col()
            .gap(theme.s(12.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(theme.s(20.0))
            .pb(theme.s(18.0));

        // Repo input and mirror.
        let mut controls = div().flex().items_end().gap(theme.s(8.0));
        controls = controls.child(
            div()
                .flex()
                .flex_col()
                .gap(theme.s(4.0))
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(theme.footnote())
                        .font_weight(FontWeight(500.0))
                        .text_color(theme.label_2)
                        .child("规则仓库"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(theme.s(32.0))
                        .rounded(theme.s(8.0))
                        .bg(theme.fill)
                        .border_1()
                        .border_color(theme.sep)
                        .child(self.anime_repo_input.clone().into_any_element()),
                ),
        );
        {
            let entity_mirror = cx.entity();
            controls = controls.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.s(4.0))
                    .child(
                        div()
                            .text_size(theme.footnote())
                            .font_weight(FontWeight(500.0))
                            .text_color(theme.label_2)
                            .child("下载镜像"),
                    )
                    .child(crate::ui::segmented(
                        &theme,
                        "shop-mirror",
                        vec![
                            SegmentedOption {
                                value: "direct".to_owned(),
                                label: "直连".to_owned(),
                            },
                            SegmentedOption {
                                value: "ghProxy".to_owned(),
                                label: "ghProxy".to_owned(),
                            },
                            SegmentedOption {
                                value: "ghfast".to_owned(),
                                label: "ghfast".to_owned(),
                            },
                        ],
                        mirror,
                        move |value, _, app| {
                            let entity = entity_mirror.clone();
                            let _ = entity.update(app, |this, cx| {
                                this.settings_state.anime_settings.mirror = value.clone();
                                let repo = this.anime_repo_input.read(cx).value().trim().to_owned();
                                let repo = if repo.is_empty() {
                                    this.settings_state.anime_settings.repo_url.clone()
                                } else {
                                    repo
                                };
                                let mirror_value = value.clone();
                                let entity2 = cx.entity().downgrade();
                                cx.spawn(async move |_this, cx| {
                                    let outcome =
                                        api::anime::set_settings(Some(repo), Some(mirror_value))
                                            .await;
                                    let _ = entity2.update(cx, |app, cx| match outcome {
                                        Ok(()) => {
                                            app.toast_success("已保存", cx);
                                        }
                                        Err(err) => {
                                            let (title, _) = api::anime::describe_error(Some(&err));
                                            app.toast_error(
                                                "无法保存下载镜像",
                                                Some(title.to_owned()),
                                                cx,
                                            );
                                        }
                                    });
                                })
                                .detach();
                                cx.notify();
                            });
                        },
                    )),
            );
        }
        body = body.child(controls);

        let mut action_row = div().flex().flex_wrap().items_center().gap(theme.s(8.0));
        {
            let entity = cx.entity().downgrade();
            action_row = action_row.child(
                div()
                    .id("shop-reload")
                    .flex()
                    .items_center()
                    .gap(theme.s(6.0))
                    .h(theme.s(32.0))
                    .px(theme.s(12.0))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.sep)
                    .bg(theme.fill)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_2)
                    .motion_press(|s| s.opacity(0.86))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| this.shop_load_catalog(cx));
                    })
                    .child(if loading {
                        crate::ui::spinner(&theme, 13.0 * theme.scale).into_any_element()
                    } else {
                        Icon::CloudDownload
                            .el(13.0 * theme.scale, theme.label_2, false)
                            .into_any_element()
                    })
                    .child("载入目录"),
            );
        }
        {
            let entity = cx.entity().downgrade();
            action_row = action_row.child(
                div()
                    .id("shop-update-all")
                    .flex()
                    .items_center()
                    .gap(theme.s(6.0))
                    .h(theme.s(32.0))
                    .px(theme.s(12.0))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.sep)
                    .bg(theme.fill)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label_2)
                    .motion_press(|s| s.opacity(0.86))
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.bg(theme.fill_2).text_color(theme.label))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| this.shop_update_all(cx));
                    })
                    .child(if updating {
                        crate::ui::spinner(&theme, 13.0 * theme.scale).into_any_element()
                    } else {
                        Icon::Refresh
                            .el(13.0 * theme.scale, theme.label_2, false)
                            .into_any_element()
                    })
                    .child("更新全部"),
            );
        }
        action_row = action_row.child(
            div()
                .text_size(theme.footnote())
                .text_color(theme.label_3)
                .child(match &catalog {
                    Some(c) => format!("已载入 {} 条规则", c.entries.len()),
                    None => String::new(),
                }),
        );
        body = body.child(action_row);

        if loading && catalog.is_none() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(8.0))
                    .py(theme.s(36.0))
                    .child(crate::ui::spinner(&theme, 20.0 * theme.scale))
                    .child(
                        div()
                            .text_size(theme.subhead())
                            .text_color(theme.label_2)
                            .child("正在载入规则库目录…"),
                    ),
            );
        } else if let Some(err) = error {
            let (title, detail) = api::anime::describe_error(Some(&err));
            let entity = cx.entity().downgrade();
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.s(6.0))
                    .py(theme.s(30.0))
                    .text_center()
                    .child(Icon::Alert.el(22.0 * theme.scale, theme.bad, false))
                    .child(
                        div()
                            .text_size(theme.body())
                            .font_weight(FontWeight(600.0))
                            .text_color(theme.label)
                            .child(title),
                    )
                    .child(
                        div()
                            .max_w(theme.s(360.0))
                            .text_size(theme.footnote())
                            .line_height(relative(1.45))
                            .text_color(theme.label_2)
                            .child(format!("{detail} {}", err.message)),
                    )
                    .child(
                        div()
                            .id("shop-retry")
                            .mt(theme.s(8.0))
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
                            .motion_press(|s| s.opacity(0.86))
                            .cursor(CursorStyle::PointingHand)
                            .on_click(move |_, _, app| {
                                let _ = entity.update(app, |this, cx| this.shop_load_catalog(cx));
                            })
                            .child("重试"),
                    ),
            );
        } else if let Some(catalog) = catalog {
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(theme.s(12.0))
                .border_1()
                .border_color(theme.sep);
            if catalog.entries.is_empty() {
                list = list.child(
                    div()
                        .px(theme.s(14.0))
                        .py(theme.s(16.0))
                        .text_size(theme.subhead())
                        .text_color(theme.label_3)
                        .child("这个仓库的 index.json 里没有规则"),
                );
            }
            for (index, entry) in catalog.entries.iter().enumerate() {
                let outdated = entry.installed
                    && entry.installed_version.as_deref() != Some(entry.version.as_str());
                let is_installing = installing.as_deref() == Some(entry.name.as_str());
                let entity = cx.entity().downgrade();
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap(theme.s(10.0))
                    .px(theme.s(14.0))
                    .py(theme.s(10.0))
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
                                    .gap(theme.s(6.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(theme.body())
                                            .font_weight(FontWeight(500.0))
                                            .text_color(theme.label)
                                            .child(entry.name.clone()),
                                    )
                                    .children((!entry.version.is_empty()).then(|| {
                                        div()
                                            .text_size(theme.caption())
                                            .text_color(theme.label_3)
                                            .child(format!("v{}", entry.version))
                                    }))
                                    .children(entry.anti_crawler_enabled.then(|| {
                                        div()
                                            .px(theme.s(6.0))
                                            .rounded_full()
                                            .bg(theme.fill_2)
                                            .text_size(theme.caption())
                                            .text_color(theme.label_3)
                                            .child("需验证")
                                    })),
                            )
                            .children((entry.last_update > 0).then(|| {
                                div()
                                    .mt(theme.s(2.0))
                                    .text_size(theme.caption())
                                    .text_color(theme.label_3)
                                    .child(format!("更新于 {}", format_day(entry.last_update)))
                            })),
                    );
                if index > 0 {
                    row = row.border_t_1().border_color(theme.sep);
                }
                let label = if entry.installed {
                    if outdated {
                        "更新".to_owned()
                    } else {
                        "已安装".to_owned()
                    }
                } else {
                    "安装".to_owned()
                };
                let can_hover = outdated && !is_installing && !(entry.installed && !outdated);
                let mut button = div()
                    .id(SharedString::from(format!("shop-install-{}", entry.name)))
                    .flex()
                    .items_center()
                    .gap(theme.s(6.0))
                    .h(theme.s(30.0))
                    .px(theme.s(12.0))
                    .rounded_full()
                    .text_size(theme.footnote())
                    .font_weight(FontWeight(500.0))
                    .cursor(CursorStyle::PointingHand)
                    .motion_press_with_id(
                        SharedString::from(format!("shop-install-press-{}", entry.name)),
                        |s| s.opacity(0.86),
                    )
                    .motion_hover_with_id(
                        SharedString::from(format!("shop-install-hover-{}", entry.name)),
                        move |s| if can_hover { s.opacity(0.9) } else { s },
                    )
                    .motion_state_with_id(
                        SharedString::from(format!("shop-install-outdated-{}", entry.name)),
                        can_hover && outdated,
                        move |s| s.bg(theme.accent).text_color(theme.accent_label),
                    );
                if is_installing {
                    button = button
                        .bg(theme.fill_2)
                        .text_color(theme.label_2)
                        .child(crate::ui::spinner(&theme, 12.0 * theme.scale))
                        .child(format!("正在安装 {}…", entry.name));
                } else if entry.installed && !outdated {
                    button = button
                        .bg(theme.fill)
                        .text_color(theme.label_3)
                        .child(Icon::Check.el(12.0 * theme.scale, theme.label_3, false))
                        .child(label);
                } else {
                    let name = entry.name.clone();
                    button = button
                        .bg(theme.accent_soft)
                        .text_color(theme.accent_text)
                        .child(crate::ui::effects::svg_pop(
                            SharedString::from(format!(
                                "shop-install-icon-{}-{}",
                                entry.name, outdated
                            )),
                            if outdated {
                                Icon::CloudDownload.el(
                                    12.0 * theme.scale,
                                    theme.accent_label,
                                    false,
                                )
                            } else {
                                Icon::Download.el(12.0 * theme.scale, theme.accent_text, false)
                            },
                            crate::ui::effects::spring_snappy(),
                        ))
                        .child(label)
                        .on_click(move |_, _, app| {
                            let name = name.clone();
                            let _ =
                                entity.update(app, |this, cx| this.shop_install(name.clone(), cx));
                        });
                }
                row = row.child(button);
                list = list.child(row);
            }
            body = body.child(list);
        }
        dialog = dialog.child(body);

        let closing = self.settings_state.shop_closing;
        let backdrop = div()
            .id("shop-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.42))
            .on_click(cx.listener(|this, _, _, cx| this.close_rule_shop(cx)));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("shop-backdrop-exit", backdrop).into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("shop-backdrop-enter", backdrop).into_any_element()
        };
        let dialog = if closing {
            crate::ui::effects::dialog_exit("shop-sheet-exit", dialog).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("shop-sheet-enter", dialog).into_any_element()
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
}

fn format_day(seconds: i64) -> String {
    if seconds <= 0 {
        return "未知".to_owned();
    }
    // Kazumi repository indexes publish `lastUpdate` in milliseconds while
    // the rule store keeps Unix seconds; normalise both here.
    let seconds = if seconds > 100_000_000_000 {
        seconds / 1000
    } else {
        seconds
    };
    let days = seconds / 86_400;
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
    format!("{y}-{m:02}-{d:02}")
}

fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|ch| {
            if ch.is_ascii() {
                font_size * 0.56
            } else {
                font_size
            }
        })
        .sum()
}

fn open_url(url: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn().is_ok()
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .is_ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = url;
        false
    }
}
