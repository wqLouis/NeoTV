//! Root application view: routing, shell, global overlays and screen state.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Entity, FocusHandle, IntoElement, Pixels, Render, RenderImage,
    ScrollHandle, SharedString, Window, div, prelude::*, px,
};

use crate::api::{self, DoubanSubject, SearchGroup, SearchResult};
use crate::backend::storage::{FavouriteItem, HistoryItem, PinnedFilter};
use crate::components::cached_image::{ImageStore, cover_image};
use crate::components::input::{TextInput, TextInputEvent};
use crate::player::MpvPlayer;
use crate::state::{
    self, ModalAction, ModalInfo, Settings, ThemeChoice, Toast, ToastKind, UserData,
};
use crate::theme::Theme;
use crate::ui::MotionHoverExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Browse,
    Search,
    Library,
    Settings,
    Player,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeKind {
    Movie,
    Tv,
    Anime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseKind {
    Movie,
    Tv,
    Anime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryTab {
    Favourites,
    History,
    Downloads,
}

pub struct HomeState {
    pub kind: HomeKind,
    pub loading: bool,
    pub failed: bool,
    pub refreshing: bool,
    pub hot: Vec<DoubanSubject>,
    pub latest: Vec<DoubanSubject>,
    pub top: Vec<DoubanSubject>,
    pub featured_id: Option<String>,
    pub douban_in_flight: bool,
    pub anime_loading: bool,
    pub anime_failed: bool,
    pub anime_loaded: bool,
    pub anime_hot: Vec<api::anime::BangumiSubject>,
    pub anime_calendar: Vec<api::anime::CalendarDay>,
    pub anime_top: Vec<api::anime::BangumiSubject>,
    pub anime_featured_id: Option<u32>,
    pub cache: HashMap<String, (Vec<DoubanSubject>, Vec<DoubanSubject>, Vec<DoubanSubject>)>,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            kind: HomeKind::Movie,
            loading: true,
            failed: false,
            refreshing: false,
            hot: Vec::new(),
            latest: Vec::new(),
            top: Vec::new(),
            featured_id: None,
            douban_in_flight: false,
            anime_loading: false,
            anime_failed: false,
            anime_loaded: false,
            anime_hot: Vec::new(),
            anime_calendar: Vec::new(),
            anime_top: Vec::new(),
            anime_featured_id: None,
            cache: HashMap::new(),
        }
    }
}

pub struct BrowseState {
    pub kind: BrowseKind,
    pub sort: char,
    pub genre: String,
    pub country: String,
    pub range: f64, // minimum rating 0..=9.5
    pub anime_sort: String,
    pub tag: String,
    pub score: f64,
    pub year: String,
    pub items: Vec<DoubanSubject>,
    pub anime_items: Vec<api::anime::BangumiSubject>,
    pub loading: bool,
    pub loading_more: bool,
    pub failed: bool,
    pub has_more: bool,
    pub dry_pages: usize,
    pub offset: usize,
    pub token: u64,
    pub refreshing: bool,
    pub filters_open: bool,
    pub filters_closing: bool,
    pub rating_dragging: std::rc::Rc<std::cell::Cell<bool>>,
    pub year_dragging: std::rc::Rc<std::cell::Cell<bool>>,
    pub last_auto_load_y: f32,
}

impl Default for BrowseState {
    fn default() -> Self {
        Self {
            kind: BrowseKind::Movie,
            sort: 'T',
            genre: String::new(),
            country: String::new(),
            range: 0.0,
            anime_sort: "heat".to_owned(),
            tag: String::new(),
            score: 0.0,
            year: String::new(),
            items: Vec::new(),
            anime_items: Vec::new(),
            loading: false,
            loading_more: false,
            failed: false,
            has_more: true,
            dry_pages: 0,
            offset: 0,
            token: 0,
            refreshing: false,
            filters_open: false,
            filters_closing: false,
            rating_dragging: std::rc::Rc::new(std::cell::Cell::new(false)),
            year_dragging: std::rc::Rc::new(std::cell::Cell::new(false)),
            last_auto_load_y: f32::NEG_INFINITY,
        }
    }
}

pub struct SearchState {
    pub tab_anime: bool,
    pub query: String,
    pub submitted: String,
    pub loading: bool,
    pub has_searched: bool,
    pub error: bool,
    pub groups: Vec<SearchGroup>,
    pub raw_results: Vec<SearchResult>,
    pub latency: HashMap<String, u64>,
    pub anime_results: Vec<api::anime::BangumiSubject>,
    pub anime_loading: bool,
    pub anime_searched: bool,
    pub anime_error: Option<String>,
    pub history: Vec<String>,
    pub token: u64,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            tab_anime: false,
            query: String::new(),
            submitted: String::new(),
            loading: false,
            has_searched: false,
            error: false,
            groups: Vec::new(),
            raw_results: Vec::new(),
            latency: HashMap::new(),
            anime_results: Vec::new(),
            anime_loading: false,
            anime_searched: false,
            anime_error: None,
            history: load_search_history(),
            token: 0,
        }
    }
}

pub fn load_search_history() -> Vec<String> {
    let path = crate::backend::paths::app_data_dir().join("search-history.json");
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_search_history(items: &[String]) {
    let path = crate::backend::paths::app_data_dir().join("search-history.json");
    if let Ok(bytes) = serde_json::to_vec(items) {
        let _ = std::fs::write(path, bytes);
    }
}

pub struct LibraryState {
    pub tab: LibraryTab,
    pub history: Vec<HistoryItem>,
    pub favourites: Vec<FavouriteItem>,
    pub downloads: Vec<api::DownloadItem>,
    pub downloads_loaded: bool,
    pub downloads_dir: String,
    pub downloads_custom: bool,
    pub downloads_running: bool,
    pub downloads_polling: bool,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            tab: LibraryTab::Favourites,
            history: Vec::new(),
            favourites: Vec::new(),
            downloads: Vec::new(),
            downloads_loaded: false,
            downloads_dir: String::new(),
            downloads_custom: false,
            downloads_running: false,
            downloads_polling: false,
        }
    }
}

#[derive(Clone)]
pub enum SelectKind {
    UiScale,
    CacheSize,
    Workers,
    AnimeMirror,
}

#[derive(Clone)]
pub struct SelectOverlay {
    pub kind: SelectKind,
    pub closing: bool,
    pub trigger_left: f32,
    pub trigger_top: f32,
    pub trigger_bottom: f32,
    pub trigger_width: f32,
    pub options: Vec<(String, String)>,
    pub current: String,
}

