//! Kazumi rule schema and the mod's IPC data model.
//!
//! The JSON is *literally* Kazumi's plugin schema (Kazumi
//! `lib/plugins/plugins.dart`), Kazumi spellings included (`muliSources`). Every
//! struct keeps unknown keys in a flattened map so importing and re-exporting a
//! rule round-trips fields this mod does not understand yet.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::error::{AnimeError, AnimeResult};
use super::jsonpath::JsonPath;

pub const DEFAULT_REPO_URL: &str = "https://raw.githubusercontent.com/Predidit/KazumiRules/main/";
pub const MIRROR_DIRECT: &str = "direct";
pub const MIRROR_GH_PROXY: &str = "ghProxy";
pub const MIRROR_GHFAST: &str = "ghfast";
pub const GH_PROXY_PREFIX: &str = "https://gh-proxy.org/";
pub const GHFAST_PREFIX: &str = "https://ghfast.top/";

fn default_api() -> String {
    "1".to_owned()
}

fn default_type() -> String {
    "anime".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_mode() -> String {
    "xpath".to_owned()
}

fn default_method() -> String {
    "GET".to_owned()
}

fn default_body_type() -> String {
    "none".to_owned()
}

fn default_format() -> String {
    "nested".to_owned()
}

fn default_list_path() -> String {
    "$.data[*]".to_owned()
}

fn default_name_path() -> String {
    "$.name".to_owned()
}

fn default_source_path() -> String {
    "$.url".to_owned()
}

fn default_roads_path() -> String {
    "$.data.roads[*]".to_owned()
}

fn default_episodes_path() -> String {
    "$.episodes[*]".to_owned()
}

fn default_episode_url_path() -> String {
    "$.url".to_owned()
}

fn default_road_separator() -> String {
    "$$$".to_owned()
}

fn default_episode_separator() -> String {
    "#".to_owned()
}

fn default_field_separator() -> String {
    "$".to_owned()
}

fn default_captcha_type() -> i64 {
    1
}

/// Kazumi `lib/plugins/api_rule_config.dart` → `ApiRequestConfig`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiRequestConfig {
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Map<String, Value>,
    #[serde(default)]
    pub query: Map<String, Value>,
    #[serde(default = "default_body_type")]
    pub body_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for ApiRequestConfig {
    fn default() -> Self {
        Self {
            method: default_method(),
            url: String::new(),
            headers: Map::new(),
            query: Map::new(),
            body_type: default_body_type(),
            body: None,
            extra: Map::new(),
        }
    }
}

/// Kazumi `ApiSearchConfig`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiSearchConfig {
    #[serde(default)]
    pub request: ApiRequestConfig,
    #[serde(default = "default_list_path")]
    pub list_path: String,
    #[serde(default = "default_name_path")]
    pub name_path: String,
    #[serde(default = "default_source_path")]
    pub source_path: String,
    #[serde(default)]
    pub source_template: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for ApiSearchConfig {
    fn default() -> Self {
        Self {
            request: ApiRequestConfig::default(),
            list_path: default_list_path(),
            name_path: default_name_path(),
            source_path: default_source_path(),
            source_template: String::new(),
            extra: Map::new(),
        }
    }
}

/// Kazumi `ApiEpisodePageConfig`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiEpisodePageConfig {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub query: Map<String, Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Kazumi `ApiChapterConfig`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiChapterConfig {
    #[serde(default)]
    pub request: ApiRequestConfig,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default = "default_roads_path")]
    pub roads_path: String,
    #[serde(default = "default_name_path")]
    pub road_name_path: String,
    #[serde(default = "default_episodes_path")]
    pub episodes_path: String,
    #[serde(default = "default_name_path")]
    pub episode_name_path: String,
    #[serde(default = "default_episode_url_path")]
    pub episode_url_path: String,
    #[serde(default)]
    pub road_names_path: String,
    #[serde(default)]
    pub road_episodes_path: String,
    #[serde(default = "default_road_separator")]
    pub road_separator: String,
    #[serde(default = "default_episode_separator")]
    pub episode_separator: String,
    #[serde(default = "default_field_separator")]
    pub field_separator: String,
    #[serde(default)]
    pub variables: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode_page: Option<ApiEpisodePageConfig>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for ApiChapterConfig {
    fn default() -> Self {
        Self {
            request: ApiRequestConfig::default(),
            format: default_format(),
            roads_path: default_roads_path(),
            road_name_path: default_name_path(),
            episodes_path: default_episodes_path(),
            episode_name_path: default_name_path(),
            episode_url_path: default_episode_url_path(),
            road_names_path: String::new(),
            road_episodes_path: String::new(),
            road_separator: default_road_separator(),
            episode_separator: default_episode_separator(),
            field_separator: default_field_separator(),
            variables: Map::new(),
            episode_page: None,
            extra: Map::new(),
        }
    }
}

