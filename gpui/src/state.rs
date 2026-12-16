//! Application state shared by the native screens: persisted settings, theme,
//! history / favourites / pins, downloads, toasts and modal dialogs.

use serde::{Deserialize, Serialize};

use crate::api::ApiSite;
pub use crate::backend::storage::{
    FavouriteItem, HistoryItem, PinsStorage, SpeedCacheStorage, Storage,
};
use crate::theme::Theme;

pub const UI_SCALE_OPTIONS: &[(f32, &str)] =
    &[(0.9, "90%"), (1.0, "100%"), (1.1, "110%"), (1.25, "125%")];

pub fn default_settings() -> Settings {
    Settings {
        selected_apis: None,
        custom_apis: Vec::new(),
        yellow_filter_enabled: true,
        ad_filtering_enabled: true,
        autoplay_enabled: true,
        autoplay_next_episode: true,
        landscape_on_play: true,
        commentary_filter_enabled: true,
        preloader_cache_size_mb: 512,
        preloader_worker_count: 6,
        follow_system_accent: false,
        reduce_effects: "auto".to_owned(),
        use_system_decorations: false,
        ui_scale: 1.0,
        desktop_layout: false,
        fit: "contain".to_owned(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub selected_apis: Option<Vec<String>>,
    #[serde(default)]
    pub custom_apis: Vec<ApiSite>,
    #[serde(default = "yes")]
    pub yellow_filter_enabled: bool,
    #[serde(default = "yes")]
    pub ad_filtering_enabled: bool,
    #[serde(default = "yes")]
    pub autoplay_enabled: bool,
    #[serde(default = "yes")]
    pub autoplay_next_episode: bool,
    #[serde(default = "yes")]
    pub landscape_on_play: bool,
    #[serde(default = "yes")]
    pub commentary_filter_enabled: bool,
    #[serde(default = "default_cache_mb")]
    pub preloader_cache_size_mb: u64,
    #[serde(default = "default_workers")]
    pub preloader_worker_count: usize,
    #[serde(default)]
    pub follow_system_accent: bool,
    #[serde(default = "default_effects", deserialize_with = "de_effects")]
    pub reduce_effects: String,
    #[serde(default)]
    pub use_system_decorations: bool,
    #[serde(default = "default_scale")]
    pub ui_scale: f32,
    #[serde(default)]
    pub desktop_layout: bool,
    #[serde(default = "default_fit")]
    pub fit: String,
}

fn yes() -> bool {
    true
}
fn default_effects() -> String {
    "auto".to_owned()
}
fn de_effects<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::Bool(true) => "on".to_owned(),
        serde_json::Value::Bool(false) => "auto".to_owned(),
        serde_json::Value::String(s) if matches!(s.as_str(), "auto" | "on" | "off") => s,
        _ => "auto".to_owned(),
    })
}
fn default_cache_mb() -> u64 {
    512
}
fn default_workers() -> usize {
    6
}
fn default_scale() -> f32 {
    1.0
}
fn default_fit() -> String {
    "contain".to_owned()
}

impl Settings {
    pub fn selected_apis(&self) -> Vec<String> {
        self.selected_apis
            .clone()
            .unwrap_or_else(|| API_DEFAULT.iter().map(|s| (*s).to_owned()).collect())
    }
    pub fn is_api_selected(&self, key: &str) -> bool {
        self.selected_apis().iter().any(|k| k == key)
    }
    pub fn lean_effects(&self) -> bool {
        self.reduce_effects == "on"
    }
}

const API_DEFAULT: &[&str] = &["dyttzy", "bfzy", "ruyi", "wujin", "ffzy"];
const API_DEFAULT_STRINGS: [&str; 5] = ["dyttzy", "bfzy", "ruyi", "wujin", "ffzy"];

fn default_apis() -> Vec<String> {
    API_DEFAULT_STRINGS
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

impl Default for Settings {
    fn default() -> Self {
        let mut s = default_settings();
        s.selected_apis = Some(default_apis());
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    Dark,
    System,
}

#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub title: String,
    pub description: Option<String>,
    pub exiting: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Warning,
    Error,
}

#[derive(Clone)]
pub struct ModalInfo {
    pub title: String,
    pub content: String,
    pub confirm_text: Option<String>,
    pub cancel_text: Option<String>,
    pub action: ModalAction,
}

#[derive(Clone)]
pub enum ModalAction {
    ClearHistory,
    ClearSearchHistory,
    RemoveCustomApi(usize, String),
    RemoveDownload(String),
    DeleteAnimeRule(String),
    ResetSettings,
}

/// Persisted user data owned by the process.
pub struct UserData {
    pub storage: Storage,
    pub pins: PinsStorage,
    pub speed: SpeedCacheStorage,
}

impl UserData {
    pub fn new(dir: std::path::PathBuf) -> Self {
        std::fs::create_dir_all(&dir).ok();
        Self {
            storage: Storage::new(dir.clone()),
            pins: PinsStorage::new(dir.clone()),
            speed: SpeedCacheStorage::new(dir.clone()),
        }
    }

    pub fn history(&self) -> Vec<HistoryItem> {
        self.storage.history_get_all()
    }

    pub fn favourites(&self) -> Vec<FavouriteItem> {
        self.storage.favourites_get_all()
    }
}

pub fn load_settings() -> Settings {
    let path = crate::backend::paths::app_data_dir().join("settings.json");
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &Settings) {
    let path = crate::backend::paths::app_data_dir().join("settings.json");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(encoded) = serde_json::to_vec_pretty(settings) {
        let _ = std::fs::write(path, encoded);
    }
}

pub fn theme_choice() -> ThemeChoice {
    let path = crate::backend::paths::app_data_dir().join("theme.txt");
    match std::fs::read_to_string(path).ok().as_deref().map(str::trim) {
        Some("light") => ThemeChoice::Light,
        Some("dark") => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    }
}

pub fn save_theme_choice(choice: ThemeChoice) {
    let path = crate::backend::paths::app_data_dir().join("theme.txt");
    let text = match choice {
        ThemeChoice::Light => "light",
        ThemeChoice::Dark => "dark",
        ThemeChoice::System => "system",
    };
    let _ = std::fs::write(path, text);
}

pub fn resolve_theme(choice: ThemeChoice, system_dark: bool, scale: f32) -> Theme {
    let dark = match choice {
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
        ThemeChoice::System => system_dark,
    };
    if dark {
        Theme::dark(scale)
    } else {
        Theme::light(scale)
    }
}

pub fn clamp_ui_scale(value: f32) -> f32 {
    if !value.is_finite() {
        return 1.0;
    }
    value.clamp(0.85, 1.45)
}