pub struct SettingsState {
    pub open_select: Option<SelectOverlay>,
    pub manager_open: bool,
    pub manager_closing: bool,
    pub manager_json_mode: String,
    pub manager_json_busy: bool,
    pub manager_json_error: Option<api::anime::AnimeError>,
    pub manager_busy_id: Option<String>,
    pub manager_copied: bool,
    pub trace_open: bool,
    pub trace_closing: bool,
    pub trace_rule: Option<api::anime::RuleEntry>,
    pub trace_loading: bool,
    pub trace_error: Option<api::anime::AnimeError>,
    pub trace: Option<api::anime::SearchTrace>,
    pub cache_info: Option<(usize, usize, usize)>,
    pub cache_busy: bool,
    pub anime_rules: Vec<api::anime::RuleEntry>,
    pub anime_settings: api::anime::AnimeSettings,
    pub anime_loading: bool,
    pub anime_error: Option<api::anime::AnimeError>,
    pub anime_busy: bool,
    pub editing_folder: bool,
    pub shop_open: bool,
    pub shop_closing: bool,
    pub shop_loading: bool,
    pub shop_error: Option<api::anime::AnimeError>,
    pub shop_catalog: Option<api::anime::RepoCatalog>,
    pub shop_installing: Option<String>,
    pub shop_updating: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            open_select: None,
            manager_open: false,
            manager_closing: false,
            manager_json_mode: "none".to_owned(),
            manager_json_busy: false,
            manager_json_error: None,
            manager_busy_id: None,
            manager_copied: false,
            trace_open: false,
            trace_closing: false,
            trace_rule: None,
            trace_loading: false,
            trace_error: None,
            trace: None,
            cache_info: None,
            cache_busy: false,
            anime_rules: Vec::new(),
            anime_settings: Default::default(),
            anime_loading: false,
            anime_error: None,
            anime_busy: false,
            editing_folder: false,
            shop_open: false,
            shop_closing: false,
            shop_loading: false,
            shop_error: None,
            shop_catalog: None,
            shop_installing: None,
            shop_updating: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct AvailableSource {
    pub source_code: String,
    pub source_name: String,
    pub vod_id: String,
}

pub struct PlayerState {
    pub title: String,
    pub cover: String,
    pub id: String,
    pub source: String,
    pub episodes: Vec<api::Episode>,
    pub current_episode: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub failure_message: Option<String>,
    pub src: String,
    pub is_hls: bool,
    pub initial_position: f64,
    pub available_sources: Vec<AvailableSource>,
    pub current_source_index: usize,
    pub mpv: Option<MpvPlayer>,
    pub frame: Option<Arc<RenderImage>>,
    pub playing: bool,
    pub show_controls: bool,
    pub show_settings: bool,
    pub settings_closing: bool,
    pub settings_scroll: ScrollHandle,
    pub progress_dragging: std::rc::Rc<std::cell::Cell<bool>>,
    pub volume_dragging: std::rc::Rc<std::cell::Cell<bool>>,
    pub settings_section: String,
    pub speed: f64,
    pub volume: f64,
    pub muted: bool,
    pub fullscreen: bool,
    pub show_debug: bool,
    pub logs: Vec<String>,
    pub controls_hide_at: Option<Instant>,
    pub pending_seek: Option<f64>,
    pub frame_size: (f32, f32),
    pub failed_sources: Vec<String>,
    pub request_token: u64,
    pub history_write_at: Option<Instant>,
    pub history_position: f64,
    pub history_duration: f64,
    pub last_ended: bool,
    pub source_headers: std::collections::BTreeMap<String, String>,
    pub episode_label: String,
    pub rule_id: Option<String>,
    pub episode_url: Option<String>,
    pub started: bool,
    pub position: f64,
    pub duration: f64,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            title: String::new(),
            cover: String::new(),
            id: String::new(),
            source: String::new(),
            episodes: Vec::new(),
            current_episode: 0,
            loading: true,
            error: None,
            failure_message: None,
            src: String::new(),
            is_hls: false,
            initial_position: 0.0,
            available_sources: Vec::new(),
            current_source_index: 0,
            mpv: None,
            frame: None,
            playing: false,
            show_controls: true,
            show_settings: false,
            settings_closing: false,
            settings_scroll: ScrollHandle::new(),
            progress_dragging: std::rc::Rc::new(std::cell::Cell::new(false)),
            volume_dragging: std::rc::Rc::new(std::cell::Cell::new(false)),
            settings_section: "top".to_owned(),
            speed: 1.0,
            volume: 1.0,
            muted: false,
            fullscreen: false,
            show_debug: false,
            logs: Vec::new(),
            controls_hide_at: None,
            pending_seek: None,
            frame_size: (0.0, 0.0),
            failed_sources: Vec::new(),
            request_token: 0,
            history_write_at: None,
            history_position: 0.0,
            history_duration: 0.0,
            last_ended: false,
            source_headers: std::collections::BTreeMap::new(),
            episode_label: String::new(),
            rule_id: None,
            episode_url: None,
            started: false,
            position: 0.0,
            duration: 0.0,
        }
    }
}

pub struct SourceOverlayState {
    pub open: bool,
    pub closing: bool,
    pub item: Option<DoubanSubject>,
    pub loading: bool,
    pub failed: bool,
    pub measuring: bool,
    pub abstract_: Option<api::DoubanAbstract>,
    pub groups: Vec<SearchGroup>,
    pub raw_results: Vec<SearchResult>,
    pub latency: HashMap<String, u64>,
    pub description: String,
    pub fold_open: bool,
    pub synopsis_open: bool,
    pub sources_open: bool,
    pub body_scroll: gpui::ScrollHandle,
    pub token: u64,
}

impl Default for SourceOverlayState {
    fn default() -> Self {
        Self {
            open: false,
            closing: false,
            item: None,
            loading: false,
            failed: false,
            measuring: false,
            abstract_: None,
            groups: Vec::new(),
            raw_results: Vec::new(),
            latency: HashMap::new(),
            description: String::new(),
            fold_open: false,
            synopsis_open: false,
            sources_open: false,
            body_scroll: gpui::ScrollHandle::new(),
            token: 0,
        }
    }
}

#[derive(Clone)]
pub struct PickedAnimeHit {
    pub rule_id: String,
    pub rule_name: String,
    pub item: api::anime::SearchItem,
}

pub struct AnimeOverlayState {
    pub open: bool,
    pub closing: bool,
    pub subject: Option<api::anime::BangumiSubject>,
    pub detail: Option<api::anime::BangumiSubject>,
    pub loading: bool,
    pub searching: bool,
    pub outcomes: Vec<api::anime::RuleSearchOutcome>,
    pub search_error: Option<api::anime::AnimeError>,
    pub rules_problem: Option<String>,
    pub requested: usize,
    pub picked: Option<PickedAnimeHit>,
    pub roads: Vec<api::anime::Road>,
    pub road_index: usize,
    pub chapters_loading: bool,
    pub chapters_error: Option<api::anime::AnimeError>,
    pub playing_episode: Option<String>,
    pub resume_episode_url: Option<String>,
    pub resume_rule_id: Option<String>,
    pub resume_episode_index: Option<usize>,
    pub token: u64,
    pub road_token: u64,
}