/// Kazumi `AntiCrawlerConfig`. Detection only: this mod never solves a captcha.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntiCrawlerConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_captcha_type")]
    pub captcha_type: i64,
    #[serde(default)]
    pub captcha_image: String,
    #[serde(default)]
    pub captcha_input: String,
    #[serde(default)]
    pub captcha_button: String,
    #[serde(default = "default_captcha_type")]
    pub captcha_detect_type: i64,
    #[serde(default)]
    pub captcha_detect_value: String,
    #[serde(default)]
    pub captcha_script: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for AntiCrawlerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            captcha_type: default_captcha_type(),
            captcha_image: String::new(),
            captcha_input: String::new(),
            captcha_button: String::new(),
            captcha_detect_type: default_captcha_type(),
            captcha_detect_value: String::new(),
            captcha_script: String::new(),
            extra: Map::new(),
        }
    }
}

/// A Kazumi plugin rule, field for field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KazumiRule {
    #[serde(default = "default_api")]
    pub api: String,
    #[serde(rename = "type", default = "default_type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default = "default_true")]
    pub muli_sources: bool,
    #[serde(default = "default_true")]
    pub use_webview: bool,
    #[serde(default = "default_true")]
    pub use_native_player: bool,
    #[serde(default)]
    pub use_post: bool,
    #[serde(default)]
    pub use_legacy_parser: bool,
    #[serde(default)]
    pub ad_blocker: bool,
    #[serde(default)]
    pub user_agent: String,
    #[serde(rename = "baseURL", default)]
    pub base_url: String,
    #[serde(rename = "searchURL", default)]
    pub search_url: String,
    #[serde(default)]
    pub search_list: String,
    #[serde(default)]
    pub search_name: String,
    #[serde(default)]
    pub search_result: String,
    #[serde(default)]
    pub chapter_roads: String,
    #[serde(default)]
    pub chapter_result: String,
    #[serde(default)]
    pub referer: String,
    #[serde(default = "default_mode")]
    pub search_mode: String,
    #[serde(default = "default_mode")]
    pub chapter_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_api_config: Option<ApiSearchConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_api_config: Option<ApiChapterConfig>,
    #[serde(default)]
    pub anti_crawler_config: AntiCrawlerConfig,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for KazumiRule {
    fn default() -> Self {
        Self {
            api: default_api(),
            kind: default_type(),
            name: String::new(),
            version: String::new(),
            muli_sources: true,
            use_webview: true,
            use_native_player: true,
            use_post: false,
            use_legacy_parser: false,
            ad_blocker: false,
            user_agent: String::new(),
            base_url: String::new(),
            search_url: String::new(),
            search_list: String::new(),
            search_name: String::new(),
            search_result: String::new(),
            chapter_roads: String::new(),
            chapter_result: String::new(),
            referer: String::new(),
            search_mode: default_mode(),
            chapter_mode: default_mode(),
            search_api_config: None,
            chapter_api_config: None,
            anti_crawler_config: AntiCrawlerConfig::default(),
            extra: Map::new(),
        }
    }
}

impl KazumiRule {
    /// Kazumi `pluginNameKey`: the lowercased name is the rule id.
    pub fn id(&self) -> String {
        self.name.trim().to_lowercase()
    }

    /// Kazumi `RuleMode.normalize` and friends, applied after every parse so a
    /// hand-edited rule cannot put the engine into an unknown mode.
    pub fn normalize(&mut self) {
        self.search_mode = normalize_mode(&self.search_mode);
        self.chapter_mode = normalize_mode(&self.chapter_mode);
        self.name = self.name.trim().to_owned();
        self.base_url = self.base_url.trim().to_owned();
        if let Some(config) = self.search_api_config.as_mut() {
            config.request.normalize();
        }
        if let Some(config) = self.chapter_api_config.as_mut() {
            config.request.normalize();
            config.format = if config.format == "delimited" {
                "delimited".to_owned()
            } else {
                "nested".to_owned()
            };
        }
    }

    /// `true` when search results come from a JSON API instead of XPath.
    pub fn uses_api_search(&self) -> bool {
        self.search_mode == "api"
    }

    pub fn uses_api_chapters(&self) -> bool {
        self.chapter_mode == "api"
    }

    /// UA used for search, chapter and media requests; `""` means app default.
    pub fn effective_user_agent(&self) -> &str {
        let agent = self.user_agent.trim();
        if agent.is_empty() {
            crate::http::BROWSER_USER_AGENT
        } else {
            agent
        }
    }

