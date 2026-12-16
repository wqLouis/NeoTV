#[path = "backend/mod.rs"]
mod backend;

// The ported backend modules refer to one another through `crate::<module>`,
// matching the Tauri crate layout. Re-exporting here keeps those paths intact.
#[allow(unused_imports)]
pub use backend::{cache, config, error, http, media, mods, network, paths, speedtest, storage};

mod api;
mod app;
mod components;
mod overlays;
mod player;
mod screens;
mod shell;
mod state;
mod theme;
mod ui;

use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, KeyBinding, TaskExt, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, px, size,
};

use crate::app::NeoApp;
use crate::components::input::{
    Backspace, Copy, Cut, Delete, End, Enter, Escape, Home, Left, Paste, Right, SelectAll,
    SelectLeft, SelectRight,
};

fn main() {
    env_logger::init();

    // One Tokio runtime owns all HTTP, HLS and download work. Its context is
    // entered before backend init so the disk-cache loader can spawn.
    let runtime = backend::runtime();
    let _guard = runtime.enter();
    backend::init(backend::paths::default_app_data_dir());

    let icon = {
        let bytes = include_bytes!("../../src-tauri/icons/icon.png");
        image::load_from_memory(bytes)
            .ok()
            .map(|image| Arc::new(image.to_rgba8()))
    };

    let initial_settings = state::load_settings();
    let initial_decorations = if initial_settings.use_system_decorations {
        WindowDecorations::Server
    } else {
        WindowDecorations::Client
    };

    gpui_platform::application().run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, Some("TextInput")),
            KeyBinding::new("delete", Delete, Some("TextInput")),
            KeyBinding::new("left", Left, Some("TextInput")),
            KeyBinding::new("right", Right, Some("TextInput")),
            KeyBinding::new("shift-left", SelectLeft, Some("TextInput")),
            KeyBinding::new("shift-right", SelectRight, Some("TextInput")),
            KeyBinding::new("cmd-a", SelectAll, Some("TextInput")),
            KeyBinding::new("ctrl-a", SelectAll, Some("TextInput")),
            KeyBinding::new("cmd-v", Paste, Some("TextInput")),
            KeyBinding::new("ctrl-v", Paste, Some("TextInput")),
            KeyBinding::new("cmd-c", Copy, Some("TextInput")),
            KeyBinding::new("ctrl-c", Copy, Some("TextInput")),
            KeyBinding::new("cmd-x", Cut, Some("TextInput")),
            KeyBinding::new("ctrl-x", Cut, Some("TextInput")),
            KeyBinding::new("home", Home, Some("TextInput")),
            KeyBinding::new("end", End, Some("TextInput")),
            KeyBinding::new("enter", Enter, Some("TextInput")),
            KeyBinding::new("escape", Escape, Some("TextInput")),
        ]);

        let bounds = Bounds::centered(None, size(px(800.0), px(600.0)), cx);
        let window_bounds = if std::env::var("NEOTV_WINDOWED").is_ok() {
            WindowBounds::Windowed(bounds)
        } else {
            WindowBounds::Maximized(bounds)
        };
        let options = WindowOptions {
            window_bounds: Some(window_bounds),
            titlebar: Some(TitlebarOptions {
                title: Some("NeoTV".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            focus: true,
            show: true,
            kind: gpui::WindowKind::Normal,
            is_movable: true,
            app_owns_titlebar_drag: true,
            is_resizable: true,
            is_minimizable: true,
            window_background: WindowBackgroundAppearance::Opaque,
            app_id: Some("com.neotv.app".to_owned()),
            window_min_size: Some(size(px(480.0), px(360.0))),
            window_decorations: Some(initial_decorations),
            icon,
            ..Default::default()
        };

        let test = std::env::var("NEOTV_TEST").unwrap_or_default();
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                let mut app = NeoApp::new(window, cx);
                match test.as_str() {
                    "search" => app.submit_search("泥面人".to_owned(), cx),
                    "sources" => app.open_source_overlay(
                        crate::api::DoubanSubject {
                            id: String::new(),
                            title: "泥面人".to_owned(),
                            cover: String::new(),
                            types: Some(vec!["电影".to_owned()]),
                            ..Default::default()
                        },
                        cx,
                    ),
                    "settings" => app.navigate(crate::app::Route::Settings, cx),
                    "library" => app.navigate(crate::app::Route::Library, cx),
                    "browse" => app.navigate(crate::app::Route::Browse, cx),
                    "browse-filter" => {
                        app.navigate(crate::app::Route::Browse, cx);
                        app.browse.filters_open = true;
                    }
                    "library-history" => {
                        app.library.tab = crate::app::LibraryTab::History;
                        app.navigate(crate::app::Route::Library, cx);
                    }
                    "library-downloads" => {
                        app.library.tab = crate::app::LibraryTab::Downloads;
                        app.navigate(crate::app::Route::Library, cx);
                    }
                    "select" => {
                        app.navigate(crate::app::Route::Settings, cx);
                        app.settings_state.open_select = Some(crate::app::SelectOverlay {
                            kind: crate::app::SelectKind::UiScale,
                            closing: false,
                            trigger_left: 1030.0,
                            trigger_top: 262.0,
                            trigger_bottom: 306.0,
                            trigger_width: 100.0,
                            options: vec![
                                ("0.9".to_owned(), "90%".to_owned()),
                                ("1".to_owned(), "100%".to_owned()),
                                ("1.1".to_owned(), "110%".to_owned()),
                                ("1.25".to_owned(), "125%".to_owned()),
                            ],
                            current: "1".to_owned(),
                        });
                    }
                    "sidebar-closed" => {
                        app.sidebar_open = false;
                        app.sidebar_closing = false;
                    }
                    "anime" => {
                        app.set_home_kind(crate::app::HomeKind::Anime, cx);
                    }
                    "manager" => {
                        app.navigate(crate::app::Route::Settings, cx);
                        app.open_rule_manager(cx);
                    }
                    "toast" => app.toast_success("已加入收藏", cx),
                    "toast-error" => app.toast_error(
                        "无法切换规则",
                        Some("网络请求超时，请检查连接后重试。".to_owned()),
                        cx,
                    ),
                    "shop" => {
                        app.navigate(crate::app::Route::Settings, cx);
                        app.open_rule_shop(cx);
                    }
                    "modal" => app.show_modal(
                        crate::state::ModalInfo {
                            title: "恢复默认设置？".to_owned(),
                            content: "主题、片源选择和播放偏好都会回到初始状态。收藏与观看记录不会被删除。"
                                .to_owned(),
                            confirm_text: Some("恢复默认".to_owned()),
                            cancel_text: Some("取消".to_owned()),
                            action: crate::state::ModalAction::ResetSettings,
                        },
                        cx,
                    ),
                    "menu" => app.menu_at(
                        360.0,
                        140.0,
                        vec![
                            crate::app::MenuEntry {
                                label: "复制片名".to_owned(),
                                checked: None,
                                danger: false,
                                shortcut: None,
                                command: crate::app::MenuCommand::CopyTitle("泥面人".to_owned()),
                            },
                            crate::app::MenuEntry {
                                label: "取消收藏".to_owned(),
                                checked: Some(true),
                                danger: true,
                                shortcut: None,
                                command: crate::app::MenuCommand::RemoveFavourite(
                                    "1".to_owned(),
                                    "douban".to_owned(),
                                ),
                            },
                        ],
                    ),
                    "download-picker" => {
                        app.open_download_picker_for_title("泥面人".to_owned(), String::new(), cx)
                    }
                    "player-settings" | "player-long" => {
                        app.route = crate::app::Route::Player;
                        app.player.title = "泥面人".to_owned();
                        app.player.loading = false;
                        app.player.show_controls = true;
                        app.player.show_settings = true;
                        app.player.playing = false;
                        app.player.position = 754.0;
                        app.player.duration = 3600.0;
                        app.player.available_sources = vec![
                            crate::app::AvailableSource {
                                source_code: "ffm3u8".to_owned(),
                                source_name: "电影天堂资源".to_owned(),
                                vod_id: "1".to_owned(),
                            },
                            crate::app::AvailableSource {
                                source_code: "ikun".to_owned(),
                                source_name: "iKUN资源".to_owned(),
                                vod_id: "2".to_owned(),
                            },
                            crate::app::AvailableSource {
                                source_code: "360".to_owned(),
                                source_name: "360资源".to_owned(),
                                vod_id: "3".to_owned(),
                            },
                        ];
                        app.player.current_source_index = 1;
                        app.player.episodes = if test == "player-long" {
                            (1..=12)
                                .map(|i| crate::api::Episode {
                                    episode: format!("第{i}集"),
                                    url: format!("https://example.com/{i}.m3u8"),
                                })
                                .collect()
                        } else {
                            vec![crate::api::Episode {
                                episode: "正片".to_owned(),
                                url: "https://example.com/1.m3u8".to_owned(),
                            }]
                        };
                        app.player.episode_label = app
                            .player
                            .episodes
                            .first()
                            .map(|e| e.episode.clone())
                            .unwrap_or_default();
                    }
                    "player-curtain" | "player-compact" => {
                        app.route = crate::app::Route::Player;
                        app.player.title = "泥面人".to_owned();
                        app.player.loading = false;
                        app.player.show_controls = true;
                        app.player.playing = test == "player-compact";
                        app.player.position = 754.0;
                        app.player.duration = 3600.0;
                        app.player.volume = 0.7;
                        app.player.available_sources = vec![crate::app::AvailableSource {
                            source_code: "ikun".to_owned(),
                            source_name: "iKUN资源".to_owned(),
                            vod_id: "2".to_owned(),
                        }];
                        app.player.episodes = vec![crate::api::Episode {
                            episode: "正片".to_owned(),
                            url: "https://example.com/1.m3u8".to_owned(),
                        }];
                        app.player.episode_label = "正片".to_owned();
                    }
                    "anime-overlay" => app.open_anime_overlay(
                        crate::backend::mods::anime::bangumi::BangumiSubject {
                            id: 428735,
                            title: "学生会也有洞！".to_owned(),
                            original: "生徒会にも穴はある！".to_owned(),
                            cover: String::new(),
                            score: 7.8,
                            rank: 0,
                            rating_total: 0,
                            air_date: "2026-10-03".to_owned(),
                            air_weekday: 6,
                            eps: 12,
                            platform: "TV".to_owned(),
                            tags: vec!["喜剧".to_owned(), "校园".to_owned()],
                            summary: String::new(),
                            info: String::new(),
                        },
                        cx,
                    ),
                    _ => {}
                }
                app
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