impl Default for AnimeOverlayState {
    fn default() -> Self {
        Self {
            open: false,
            closing: false,
            subject: None,
            detail: None,
            loading: false,
            searching: false,
            outcomes: Vec::new(),
            search_error: None,
            rules_problem: None,
            requested: 0,
            picked: None,
            roads: Vec::new(),
            road_index: 0,
            chapters_loading: false,
            chapters_error: None,
            playing_episode: None,
            resume_episode_url: None,
            resume_rule_id: None,
            resume_episode_index: None,
            token: 0,
            road_token: 0,
        }
    }
}

#[derive(Clone)]
pub struct DownloadPickerSource {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub result: SearchResult,
    pub episodes: Option<Vec<api::Episode>>,
}

pub struct DownloadPickerState {
    pub open: bool,
    pub closing: bool,
    pub title: String,
    pub cover: String,
    pub summary: String,
    pub sources: Vec<DownloadPickerSource>,
    pub selected_source: String,
    pub loading: bool,
    pub loading_text: String,
    pub error: String,
    pub episodes: Vec<api::Episode>,
    pub chosen: Vec<bool>,
    pub existing: Vec<bool>,
    pub busy: bool,
    pub estimated_episode_bytes: Option<u64>,
    pub estimating_size: bool,
    pub generation: u64,
    pub source_headers: std::collections::BTreeMap<String, String>,
}

impl Default for DownloadPickerState {
    fn default() -> Self {
        Self {
            open: false,
            closing: false,
            title: String::new(),
            cover: String::new(),
            summary: String::new(),
            sources: Vec::new(),
            selected_source: String::new(),
            loading: false,
            loading_text: "正在解析线路集数…".to_owned(),
            error: String::new(),
            episodes: Vec::new(),
            chosen: Vec::new(),
            existing: Vec::new(),
            busy: false,
            estimated_episode_bytes: None,
            estimating_size: false,
            generation: 0,
            source_headers: std::collections::BTreeMap::new(),
        }
    }
}

#[derive(Clone)]
pub enum MenuCommand {
    ToggleFavourite {
        id: String,
        source: String,
        title: String,
        cover: String,
    },
    DownloadTitle {
        title: String,
        cover: String,
    },
    RemoveFavourite(String, String),
    CopyTitle(String),
    OpenSubject(Box<DoubanSubject>),
    OpenAnime(u32),
}

#[derive(Clone)]
pub struct MenuEntry {
    pub label: String,
    pub checked: Option<bool>,
    pub danger: bool,
    pub shortcut: Option<String>,
    pub command: MenuCommand,
}

#[derive(Clone)]
pub struct MenuState {
    pub closing: bool,
    pub x: f32,
    pub y: f32,
    pub entries: Vec<MenuEntry>,
}

pub struct NeoApp {
    pub theme_choice: ThemeChoice,
    pub system_dark: bool,
    pub settings: Settings,
    pub theme: Theme,
    pub route: Route,
    pub nav_back: Vec<Route>,
    pub nav_forward: Vec<Route>,
    pub sidebar_open: bool,
    pub sidebar_closing: bool,
    pub sidebar_anim_gen: u64,
    input_style_dark: bool,
    input_style_scale: f32,
    pub window_maximized: bool,
    pub scroll: ScrollHandle,
    pub width: f32,
    pub height: f32,
    pub images: Entity<ImageStore>,
    pub user: UserData,

    pub toolbar_search: Entity<TextInput>,
    pub search_input: Entity<TextInput>,
    pub custom_name_input: Entity<TextInput>,
    pub custom_url_input: Entity<TextInput>,
    pub folder_input: Entity<TextInput>,
    pub anime_repo_input: Entity<TextInput>,
    pub rule_json_input: Entity<TextInput>,
    pub trace_keyword_input: Entity<TextInput>,

    pub modal: Option<ModalInfo>,
    pub modal_closing: bool,
    pub toasts: Vec<Toast>,
    next_toast_id: u64,
    pub menu: Option<MenuState>,
    pub focus_handle: FocusHandle,

    pub home: HomeState,
    pub browse: BrowseState,
    pub search: SearchState,
    pub library: LibraryState,
    pub settings_state: SettingsState,
    pub player: PlayerState,
    pub source_overlay: SourceOverlayState,
    pub anime_overlay: AnimeOverlayState,
    pub download_picker: DownloadPickerState,
    pub tick_loop_active: bool,
}