    /// Referer for playback/media requests (Kazumi `buildHttpHeaders`).
    pub fn effective_referer(&self) -> &str {
        self.referer.trim()
    }

    /// Validates the shape the engine is about to use.
    pub fn validate_for_search(&self) -> AnimeResult<()> {
        if self.id().is_empty() {
            return Err(AnimeError::bad_rule("rule name is required"));
        }
        if self.uses_api_search() {
            let config = self.search_api_config.clone().unwrap_or_default();
            super::jsonpath::JsonPath::parse(&config.list_path)?;
            super::jsonpath::JsonPath::parse(&config.name_path)?;
            super::jsonpath::JsonPath::parse(&config.source_path)?;
            if !config.source_template.is_empty() && !config.source_template.contains("@source") {
                return Err(AnimeError::bad_rule(
                    "searchApiConfig.sourceTemplate must reference @source",
                ));
            }
            if config.request.url.trim().is_empty() {
                return Err(AnimeError::bad_rule(
                    "searchApiConfig.request.url is required",
                ));
            }
            return Ok(());
        }
        if self.search_url.trim().is_empty() {
            return Err(AnimeError::bad_rule(
                "searchURL is required for xpath search",
            ));
        }
        for (field, selector) in [
            ("searchList", &self.search_list),
            ("searchName", &self.search_name),
            ("searchResult", &self.search_result),
        ] {
            if selector.trim().is_empty() {
                return Err(AnimeError::bad_rule(format!("{field} xpath is required")));
            }
        }
        Ok(())
    }

    /// Validates the chapter selectors for the rule's chapter mode.
    pub fn validate_for_chapters(&self) -> AnimeResult<()> {
        if self.uses_api_chapters() {
            let config = self.chapter_api_config.clone().unwrap_or_default();
            config.validate()?;
            if config.request.url.trim().is_empty() {
                return Err(AnimeError::bad_rule(
                    "chapterApiConfig.request.url is required",
                ));
            }
            return Ok(());
        }
        for (field, selector) in [
            ("chapterRoads", &self.chapter_roads),
            ("chapterResult", &self.chapter_result),
        ] {
            if selector.trim().is_empty() {
                return Err(AnimeError::bad_rule(format!("{field} xpath is required")));
            }
        }
        Ok(())
    }
}

impl ApiChapterConfig {
    /// Validates every JSON path the chapter rule uses (Kazumi
    /// `validateChapterConfig`).
    ///
    /// This lives with the config it checks rather than with [`JsonPath`]: the
    /// parser stays ignorant of rule shapes, and the dependency only points one
    /// way.
    pub fn validate(&self) -> AnimeResult<()> {
        for path in self.variables.values() {
            let expression = path.as_str().unwrap_or_default();
            JsonPath::parse(expression)?;
        }

        if self.format == "delimited" {
            JsonPath::parse(&self.road_names_path)?;
            JsonPath::parse(&self.road_episodes_path)?;
            if self.road_separator.is_empty()
                || self.episode_separator.is_empty()
                || self.field_separator.is_empty()
            {
                return Err(AnimeError::bad_rule("chapter separators cannot be empty"));
            }
            return Ok(());
        }

        if !self.roads_path.trim().is_empty() {
            JsonPath::parse(&self.roads_path)?;
        }
        if !self.road_name_path.trim().is_empty() {
            JsonPath::parse(&self.road_name_path)?;
        }
        JsonPath::parse(&self.episodes_path)?;
        JsonPath::parse(&self.episode_name_path)?;

        if self.episode_url_path.trim().is_empty() {
            if self.episode_page.is_none() {
                return Err(AnimeError::bad_rule(
                    "either episodeUrlPath or episodePage is required",
                ));
            }
        } else {
            JsonPath::parse(&self.episode_url_path)?;
        }
        if let Some(page) = &self.episode_page {
            if page.url.trim().is_empty() {
                return Err(AnimeError::bad_rule("episodePage.url cannot be empty"));
            }
        }

        Ok(())
    }
}

impl ApiRequestConfig {
    fn normalize(&mut self) {
        self.method = self.method.trim().to_uppercase();
        if self.method != "POST" {
            self.method = "GET".to_owned();
        }
        self.body_type = match self.body_type.trim() {
            "json" => "json",
            "form" => "form",
            _ => "none",
        }
        .to_owned();
        if self.body_type == "none" {
            self.body = None;
        }
    }
}

pub fn normalize_mode(mode: &str) -> String {
    if mode.trim() == "api" {
        "api".to_owned()
    } else {
        "xpath".to_owned()
    }
}

/// An installed rule plus the mod's own bookkeeping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleEntry {
    pub id: String,
    pub rule: KazumiRule,
    pub enabled: bool,
    pub installed_at: i64,
    pub updated_at: i64,
    pub source_repo: Option<String>,
}

impl RuleEntry {
    pub fn new(rule: KazumiRule, source_repo: Option<String>) -> Self {
        let now = super::now_secs();
        Self {
            id: rule.id(),
            rule,
            enabled: true,
            installed_at: now,
            updated_at: now,
            source_repo,
        }
    }
}

/// `settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeSettings {
    pub repo_url: String,
    pub mirror: String,
}

impl Default for AnimeSettings {
    fn default() -> Self {
        Self {
            repo_url: DEFAULT_REPO_URL.to_owned(),
            mirror: MIRROR_DIRECT.to_owned(),
        }
    }
}

/// One row of a rules repository's `index.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoEntry {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub last_update: i64,
    #[serde(default)]
    pub anti_crawler_enabled: bool,
    #[serde(default)]
    pub use_native_player: bool,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub installed_version: Option<String>,
}

/// `anime_rule_catalog` payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoCatalog {
    pub repo: String,
    pub mirror: String,
    pub entries: Vec<RepoEntry>,
}

/// One search hit. `source` is the absolute detail-page URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchItem {
    pub name: String,
    pub source: String,
}

/// A playback road: names (`identifiers`) and episode URLs, index-aligned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Road {
    pub name: String,
    pub identifiers: Vec<String>,
    pub urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaResolution {
    pub url: String,
    /// `"hls"` or `"native"`.
    pub kind: String,
    /// `"static"` or `"webview"`.
    pub strategy: String,
    /// UA + referer the player must send when fetching segments.
    pub headers: BTreeMap<String, String>,
    pub page_url: String,
}

impl MediaResolution {
    pub fn new(
        url: String,
        strategy: &str,
        headers: BTreeMap<String, String>,
        page_url: &str,
    ) -> Self {
        let kind = if is_hls(&url) { "hls" } else { "native" };
        Self {
            url,
            kind: kind.to_owned(),
            strategy: strategy.to_owned(),
            headers,
            page_url: page_url.to_owned(),
        }
    }
}

pub fn is_hls(url: &str) -> bool {
    url.to_ascii_lowercase().contains(".m3u8")
}

/// Aggregate result of a fan-out search across rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSearchOutcome {
    pub rule_id: String,
    pub rule_name: String,
    pub items: Vec<SearchItem>,
    pub error: Option<AnimeError>,
    pub elapsed_ms: u64,
}

/// `anime_rule_trace` payload: what the rule saw before parsing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchTrace {
    pub raw: String,
    pub items: Vec<SearchItem>,
    pub diagnostics: Vec<String>,
    /// `true` when the rule parses a JSON API instead of HTML.
    pub json: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_kazumi() {
        let rule: KazumiRule = serde_json::from_str(r#"{"name":"Demo"}"#).unwrap();
        assert_eq!(rule.api, "1");
        assert_eq!(rule.kind, "anime");
        assert!(rule.muli_sources);
        assert!(rule.use_webview);
        assert!(rule.use_native_player);
        assert!(!rule.use_post);
        assert_eq!(rule.search_mode, "xpath");
        assert_eq!(rule.chapter_mode, "xpath");
        assert!(rule.search_api_config.is_none());
        assert_eq!(rule.anti_crawler_config.captcha_type, 1);
        assert_eq!(rule.id(), "demo");
    }

    #[test]
    fn a_chapter_rule_needs_a_playback_url_source() {
        let mut config = ApiChapterConfig::default();
        assert!(config.validate().is_ok());

        config.episode_url_path = String::new();
        assert!(config.validate().is_err());
    }

    #[test]
    fn unknown_fields_are_preserved() {
        let raw =
            r#"{"name":"Demo","api":"5","futureField":{"a":1},"baseURL":"https://a.example/"}"#;
        let rule: KazumiRule = serde_json::from_str(raw).unwrap();
        assert_eq!(rule.base_url, "https://a.example/");
        let encoded = serde_json::to_value(&rule).unwrap();
        assert_eq!(encoded["futureField"]["a"], 1);
        assert_eq!(encoded["baseURL"], "https://a.example/");
    }

    #[test]
    fn modes_are_normalized() {
        let mut rule: KazumiRule =
            serde_json::from_str(r#"{"name":"Demo","searchMode":"API","chapterMode":"xpath"}"#)
                .unwrap();
        rule.normalize();
        assert_eq!(rule.search_mode, "xpath");
        assert!(!rule.uses_api_chapters());
    }
}