impl NeoApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data_dir = crate::backend::paths::app_data_dir();
        let mut settings = state::load_settings();
        settings.ui_scale = state::clamp_ui_scale(settings.ui_scale);
        let theme_choice = state::theme_choice();
        let system_dark = is_window_dark(window);
        let theme = state::resolve_theme(theme_choice, system_dark, settings.ui_scale);
        let user = UserData::new(data_dir.clone());
        let history = user.history();
        let favourites = user.favourites();

        let images = cx.new(|cx| ImageStore::new(cx));

        let placeholder = theme.label_3;
        let search_placeholder = theme.label_3;
        let input_color = theme.label;
        let cursor = theme.accent;
        let selection = theme.selection;
        let scale = theme.scale;

        let toolbar_search = cx.new(|cx| {
            TextInput::new(
                cx,
                "搜索",
                12.0 * scale,
                input_color,
                search_placeholder,
                cursor,
                selection,
                28.0 * scale,
                26.0 * scale,
                10.0 * scale,
            )
        });
        let search_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "片名、剧名或关键词",
                13.0 * scale,
                input_color,
                placeholder,
                cursor,
                selection,
                36.0 * scale,
                32.0 * scale,
                12.0 * scale,
            )
        });
        let custom_name_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "例如 我的片源",
                13.0 * scale,
                input_color,
                placeholder,
                cursor,
                selection,
                32.0 * scale,
                10.0 * scale,
                10.0 * scale,
            )
        });
        let custom_url_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "https://example.com/api.php/provide/vod",
                12.0 * scale,
                input_color,
                placeholder,
                cursor,
                selection,
                32.0 * scale,
                10.0 * scale,
                10.0 * scale,
            )
        });
        let folder_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "/home/you/Videos/NeoTV",
                12.0 * scale,
                input_color,
                placeholder,
                cursor,
                selection,
                32.0 * scale,
                10.0 * scale,
                10.0 * scale,
            )
        });
        let anime_repo_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "https://raw.githubusercontent.com/Predidit/KazumiRules/main/",
                12.0 * scale,
                input_color,
                placeholder,
                cursor,
                selection,
                32.0 * scale,
                10.0 * scale,
                10.0 * scale,
            )
        });
        let rule_json_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "粘贴单条规则、规则数组，或 { \"rules\": [...] }",
                11.0 * scale,
                input_color,
                placeholder,
                cursor,
                selection,
                32.0 * scale,
                10.0 * scale,
                10.0 * scale,
            )
        });
        let trace_keyword_input = cx.new(|cx| {
            TextInput::new(
                cx,
                "比如 芙莉莲",
                13.0 * scale,
                input_color,
                placeholder,
                cursor,
                selection,
                32.0 * scale,
                10.0 * scale,
                10.0 * scale,
            )
        });

        cx.subscribe(
            &toolbar_search,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Changed(_) => cx.notify(),
                TextInputEvent::Submitted(value) => {
                    let value = value.trim().to_owned();
                    if !value.is_empty() {
                        this.search.query = value.clone();
                        this.search_input
                            .update(cx, |input, cx| input.set_value(value.clone(), cx));
                        this.navigate(Route::Search, cx);
                        this.run_search(value, cx);
                    }
                }
                TextInputEvent::Escaped => {}
            },
        )
        .detach();
        cx.subscribe(
            &anime_repo_input,
            |this, _input, event: &TextInputEvent, cx| {
                if let TextInputEvent::Submitted(value) = event {
                    let value = value.trim().to_owned();
                    let value = if value.is_empty() {
                        "https://raw.githubusercontent.com/Predidit/KazumiRules/main/".to_owned()
                    } else {
                        value
                    };
                    if !value.starts_with("http://") && !value.starts_with("https://") {
                        this.toast_error(
                            "无法保存仓库地址",
                            Some("仓库地址要以 http:// 或 https:// 开头".to_owned()),
                            cx,
                        );
                        return;
                    }
                    let mirror = this.settings_state.anime_settings.mirror.clone();
                    this.settings_state.anime_settings.repo_url = value.clone();
                    let entity = cx.entity().downgrade();
                    cx.spawn(async move |_this, cx| {
                        let outcome = api::anime::set_settings(Some(value), Some(mirror)).await;
                        let _ = entity.update(cx, |app, cx| match outcome {
                            Ok(()) => app.toast_success("已保存", cx),
                            Err(err) => {
                                let (title, _) = api::anime::describe_error(Some(&err));
                                app.toast_error("无法保存仓库地址", Some(title.to_owned()), cx);
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                }
            },
        )
        .detach();
        cx.subscribe(
            &trace_keyword_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Changed(_) => cx.notify(),
                TextInputEvent::Submitted(_) => this.run_rule_trace(cx),
                TextInputEvent::Escaped => {}
            },
        )
        .detach();
        cx.subscribe(
            &rule_json_input,
            |_this, _input, event: &TextInputEvent, cx| {
                if matches!(event, TextInputEvent::Changed(_)) {
                    cx.notify();
                }
            },
        )
        .detach();
        cx.subscribe(
            &search_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Changed(value) => {
                    this.search.query = value.clone();
                    if value.trim().is_empty() {
                        this.search.submitted.clear();
                        this.search.has_searched = false;
                        this.search.groups.clear();
                        this.search.anime_results.clear();
                        this.search.anime_searched = false;
                    }
                    cx.notify();
                }
                TextInputEvent::Submitted(value) => {
                    let value = value.trim().to_owned();
                    if !value.is_empty() {
                        this.submit_search(value, cx);
                    }
                }
                TextInputEvent::Escaped => {}
            },
        )
        .detach();
        cx.subscribe(
            &custom_name_input,
            |this, _input, event: &TextInputEvent, cx| {
                if let TextInputEvent::Submitted(_) = event {
                    this.add_custom_source_from_inputs(cx);
                }
            },
        )
        .detach();
        cx.subscribe(
            &custom_url_input,
            |this, _input, event: &TextInputEvent, cx| {
                if let TextInputEvent::Submitted(_) = event {
                    this.add_custom_source_from_inputs(cx);
                }
            },
        )
        .detach();

        let initial_dark = theme.dark;
        let initial_scale = settings.ui_scale;
        let window_maximized = window.is_maximized();
        let mut app = Self {
            theme_choice,
            system_dark,
            settings,
            theme,
            route: Route::Home,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            sidebar_open: true,
            sidebar_closing: false,
            sidebar_anim_gen: 0,
            input_style_dark: initial_dark,
            input_style_scale: initial_scale,
            window_maximized,
            scroll: ScrollHandle::new(),
            width: f32::from(window.viewport_size().width),
            height: f32::from(window.viewport_size().height),
            images,
            user,
            toolbar_search,
            search_input,
            custom_name_input,
            custom_url_input,
            folder_input,
            anime_repo_input,
            rule_json_input,
            trace_keyword_input,
            modal: None,
            modal_closing: false,
            toasts: Vec::new(),
            next_toast_id: 1,
            menu: None,
            focus_handle: cx.focus_handle(),
            home: HomeState::default(),
            browse: BrowseState::default(),
            search: SearchState::default(),
            library: {
                let mut lib = LibraryState::default();
                lib.history = history;
                lib.favourites = favourites;
                lib.downloads_running = lib.downloads.iter().any(api::is_download_running);
                lib
            },
            settings_state: SettingsState::default(),
            player: PlayerState::default(),
            source_overlay: SourceOverlayState::default(),
            anime_overlay: AnimeOverlayState::default(),
            download_picker: DownloadPickerState::default(),
            tick_loop_active: false,
        };
        crate::backend::media::preloader::PRELOADER
            .set_max_cache_size(app.settings.preloader_cache_size_mb * 1024 * 1024);
        crate::backend::media::preloader::PRELOADER
            .set_worker_count(app.settings.preloader_worker_count);
        for cached in app.user.speed.load("default") {
            app.search
                .latency
                .insert(cached.source_id, cached.latency_ms);
        }
        /* Tauri loads the download folder at shell mount so settings, history
        resume and the player's download tick all see the same list. */
        app.refresh_downloads(cx);
        app
    }

    pub fn refresh_input_styles(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let scale = theme.scale;
        self.toolbar_search.update(cx, |input, cx| {
            input.restyle(&theme, scale, 12.0, 28.0, 26.0, 10.0, cx)
        });
        self.search_input.update(cx, |input, cx| {
            input.restyle(&theme, scale, 13.0, 36.0, 32.0, 10.0, cx)
        });
        self.custom_name_input.update(cx, |input, cx| {
            input.restyle(&theme, scale, 13.0, 32.0, 10.0, 10.0, cx)
        });
        self.custom_url_input.update(cx, |input, cx| {
            input.restyle(&theme, scale, 12.0, 32.0, 10.0, 10.0, cx)
        });
        self.folder_input.update(cx, |input, cx| {
            input.restyle(&theme, scale, 12.0, 32.0, 10.0, 10.0, cx)
        });
        self.anime_repo_input.update(cx, |input, cx| {
            input.restyle(&theme, scale, 12.0, 32.0, 10.0, 10.0, cx)
        });
        self.rule_json_input.update(cx, |input, cx| {
            input.restyle(&theme, scale, 11.0, 32.0, 10.0, 10.0, cx)
        });
        self.trace_keyword_input.update(cx, |input, cx| {
            input.restyle(&theme, scale, 13.0, 32.0, 10.0, 10.0, cx)
        });
    }

    pub fn sidebar_visible(&self) -> bool {
        self.width >= 768.0 && self.sidebar_open
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let open = !self.sidebar_open;
        self.sidebar_open = open;
        self.sidebar_anim_gen = self.sidebar_anim_gen.wrapping_add(1);
        if open {
            self.sidebar_closing = false;
        } else {
            self.sidebar_closing = true;
            schedule_close(cx, 240, |app| {
                app.sidebar_closing = false;
                app.sidebar_open = false;
            });
        }
        cx.notify();
    }

    /// Width of the left chrome reserved outside the main column, matching the
    /// Svelte shell: 8px start margin + 232px panel + 8px gap.
    pub fn sidebar_total_width(&self) -> f32 {
        if self.sidebar_visible() {
            (8.0 + 232.0 + 8.0) * self.theme.scale
        } else {
            0.0
        }
    }

    /// Inner content width of a page after the sidebar, page gutters and the
    /// page's own max-width container. Poster grids size their cards from this
    /// while their column count still follows viewport breakpoints, like CSS.
    pub fn page_inner_width(&self, route: Route) -> f32 {
        let scale = self.theme.scale;
        let available = (self.width - self.sidebar_total_width()).max(120.0);
        let page_x = match route {
            Route::Home | Route::Browse => f32::from(self.theme.page_x(self.width)),
            _ => 20.0 * scale,
        };
        let max_w = match route {
            Route::Home | Route::Browse => 1536.0 * scale,
            Route::Search | Route::Library => 768.0 * scale,
            Route::Settings => 576.0 * scale,
            Route::Player => available,
        };
        (available.min(max_w) - page_x * 2.0).max(120.0)
    }

    pub fn pins(&self) -> Vec<PinnedFilter> {
        self.user.pins.load()
    }

    pub fn refresh_user_data(&mut self) {
        self.library.history = self.user.history();
        self.library.favourites = self.user.favourites();
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.route != route {
            self.nav_back.push(self.route);
            self.nav_forward.clear();
            if route != Route::Browse {
                self.browse.filters_open = false;
                self.browse.filters_closing = false;
            }
            self.route = route;
            self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        }
        if route == Route::Home && self.home.hot.is_empty() && !self.home.loading {
            self.load_home(cx);
        }
        if route == Route::Browse
            && self.browse.items.is_empty()
            && self.browse.anime_items.is_empty()
        {
            self.load_browse(cx, false);
        }
        if route == Route::Library {
            self.refresh_user_data();
            self.refresh_downloads(cx);
        }
        cx.notify();
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.nav_back.pop() {
            self.nav_forward.push(self.route);
            self.route = prev;
            self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            cx.notify();
        }
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.nav_forward.pop() {
            self.nav_back.push(self.route);
            self.route = next;
            self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            cx.notify();
        }
    }

    pub fn toast(
        &mut self,
        kind: ToastKind,
        title: impl Into<String>,
        description: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind,
            title: title.into(),
            description,
            exiting: false,
        });
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = entity.update(cx, |app, cx| {
                if let Some(toast) = app.toasts.iter_mut().find(|t| t.id == id) {
                    toast.exiting = true;
                    cx.notify();
                }
            });
            cx.background_executor()
                .timer(Duration::from_millis(170))
                .await;
            let _ = entity.update(cx, |app, cx| {
                app.toasts.retain(|t| t.id != id);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn toast_success(&mut self, title: impl Into<String>, cx: &mut Context<Self>) {
        self.toast(ToastKind::Success, title, None, cx);
    }

    pub fn toast_warning(&mut self, title: impl Into<String>, cx: &mut Context<Self>) {
        self.toast(ToastKind::Warning, title, None, cx);
    }

    pub fn toast_error(
        &mut self,
        title: impl Into<String>,
        description: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.toast(ToastKind::Error, title, description, cx);
    }

    pub fn show_modal(&mut self, info: ModalInfo, cx: &mut Context<Self>) {
        self.modal = Some(info);
        self.modal_closing = false;
        cx.notify();
    }

    pub fn apply_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.ui_scale = state::clamp_ui_scale(self.settings.ui_scale);
        self.theme = state::resolve_theme(
            self.theme_choice,
            self.sys_dark_now(cx),
            self.settings.ui_scale,
        );
        state::save_settings(&self.settings);
        cx.notify();
    }

    fn sys_dark_now(&self, _cx: &mut Context<Self>) -> bool {
        self.system_dark
    }

    pub fn modal_confirm(&mut self, cx: &mut Context<Self>) {
        if self.modal_closing {
            return;
        }
        let Some(modal) = self.modal.clone() else {
            return;
        };
        match &modal.action {
            ModalAction::ClearHistory => {
                self.user.storage.history_clear();
                self.refresh_user_data();
                self.toast_success("已清空观看记录", cx);
            }
            ModalAction::ClearSearchHistory => {
                self.search.history.clear();
                save_search_history(&self.search.history);
                self.toast_success("已清空搜索记录", cx);
            }
            ModalAction::RemoveCustomApi(index, _name) => {
                if *index < self.settings.custom_apis.len() {
                    self.settings.custom_apis.remove(*index);
                    state::save_settings(&self.settings);
                    self.toast_success("已删除自定义片源", cx);
                }
            }
            ModalAction::RemoveDownload(id) => {
                let id = id.clone();
                let entity = cx.entity().downgrade();
                cx.spawn(async move |_this, cx| {
                    let outcome = api::remove_download(&id).await;
                    let _ = entity.update(cx, |app, cx| {
                        match outcome {
                            Ok(()) => app.toast_success("已删除", cx),
                            Err(err) => app.toast_error("无法删除这个下载", Some(err), cx),
                        }
                        app.refresh_downloads(cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            ModalAction::DeleteAnimeRule(id) => {
                let id = id.clone();
                self.delete_anime_rule(id, cx);
            }
            ModalAction::ResetSettings => {
                self.settings = Settings::default();
                self.theme_choice = ThemeChoice::System;
                state::save_theme_choice(ThemeChoice::System);
                state::save_settings(&self.settings);
                self.theme = state::resolve_theme(
                    self.theme_choice,
                    self.system_dark,
                    self.settings.ui_scale,
                );
                crate::backend::media::preloader::PRELOADER
                    .set_max_cache_size(self.settings.preloader_cache_size_mb * 1024 * 1024);
                crate::backend::media::preloader::PRELOADER
                    .set_worker_count(self.settings.preloader_worker_count);
                self.toast_success("已恢复默认设置", cx);
            }
        }
        self.dismiss_modal(cx);
    }

    pub fn image_element(
        &mut self,
        src: &str,
        referer: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.image_element_rounded(src, referer, None, cx)
    }

    pub fn image_element_rounded(
        &mut self,
        src: &str,
        referer: Option<&str>,
        radius: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        crate::components::cached_image::want_image(&self.images, cx, src, referer);
        let store = self.images.read(cx);
        cover_image(&self.theme, &store, src, radius)
    }

    pub fn open_source_overlay(&mut self, subject: DoubanSubject, cx: &mut Context<Self>) {
        self.source_overlay = SourceOverlayState {
            open: true,
            item: Some(subject.clone()),
            loading: true,
            ..Default::default()
        };
        self.load_source_overlay(cx);
    }

    pub fn menu_at(&mut self, x: f32, y: f32, entries: Vec<MenuEntry>) {
        self.menu = Some(MenuState {
            closing: false,
            x,
            y,
            entries,
        });
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        if menu.closing {
            return;
        }
        menu.closing = true;
        cx.notify();
        schedule_close(cx, 140, |app| {
            if app.menu.as_ref().is_some_and(|menu| menu.closing) {
                app.menu = None;
            }
        });
    }

    pub fn dismiss_modal(&mut self, cx: &mut Context<Self>) {
        if self.modal.is_none() || self.modal_closing {
            return;
        }
        self.modal_closing = true;
        cx.notify();
        schedule_close(cx, 180, |app| {
            if app.modal_closing {
                app.modal = None;
                app.modal_closing = false;
            }
        });
    }

    pub fn close_select_overlay(&mut self, cx: &mut Context<Self>) {
        let Some(overlay) = self.settings_state.open_select.as_mut() else {
            return;
        };
        if overlay.closing {
            return;
        }
        overlay.closing = true;
        cx.notify();
        schedule_close(cx, 140, |app| {
            if app
                .settings_state
                .open_select
                .as_ref()
                .is_some_and(|overlay| overlay.closing)
            {
                app.settings_state.open_select = None;
            }
        });
    }

    pub fn close_browse_filters(&mut self, cx: &mut Context<Self>) {
        if !self.browse.filters_open || self.browse.filters_closing {
            return;
        }
        self.browse.filters_closing = true;
        cx.notify();
        schedule_close(cx, 180, |app| {
            if app.browse.filters_closing {
                app.browse.filters_open = false;
                app.browse.filters_closing = false;
            }
        });
    }

    pub fn close_download_picker(&mut self, cx: &mut Context<Self>) {
        if !self.download_picker.open || self.download_picker.closing {
            return;
        }
        self.download_picker.closing = true;
        cx.notify();
        schedule_close(cx, 190, |app| {
            if app.download_picker.closing {
                app.download_picker.open = false;
                app.download_picker.closing = false;
            }
        });
    }

    pub fn close_rule_manager(&mut self, cx: &mut Context<Self>) {
        if !self.settings_state.manager_open || self.settings_state.manager_closing {
            return;
        }
        self.settings_state.manager_closing = true;
        cx.notify();
        schedule_close(cx, 190, |app| {
            if app.settings_state.manager_closing {
                app.settings_state.manager_open = false;
                app.settings_state.manager_closing = false;
            }
        });
    }

    pub fn close_rule_trace(&mut self, cx: &mut Context<Self>) {
        if !self.settings_state.trace_open || self.settings_state.trace_closing {
            return;
        }
        self.settings_state.trace_closing = true;
        cx.notify();
        schedule_close(cx, 190, |app| {
            if app.settings_state.trace_closing {
                app.settings_state.trace_open = false;
                app.settings_state.trace_closing = false;
            }
        });
    }

    pub fn close_rule_shop(&mut self, cx: &mut Context<Self>) {
        if !self.settings_state.shop_open || self.settings_state.shop_closing {
            return;
        }
        self.settings_state.shop_closing = true;
        cx.notify();
        schedule_close(cx, 190, |app| {
            if app.settings_state.shop_closing {
                app.settings_state.shop_open = false;
                app.settings_state.shop_closing = false;
            }
        });
    }

    pub fn close_player_settings(&mut self, cx: &mut Context<Self>) {
        if !self.player.show_settings || self.player.settings_closing {
            return;
        }
        self.player.settings_closing = true;
        cx.notify();
        schedule_close(cx, 160, |app| {
            if app.player.settings_closing {
                app.player.show_settings = false;
                app.player.settings_closing = false;
            }
        });
    }

    pub fn handle_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let primary = mods.control || mods.platform || mods.alt;

        // Do not intercept text editing while one of our text fields owns focus.
        let focused = window.focused(cx);
        let text_focused = focused.as_ref().map_or(false, |handle| {
            handle == &self.toolbar_search.read(cx).focus_handle_clone()
                || handle == &self.search_input.read(cx).focus_handle_clone()
                || handle == &self.custom_name_input.read(cx).focus_handle_clone()
                || handle == &self.custom_url_input.read(cx).focus_handle_clone()
                || handle == &self.folder_input.read(cx).focus_handle_clone()
                || handle == &self.anime_repo_input.read(cx).focus_handle_clone()
                || handle == &self.rule_json_input.read(cx).focus_handle_clone()
                || handle == &self.trace_keyword_input.read(cx).focus_handle_clone()
        });

        if key == "," && (mods.control || mods.platform) {
            self.navigate(Route::Settings, cx);
            cx.stop_propagation();
            return;
        }
        if key == "f" && (mods.control || mods.platform) {
            if self.route == Route::Search {
                self.search_input
                    .update(cx, |input, cx| input.focus_and_select(window, cx));
            } else {
                self.toolbar_search
                    .update(cx, |input, cx| input.focus_and_select(window, cx));
            }
            cx.stop_propagation();
            return;
        }

        if key == "escape" {
            let search_handle = self.search_input.read(cx).focus_handle_clone();
            let toolbar_handle = self.toolbar_search.read(cx).focus_handle_clone();
            let search_focused = focused
                .as_ref()
                .is_some_and(|handle| handle == &search_handle || handle == &toolbar_handle);

            if self.settings_state.open_select.is_some() {
                self.close_select_overlay(cx);
            } else if self.settings_state.trace_open {
                self.close_rule_trace(cx);
            } else if self.settings_state.manager_open {
                self.close_rule_manager(cx);
            } else if self.settings_state.shop_open {
                self.close_rule_shop(cx);
            } else if self.menu.is_some() {
                self.close_menu(cx);
            } else if self.modal.is_some() {
                self.dismiss_modal(cx);
            } else if self.download_picker.open {
                self.close_download_picker(cx);
            } else if self.browse.filters_open {
                self.close_browse_filters(cx);
            } else if self.anime_overlay.open {
                self.close_anime_overlay(cx);
            } else if self.source_overlay.open {
                self.close_source_overlay(cx);
            } else if search_focused {
                if focused.as_ref() == Some(&search_handle) {
                    let has_value = !self.search_input.read(cx).value().is_empty();
                    if has_value {
                        self.search_input
                            .update(cx, |input, cx| input.clear(window, cx));
                    } else {
                        window.blur(cx);
                    }
                } else {
                    let has_value = !self.toolbar_search.read(cx).value().is_empty();
                    if has_value {
                        self.toolbar_search
                            .update(cx, |input, cx| input.clear(window, cx));
                    } else {
                        window.blur(cx);
                    }
                }
            } else if self.route == Route::Player {
                if self.player.show_settings {
                    self.close_player_settings(cx);
                } else if window.is_fullscreen() {
                    window.toggle_fullscreen();
                } else {
                    self.leave_player(cx);
                }
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if text_focused {
            return;
        }

        if self.route != Route::Player {
            return;
        }

        // Player shortcuts (mirrors VideoPlayer.svelte handleKeydown).
        if key == " " || key == "k" {
            self.toggle_play(cx);
            cx.stop_propagation();
        } else if key == "arrowleft" || key == "j" {
            self.seek_relative(-10.0, cx);
            cx.stop_propagation();
        } else if key == "arrowright" || key == "l" {
            self.seek_relative(10.0, cx);
            cx.stop_propagation();
        } else if key == "arrowup" {
            self.set_volume((self.player.volume + 0.05).min(1.0), cx);
            cx.stop_propagation();
        } else if key == "arrowdown" {
            self.set_volume((self.player.volume - 0.05).max(0.0), cx);
            cx.stop_propagation();
        } else if key == "m" {
            self.toggle_mute(cx);
            cx.stop_propagation();
        } else if key == "f" && !primary {
            window.toggle_fullscreen();
            self.player.fullscreen = window.is_fullscreen();
            cx.notify();
            cx.stop_propagation();
        } else if key == "d" && !primary {
            self.player.show_debug = !self.player.show_debug;
            self.player.show_controls = true;
            cx.notify();
            cx.stop_propagation();
        } else if key == "[" {
            self.set_speed((self.player.speed - 0.25).max(0.25), cx);
            cx.stop_propagation();
        } else if key == "]" {
            self.set_speed((self.player.speed + 0.25).min(4.0), cx);
            cx.stop_propagation();
        }
    }
}

fn schedule_close(
    cx: &mut Context<NeoApp>,
    duration_ms: u64,
    finish: impl FnOnce(&mut NeoApp) + 'static,
) {
    let entity = cx.entity().downgrade();
    cx.spawn(async move |_this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(duration_ms))
            .await;
        let _ = entity.update(cx, |app, cx| {
            finish(app);
            cx.notify();
        });
    })
    .detach();
}

pub fn is_window_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
    )
}

impl Render for NeoApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        self.width = f32::from(size.width);
        self.height = f32::from(size.height);
        let system_dark = is_window_dark(window);
        if system_dark != self.system_dark {
            self.system_dark = system_dark;
            self.theme =
                state::resolve_theme(self.theme_choice, system_dark, self.settings.ui_scale);
        }
        self.theme.scale = self.settings.ui_scale;
        let style_dark = self.theme.dark;
        let style_scale = self.settings.ui_scale;
        if self.input_style_dark != style_dark
            || (self.input_style_scale - style_scale).abs() > 0.001
        {
            self.input_style_dark = style_dark;
            self.input_style_scale = style_scale;
            self.refresh_input_styles(cx);
        }
        if window.focused(cx).is_none() {
            let handle = self.focus_handle.clone();
            handle.focus(window, cx);
        }

        if self.route == Route::Player {
            let mut root = div()
                .id("app-root")
                .key_context("NeoTV")
                .track_focus(&self.focus_handle)
                .on_key_down(cx.listener(Self::handle_key_down))
                .relative()
                .size_full()
                .bg(self.theme.player_bg)
                .text_color(self.theme.label)
                .font_family("Noto Sans CJK SC")
                .child(self.render_player(window, cx));
            root = self.with_window_resize_handles(root);
            root = self.render_global_overlays(root, cx);
            return root.into_any_element();
        }

        let narrow = self.width < 768.0;
        let sidebar_visible = !narrow && self.sidebar_open;

        let mut shell = div()
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .bg(self.theme.bg)
            .text_color(self.theme.label)
            .font_family("Noto Sans CJK SC")
            .overflow_hidden();

        if !narrow && (self.sidebar_open || self.sidebar_closing) {
            shell = shell.child(self.render_sidebar(cx));
        }

        let mut main_col = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_hidden();

        let route = self.route;
        let content = match route {
            Route::Home => self.render_home(cx),
            Route::Browse => self.render_browse(cx),
            Route::Search => self.render_search(cx),
            Route::Library => self.render_library(cx),
            Route::Settings => self.render_settings(cx),
            Route::Player => unreachable!(),
        };
        let theme = self.theme.clone();
        let (max_w, pad, pb) = match route {
            Route::Home => (theme.s(1536.0), theme.page_x(self.width), theme.s(40.0)),
            Route::Browse => (theme.s(1536.0), theme.page_x(self.width), theme.s(48.0)),
            Route::Search | Route::Library => (theme.s(768.0), theme.s(20.0), theme.s(64.0)),
            Route::Settings => (theme.s(576.0), theme.s(20.0), theme.s(64.0)),
            Route::Player => unreachable!(),
        };
        let bottom_extra = if sidebar_visible {
            theme.s(24.0)
        } else {
            theme.s(96.0)
        };
        let inner = div().relative().w_full().child(content);
        // Always keep the page-enter wrapper in the tree: swapping it in and out
        // changes child element paths and resets springs (e.g. segmented thumbs)
        // whenever 视觉效果 toggles between 精简 and 完整.
        let animated = crate::ui::rise_in_opt(
            SharedString::from(format!("page-enter-{:?}", route)),
            inner,
            220,
            5.0,
            !self.settings.lean_effects(),
        )
        .into_any_element();
        let framed = div()
            .w_full()
            .max_w(max_w)
            .px(pad)
            .pt(theme.s(16.0))
            .pb(pb)
            .child(animated);

        let scroller = div()
            .id("main-scroll")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(theme.s(56.0))
                    .pb(bottom_extra)
                    .child(framed),
            );

        main_col = main_col.child(scroller);

        // Scroll edge fades: content dissolves under the floating toolbar and
        // behind the compact tab bar instead of being cut off with a hard line.
        let mut top_fade = theme.bg;
        top_fade.a = 0.0;
        let scroll_y = (-f32::from(self.scroll.offset().y)).max(0.0);
        let top_fade_target = (scroll_y / (24.0 * theme.scale)).clamp(0.0, 1.0);
        let max_scroll_y = f32::from(self.scroll.max_offset().y);
        let bottom_fade_target = if max_scroll_y > 1.0 && scroll_y >= max_scroll_y - 4.0 {
            0.0
        } else {
            1.0
        };
        let top_fade_el = div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .h(theme.s(56.0))
            .bg(gpui::linear_gradient(
                0.0,
                gpui::linear_color_stop(top_fade, 0.0),
                gpui::linear_color_stop(theme.bg, 1.0),
            ));
        main_col = main_col.child(crate::ui::effects::animate_spring(
            "main-scroll-top-fade",
            top_fade_el,
            crate::ui::effects::spring_smooth(),
            None,
            top_fade_target,
            |el, value| el.opacity(value.clamp(0.0, 1.0)),
        ));
        let bottom_fade_el = div()
            .absolute()
            .bottom(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .h(theme.s(if narrow { 132.0 } else { 96.0 }))
            .bg(gpui::linear_gradient(
                180.0,
                gpui::linear_color_stop(top_fade, 0.0),
                gpui::linear_color_stop(theme.bg, 1.0),
            ));
        main_col = main_col.child(crate::ui::effects::animate_spring(
            "main-scroll-bottom-fade",
            bottom_fade_el,
            crate::ui::effects::spring_smooth(),
            None,
            bottom_fade_target,
            |el, value| el.opacity(value.clamp(0.0, 1.0)),
        ));

        if narrow {
            main_col = main_col.child(self.render_tab_bar(cx));
        }
        // Toolbar is painted last so it stays above the scrolling page.
        main_col = main_col.child(self.render_toolbar(narrow, sidebar_visible, cx));

        shell = shell.child(main_col);
        let mut root = div()
            .id("app-root")
            .key_context("NeoTV")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .bg(self.theme.bg)
            .child(shell);
        root = self.with_window_resize_handles(root);
        root = self.render_global_overlays(root, cx);
        root.into_any_element()
    }
}

impl NeoApp {
    fn with_window_resize_handles(
        &self,
        mut root: gpui::Stateful<gpui::Div>,
    ) -> gpui::Stateful<gpui::Div> {
        if self.settings.use_system_decorations
            || !cfg!(any(
                target_os = "linux",
                target_os = "windows",
                target_os = "macos"
            ))
        {
            return root;
        }
        let edge = (6.0 * self.theme.scale)
            .min(self.width.min(self.height) / 4.0)
            .max(1.0);
        let specs = [
            (
                "resize-top",
                (self.width - edge * 2.0).max(0.0),
                edge,
                Some(edge),
                None,
                Some(0.0),
                None,
                gpui::ResizeEdge::Top,
            ),
            (
                "resize-bottom",
                (self.width - edge * 2.0).max(0.0),
                edge,
                Some(edge),
                None,
                None,
                Some(0.0),
                gpui::ResizeEdge::Bottom,
            ),
            (
                "resize-left",
                edge,
                (self.height - edge * 2.0).max(0.0),
                Some(0.0),
                None,
                Some(edge),
                None,
                gpui::ResizeEdge::Left,
            ),
            (
                "resize-right",
                edge,
                (self.height - edge * 2.0).max(0.0),
                None,
                Some(0.0),
                Some(edge),
                None,
                gpui::ResizeEdge::Right,
            ),
            (
                "resize-top-left",
                edge,
                edge,
                Some(0.0),
                None,
                Some(0.0),
                None,
                gpui::ResizeEdge::TopLeft,
            ),
            (
                "resize-top-right",
                edge,
                edge,
                None,
                Some(0.0),
                Some(0.0),
                None,
                gpui::ResizeEdge::TopRight,
            ),
            (
                "resize-bottom-left",
                edge,
                edge,
                Some(0.0),
                None,
                None,
                Some(0.0),
                gpui::ResizeEdge::BottomLeft,
            ),
            (
                "resize-bottom-right",
                edge,
                edge,
                None,
                Some(0.0),
                None,
                Some(0.0),
                gpui::ResizeEdge::BottomRight,
            ),
        ];
        for (id, w, h, left, right, top, bottom, resize_edge) in specs {
            let mut strip = div()
                .id(id)
                .absolute()
                .w(px(w))
                .h(px(h))
                .occlude()
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| {
                    window.start_window_resize(resize_edge);
                });
            if let Some(value) = left {
                strip = strip.left(px(value));
            }
            if let Some(value) = right {
                strip = strip.right(px(value));
            }
            if let Some(value) = top {
                strip = strip.top(px(value));
            }
            if let Some(value) = bottom {
                strip = strip.bottom(px(value));
            }
            root = root.child(strip);
        }
        root
    }

    fn render_global_overlays(
        &mut self,
        mut root: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        // Page-level scroll-to-top sits under all dialogs, menus and modals.
        if self.route == Route::Browse && (-f32::from(self.scroll.offset().y)) > self.height * 1.25 {
            let theme = self.theme.clone();
            let entity = cx.entity().downgrade();
            let bottom = if self.width < 768.0 {
                theme.s(104.0)
            } else {
                theme.s(44.0)
            };
            root = root.child(
                div()
                    .id("browse-scroll-top")
                    .absolute()
                    .right(theme.s(12.0))
                    .bottom(bottom)
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(theme.s(44.0))
                    .rounded_full()
                    .bg(theme.glass)
                    .border_1()
                    .border_color(theme.glass_line)
                    .text_color(theme.label_2)
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone())
                            .inset(),
                        gpui::BoxShadow::new(px(0.0), px(10.0), theme.glass_shadow.clone())
                            .blur_radius(theme.s(30.0)),
                    ])
                    .cursor(gpui::CursorStyle::PointingHand)
                    .motion_hover(|s| s.text_color(theme.label))
                    .on_click(move |_, _, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
                            cx.notify();
                        });
                    })
                    .child(crate::ui::icons::Icon::ArrowUp.el(
                        17.0 * theme.scale,
                        theme.label_2,
                        true,
                    )),
            );
        }
        // Context menu
        if self.menu.is_some() {
            let menu = self.render_menu(cx);
            root = root.child(menu);
        }
        // Source / anime overlays are full-window dialogs.
        if self.settings_state.open_select.is_some() {
            let menu = self.render_select_overlay(cx);
            root = root.child(menu);
        }
        if self.route == Route::Browse && self.browse.filters_open {
            let sheet = self.render_browse_filter_sheet(cx);
            root = root.child(sheet);
        }
        if self.source_overlay.open {
            let overlay = self.render_source_overlay(cx);
            root = root.child(overlay);
        }
        if self.anime_overlay.open {
            let overlay = self.render_anime_overlay(cx);
            root = root.child(overlay);
        }
        if self.download_picker.open {
            let overlay = self.render_download_picker(cx);
            root = root.child(overlay);
        }
        if self.settings_state.shop_open {
            let shop = self.render_rule_shop(cx);
            root = root.child(shop);
        }
        if self.settings_state.manager_open {
            let manager = self.render_rule_manager(cx);
            root = root.child(manager);
        }
        if self.settings_state.trace_open {
            let trace = self.render_rule_trace(cx);
            root = root.child(trace);
        }
        if self.modal.is_some() {
            let modal = self.render_modal(cx);
            root = root.child(modal);
        }
        if !self.toasts.is_empty() {
            let toasts = self.render_toasts(cx);
            root = root.child(toasts);
        }
        root
    }
}
