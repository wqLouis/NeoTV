//! The frontend-facing data layer.
//!
//! Every call the Svelte app made over Tauri `invoke()` now calls the ported
//! Rust backend directly. Shapes mirror the TypeScript interfaces so screens can
//! keep their exact copy and behaviour.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::backend;

pub const DOUBAN_CHART_GENRE_IDS: &[(&str, u32)] = &[
    ("剧情", 11),
    ("喜剧", 24),
    ("动作", 5),
    ("爱情", 13),
    ("科幻", 17),
    ("动画", 25),
    ("悬疑", 10),
    ("惊悚", 19),
    ("恐怖", 20),
    ("纪录片", 1),
    ("短片", 23),
    ("情色", 6),
    ("同性", 26),
    ("音乐", 14),
    ("歌舞", 7),
    ("家庭", 28),
    ("儿童", 8),
    ("传记", 2),
    ("历史", 4),
    ("战争", 22),
    ("犯罪", 3),
    ("西部", 27),
    ("奇幻", 16),
    ("冒险", 15),
    ("灾难", 12),
    ("武侠", 29),
    ("古装", 30),
    ("运动", 18),
    ("黑色电影", 31),
];

pub fn douban_genres() -> Vec<&'static str> {
    DOUBAN_CHART_GENRE_IDS
        .iter()
        .map(|(name, _)| *name)
        .collect()
}

pub const TV_TAGS: &[&str] = &[
    "国产剧",
    "美剧",
    "英剧",
    "韩剧",
    "日剧",
    "港剧",
    "纪录片",
    "综艺",
];

pub const COUNTRIES: &[&str] = &[
    "中国大陆",
    "美国",
    "日本",
    "韩国",
    "香港",
    "台湾",
    "英国",
    "法国",
    "德国",
    "意大利",
    "西班牙",
    "印度",
    "泰国",
];

pub const YELLOW_FILTER_BANNED: &[&str] = &[
    "伦理片",
    "福利",
    "里番动漫",
    "门事件",
    "萝莉少女",
    "制服诱惑",
    "国产传媒",
    "cosplay",
    "黑丝诱惑",
    "无码",
    "日本无码",
    "有码",
    "日本有码",
    "SWAG",
    "网红主播",
    "色情片",
    "同性片",
    "福利视频",
    "福利片",
];

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiSite {
    pub api: String,
    pub name: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub adult: Option<bool>,
}

pub fn builtin_apis() -> Vec<(String, ApiSite)> {
    const ORDER: [&str; 9] = [
        "dyttzy", "ruyi", "bfzy", "ffzy", "zy360", "mdzy", "zuid", "wujin", "ikun",
    ];
    ORDER
        .iter()
        .filter_map(|key| {
            let info = backend::config::source(key)?;
            Some((
                (*key).to_owned(),
                ApiSite {
                    api: info.api_base_url.to_owned(),
                    name: info.name.to_owned(),
                    detail: None,
                    adult: None,
                },
            ))
        })
        .collect()
}

pub fn api_site(key: &str) -> Option<ApiSite> {
    backend::config::source(key).map(|info| ApiSite {
        api: info.api_base_url.to_owned(),
        name: info.name.to_owned(),
        detail: None,
        adult: None,
    })
}

pub fn api_site_name(key: &str) -> String {
    if key.starts_with("custom_") {
        return "自定义片源".to_owned();
    }
    if key == "douban" {
        return "豆瓣".to_owned();
    }
    if key == "bangumi" {
        return "番剧".to_owned();
    }
    backend::config::source(key)
        .map(|info| info.name.to_owned())
        .unwrap_or_else(|| key.to_owned())
}

// ---------------------------------------------------------------------------
// Douban
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DoubanSubject {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub rate: String,
    #[serde(default)]
    pub score: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub region: Option<Vec<String>>,
    #[serde(default)]
    pub regions: Option<Vec<String>>,
    #[serde(default)]
    pub types: Option<Vec<String>>,
    #[serde(default)]
    pub director: Option<Vec<String>>,
    #[serde(default)]
    pub actors: Option<Vec<String>>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DoubanAbstract {
    pub year: String,
    pub types: Vec<String>,
    pub regions: Vec<String>,
    pub duration: String,
    pub directors: Vec<String>,
    pub actors: Vec<String>,
    pub rate: String,
    pub quote: Option<(String, String)>,
}

fn client() -> &'static reqwest::Client {
    backend::http::client().expect("HTTP client unavailable")
}

async fn get_text(url: &str, headers: &[(&str, &str)]) -> Result<(u16, String), String> {
    let mut req = client().get(url).timeout(Duration::from_secs(12));
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let body = resp.text().await.map_err(|e| e.to_string())?;
    Ok((status, body))
}

const DOUBAN_HEADERS: &[(&str, &str)] = &[
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0.0.0 Safari/537.36",
    ),
    ("Referer", "https://movie.douban.com/"),
    ("Accept", "application/json"),
    ("Accept-Language", "zh-CN,zh;q=0.9"),
];

fn douban_refusal(value: &serde_json::Value) -> Option<String> {
    let r = value.get("r")?;
    let code = r.as_i64().or_else(|| r.as_str()?.parse().ok())?;
    if code == 0 {
        return None;
    }
    Some(
        value
            .get("msg")
            .and_then(|v| v.as_str())
            .unwrap_or("Douban refused the request")
            .to_owned(),
    )
}

/// Two hours: chart listings, not live data. Matches the Svelte layer.
const API_CACHE_TTL_SECS: u64 = 7_200;
/// Same ceiling as Tauri's `make_http_request`.
const MAX_CACHED_BODY_BYTES: usize = 5 * 1024 * 1024;

fn douban_payload_subjects(value: &serde_json::Value) -> bool {
    value.is_array()
        || value.get("subjects").is_some_and(|v| v.is_array())
        || value.get("data").is_some_and(|v| v.is_array())
}

fn douban_payload_abstract(value: &serde_json::Value) -> bool {
    let ok = match value.get("r") {
        Some(serde_json::Value::Number(n)) => n.as_i64() == Some(0),
        Some(serde_json::Value::String(s)) => s.trim() == "0",
        _ => false,
    };
    ok && value.get("subject").is_some_and(|v| v.is_object())
}

/// One validated Douban answer, from the durable cache or the network.
///
/// Tauri stores these in `localStorage` because its URL-keyed Rust cache
/// cannot tell a real answer from Douban's HTTP-200 refusal envelope. Here the
/// payload is validated before it is written to the same two-level cache the
/// rest of the backend uses, and a refusal is never stored. `refresh` skips
/// the read only: the fresh answer replaces the cached one.
async fn fetch_douban_json(
    url: &str,
    refresh: bool,
    expect: fn(&serde_json::Value) -> bool,
) -> Result<serde_json::Value, String> {
    if !refresh {
        if let Some(entry) = backend::cache::get(url).await {
            if let Some(text) = entry.text() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
                    if douban_refusal(&value).is_none() && expect(&value) {
                        return Ok(value);
                    }
                }
            }
        }
    }

    let mut last_error = String::new();
    for attempt in 0..2 {
        match get_text(url, DOUBAN_HEADERS).await {
            Ok((status, body)) if (200..300).contains(&status) => {
                match serde_json::from_str::<serde_json::Value>(&body) {
                    Ok(value) => {
                        if let Some(reason) = douban_refusal(&value) {
                            last_error = reason;
                        } else if !expect(&value) {
                            last_error = "unexpected payload".to_owned();
                        } else {
                            backend::cache::set(
                                url,
                                Bytes::from(body),
                                "application/json".to_owned(),
                                API_CACHE_TTL_SECS,
                            )
                            .await;
                            return Ok(value);
                        }
                    }
                    Err(err) => last_error = err.to_string(),
                }
            }
            Ok((status, _)) => last_error = format!("HTTP {status}"),
            Err(err) => last_error = err,
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
    Err(last_error)
}

fn str_list(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn normalize_subject(value: &serde_json::Value) -> DoubanSubject {
    let id = value
        .get("id")
        .and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        })
        .or_else(|| {
            value.get("url").and_then(|v| v.as_str()).and_then(|url| {
                url.split("/subject/")
                    .nth(1)
                    .map(|s| s.trim_end_matches('/').to_owned())
            })
        })
        .unwrap_or_default();
    let cover = value
        .get("cover")
        .or_else(|| value.get("cover_url"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let rate = value
        .get("rate")
        .or_else(|| value.get("score"))
        .map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => String::new(),
        })
        .unwrap_or_default();
    let directors = value.get("directors").or_else(|| value.get("director"));
    let casts = value.get("casts").or_else(|| value.get("actors"));
    let genres = value.get("genres").or_else(|| value.get("types"));
    let regions = value.get("regions").or_else(|| value.get("region"));
    DoubanSubject {
        id,
        title: value
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned(),
        cover_url: if cover.is_empty() {
            None
        } else {
            Some(cover.clone())
        },
        cover,
        rate: rate.clone(),
        score: if rate.is_empty() { None } else { Some(rate) },
        release_date: value
            .get("release_date")
            .and_then(|v| v.as_str())
            .map(str::to_owned),
        region: Some(str_list(regions)),
        regions: Some(str_list(regions)),
        types: Some(str_list(genres)),
        director: Some(str_list(directors)),
        actors: Some(str_list(casts)),
        url: value.get("url").and_then(|v| v.as_str()).map(str::to_owned),
    }
}

fn subjects_of(value: &serde_json::Value) -> Vec<DoubanSubject> {
    let arr = if value.is_array() {
        value.as_array().cloned().unwrap_or_default()
    } else {
        value
            .get("subjects")
            .or_else(|| value.get("data"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    };
    arr.iter().map(normalize_subject).collect()
}

pub async fn search_subjects(
    kind: &str,
    tag: &str,
    sort: &str,
    page_limit: usize,
    page_start: usize,
    refresh: bool,
) -> Result<Vec<DoubanSubject>, String> {
    let url = format!(
        "https://movie.douban.com/j/search_subjects?type={}&tag={}&sort={}&page_limit={}&page_start={}",
        url_encode(kind),
        url_encode(tag),
        url_encode(sort),
        page_limit,
        page_start
    );
    let value = fetch_douban_json(&url, refresh, douban_payload_subjects).await?;
    Ok(subjects_of(&value))
}

pub async fn search_douban(
    sort: &str,
    range: &str,
    tags: &str,
    start: usize,
    genres: &str,
    countries: &str,
    kind: &str,
    refresh: bool,
) -> Vec<DoubanSubject> {
    let mut query = vec![
        ("sort".to_owned(), sort.to_owned()),
        ("range".to_owned(), range.to_owned()),
    ];
    let type_tag = match kind {
        "tv" => "电视剧",
        "movie" => "电影",
        _ => "",
    };
    let combined_tags = [type_tag, tags]
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(",");
    if !combined_tags.is_empty() {
        query.push(("tags".to_owned(), combined_tags));
    }
    if start > 0 {
        query.push(("start".to_owned(), start.to_string()));
    }
    if !genres.is_empty() {
        query.push(("genres".to_owned(), genres.to_owned()));
    }
    if !countries.is_empty() {
        query.push(("countries".to_owned(), countries.to_owned()));
    }
    if !kind.is_empty() {
        query.push(("type".to_owned(), kind.to_owned()));
    }
    let qs = query
        .iter()
        .map(|(k, v)| format!("{}={}", k, url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let url = format!("https://movie.douban.com/j/new_search_subjects?{qs}");
    if let Ok(value) = fetch_douban_json(&url, refresh, douban_payload_subjects).await {
        return subjects_of(&value);
    }

    // Fallback: search_subjects understands one tag and no score range.
    let genre = if DOUBAN_CHART_GENRE_IDS
        .iter()
        .any(|(name, _)| *name == genres)
    {
        genres
    } else {
        ""
    };
    let floor = range
        .split(',')
        .next()
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(0.0);
    let high_score = floor >= 8.0;
    let tag = if !countries.is_empty() {
        countries
    } else if !genre.is_empty() {
        genre
    } else if high_score {
        "豆瓣高分"
    } else {
        "热门"
    };
    let fallback_sort = if sort == "S" {
        "rank"
    } else if sort == "R" {
        "time"
    } else if !genre.is_empty() && countries.is_empty() {
        "time"
    } else {
        "recommend"
    };
    search_subjects(kind, tag, fallback_sort, 20, start, refresh)
        .await
        .unwrap_or_default()
}

pub async fn fetch_subject_abstract(id: &str) -> Option<DoubanAbstract> {
    let url = format!(
        "https://movie.douban.com/j/subject_abstract?subject_id={}",
        url_encode(id)
    );
    let value = fetch_douban_json(&url, false, douban_payload_abstract)
        .await
        .ok()?;
    let subject = value.get("subject")?;
    let text = |key: &str| {
        subject
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let quote = subject.get("short_comment").and_then(|c| {
        let content = c
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if content.is_empty() {
            None
        } else {
            Some((
                content.to_owned(),
                c.get("author")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
            ))
        }
    });
    Some(DoubanAbstract {
        year: text("release_year"),
        types: str_list(subject.get("types")),
        regions: str_list(
            subject
                .get("region")
                .map(|v| serde_json::json!([v]))
                .as_ref(),
        ),
        duration: text("duration"),
        directors: str_list(subject.get("directors")),
        actors: str_list(subject.get("actors")),
        rate: text("rate"),
        quote,
    })
}

pub fn url_encode(value: &str) -> String {
    backend::http::url_encode(value)
}

// ---------------------------------------------------------------------------
// AppleCMS search
// ---------------------------------------------------------------------------

/// AppleCMS sites are loose about JSON scalar types: ids and years come back
/// as numbers on some sources and strings on others. Coerce both to `String`
/// instead of letting one mismatched field discard the whole result.
fn de_loose_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    })
}

fn de_loose_opt_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Null => None,
        other => Some(other.to_string()),
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchResult {
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_id: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_name: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_pic: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub type_name: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_year: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_remarks: String,
    #[serde(default, deserialize_with = "de_loose_opt_string")]
    pub vod_content: Option<String>,
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub source_code: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoItem {
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_id: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_name: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_pic: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub type_name: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_year: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_remarks: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_content: String,
    #[serde(default, deserialize_with = "de_loose_string")]
    pub vod_play_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoDetail {
    #[serde(default)]
    pub list: Vec<VideoItem>,
}

#[derive(Debug, Clone, Default)]
pub struct Episode {
    pub episode: String,
    pub url: String,
}

pub fn parse_play_url(vod_play_url: &str) -> Vec<Episode> {
    if vod_play_url.is_empty() {
        return Vec::new();
    }
    vod_play_url
        .split('#')
        .filter_map(|source| {
            let mut parts = source.splitn(2, '$');
            let name = parts.next()?;
            let url = parts.next()?;
            if url.is_empty() {
                None
            } else {
                Some(Episode {
                    episode: name.to_owned(),
                    url: url.to_owned(),
                })
            }
        })
        .collect()
}

fn source_base(key: &str, custom_apis: &[ApiSite]) -> Option<(String, String)> {
    if let Some(index) = key
        .strip_prefix("custom_")
        .and_then(|n| n.parse::<usize>().ok())
    {
        let site = custom_apis.get(index)?;
        return Some((site.api.trim_end_matches('/').to_owned(), site.name.clone()));
    }
    let site = api_site(key)?;
    Some((site.api.trim_end_matches('/').to_owned(), site.name))
}

async fn fetch_from_api(url: &str, timeout_secs: f64) -> Result<(u16, String), String> {
    /* AppleCMS traffic goes through the same URL-keyed two-level cache as
    Tauri's `make_http_request`: a GET answer under 5 MB and not media is
    kept for two hours. */
    if let Some(entry) = backend::cache::get(url).await {
        if let Some(text) = entry.text() {
            return Ok((200, text.to_owned()));
        }
    }
    let req = client()
        .get(url)
        .timeout(Duration::from_secs_f64(timeout_secs))
        .header("User-Agent", "Mozilla/5.0 Chrome/122.0.0.0 Safari/537.36")
        .header("Accept", "application/json");
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let body = resp.text().await.map_err(|e| e.to_string())?;
    let is_stream = content_type.starts_with("video/") || content_type.starts_with("audio/");
    if status == 200 && !is_stream && body.len() < MAX_CACHED_BODY_BYTES {
        backend::cache::set(
            url,
            Bytes::from(body.clone()),
            content_type,
            API_CACHE_TTL_SECS,
        )
        .await;
    }
    Ok((status, body))
}

async fn search_single_source(
    query: &str,
    key: &str,
    custom_apis: &[ApiSite],
) -> Vec<SearchResult> {
    let Some((base, name)) = source_base(key, custom_apis) else {
        return Vec::new();
    };
    let url = format!(
        "{}/api.php/provide/vod/?ac=videolist&wd={}",
        base,
        url_encode(query)
    );
    let Ok((status, body)) = fetch_from_api(&url, 8.0).await else {
        return Vec::new();
    };
    if !(200..300).contains(&status) {
        return Vec::new();
    }
    let Ok(data) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Vec::new();
    };
    let Some(list) = data.get("list").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out: Vec<SearchResult> = list
        .iter()
        .filter_map(|item| serde_json::from_value::<SearchResult>(item.clone()).ok())
        .map(|mut item| {
            item.source_name = name.clone();
            item.source_code = key.to_owned();
            item
        })
        .collect();
    let first_page_size = list.len();
    let reported_pages = data
        .get("pagecount")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
        .unwrap_or(1) as usize;
    let last_page = reported_pages.min(3);
    for page in 2..=last_page {
        if first_page_size == 0 {
            break;
        }
        let page_url = format!(
            "{}/api.php/provide/vod/?ac=videolist&wd={}&pg={}",
            base,
            url_encode(query),
            page
        );
        let Ok((status, body)) = fetch_from_api(&page_url, 8.0).await else {
            break;
        };
        if !(200..300).contains(&status) {
            break;
        }
        let Ok(page_data) = serde_json::from_str::<serde_json::Value>(&body) else {
            break;
        };
        let page_items = page_data
            .get("list")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if page_items.is_empty() {
            break;
        }
        let len = page_items.len();
        for item in page_items {
            if let Ok(mut result) = serde_json::from_value::<SearchResult>(item) {
                result.source_name = name.clone();
                result.source_code = key.to_owned();
                out.push(result);
            }
        }
        if len < first_page_size {
            break;
        }
    }
    out
}

pub async fn search(
    query: &str,
    selected_apis: &[String],
    custom_apis: &[ApiSite],
    yellow_filter: bool,
    commentary_filter: bool,
) -> Vec<SearchResult> {
    if query.trim().is_empty() || selected_apis.is_empty() {
        return Vec::new();
    }
    let mut tasks = tokio::task::JoinSet::new();
    for key in selected_apis {
        let query = query.to_owned();
        let key = key.clone();
        let custom = custom_apis.to_vec();
        tasks.spawn(async move { search_single_source(&query, &key, &custom).await });
    }
    let mut all = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        if let Ok(mut results) = joined {
            all.append(&mut results);
        }
    }
    if yellow_filter {
        all.retain(|item| {
            !YELLOW_FILTER_BANNED
                .iter()
                .any(|word| item.type_name.contains(word))
        });
    }
    if commentary_filter {
        all.retain(|item| !item.vod_remarks.contains("解说") && !item.type_name.contains("解说"));
    }
    all
}

pub async fn get_video_detail(
    id: &str,
    source_code: &str,
    custom_url: Option<&str>,
) -> Option<VideoDetail> {
    let base = if source_code == "custom" {
        custom_url?.trim_end_matches('/').to_owned()
    } else {
        api_site(source_code)?.api.trim_end_matches('/').to_owned()
    };
    let url = format!(
        "{}/api.php/provide/vod/?ac=videolist&ids={}",
        base,
        url_encode(id)
    );
    let (status, body) = fetch_from_api(&url, 8.0).await.ok()?;
    if !(200..300).contains(&status) {
        return None;
    }
    serde_json::from_str::<VideoDetail>(&body).ok()
}

// ---------------------------------------------------------------------------
// HLS / media
// ---------------------------------------------------------------------------

pub async fn estimate_hls_size(url: &str) -> Option<u64> {
    // Resolve a master playlist, then probe one middle segment and scale.
    let info = backend::media::m3u8::fetch_and_process(url, true)
        .await
        .ok()?;
    let content = info.processed_content?;
    let base = backend::http::base_url(url).ok()?;
    let mut segments = Vec::new();
    let mut durations = Vec::new();
    let mut current_duration = 0.0;
    for line in content.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            current_duration = rest
                .split(',')
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
        } else if !line.is_empty() && !line.starts_with('#') {
            if let Ok(uri) = base.join(line) {
                segments.push(uri.to_string());
                durations.push(current_duration);
            }
        }
    }
    if segments.is_empty() {
        return None;
    }
    let total_duration: f64 = durations.iter().sum();
    let middle = segments[segments.len() / 2].clone();
    let bytes = backend::http::probe_content_length(&middle, Some(url), None)
        .await
        .or_else(|| None);
    if let Some(bytes) = bytes {
        let middle_duration = durations
            .get(segments.len() / 2)
            .copied()
            .unwrap_or(0.0)
            .max(1.0);
        let bitrate = bytes as f64 / middle_duration;
        return Some((bitrate * total_duration) as u64);
    }
    None
}

pub fn format_estimated_size(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 1024.0 {
        format!("约 {} MB", mb.round().max(1.0) as u64)
    } else {
        format!("约 {:.2} GB", mb / 1024.0)
    }
}

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00".to_owned();
    }
    let total = seconds as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn format_playback_time(seconds: f64) -> String {
    format_duration(seconds.max(0.0).floor())
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_owned();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if bytes < 1024 * 1024 {
        return format!("{} KB", bytes / 1024);
    }
    if bytes < 1024 * 1024 * 1024 {
        return format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0);
    }
    format!("{:.2} GB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
}

// ---------------------------------------------------------------------------
// Ranking (ported from `src/lib/utils/ranking.ts`)
// ---------------------------------------------------------------------------

fn normalize_name(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn extract_tags(result: &SearchResult) -> Vec<String> {
    result
        .type_name
        .split(['，', ',', '、', '/'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn calculate_title_score(query: &str, title: &str) -> i32 {
    let q = query.to_lowercase().trim().to_owned();
    let t = title.to_lowercase().trim().to_owned();
    if t == q {
        return 40;
    }
    if t.contains(&q) {
        return 30;
    }
    let words: Vec<&str> = q
        .split_whitespace()
        .filter(|w| w.chars().count() > 1)
        .collect();
    let match_count = words.iter().filter(|w| t.contains(**w)).count();
    if match_count > 0 {
        return 10 + (match_count as i32 * 5).min(10);
    }
    let q_chars: Vec<char> = q.chars().filter(|c| !c.is_whitespace()).collect();
    let t_chars: Vec<char> = t.chars().filter(|c| !c.is_whitespace()).collect();
    let matches = q_chars.iter().filter(|c| t_chars.contains(c)).count();
    if (matches as f32) > q_chars.len() as f32 * 0.7 {
        return 15;
    }
    5
}

fn calculate_type_bonus(type_name: &str, is_movie_search: bool) -> i32 {
    if !is_movie_search {
        return 0;
    }
    let lower = type_name.to_lowercase();
    if lower.contains("电影") || lower.contains("movie") {
        10
    } else {
        -5
    }
}

pub fn calculate_relevance_score(
    result: &SearchResult,
    query: &str,
    latency_ms: Option<u64>,
    is_movie_search: bool,
    search_tags: &[String],
) -> i32 {
    let title_score = calculate_title_score(query, &result.vod_name);
    let speed_score = match latency_ms {
        None => 0,
        Some(ms) if ms < 500 => 30,
        Some(ms) if ms < 1000 => 25,
        Some(ms) if ms < 2000 => 20,
        Some(ms) if ms < 3000 => 15,
        Some(ms) if ms < 5000 => 10,
        Some(_) => 5,
    };
    let type_bonus = calculate_type_bonus(&result.type_name, is_movie_search);
    let tags = extract_tags(result);
    let tag_bonus = if search_tags.is_empty() {
        0
    } else {
        let matches = search_tags
            .iter()
            .filter(|t| tags.iter().any(|rt| rt.eq_ignore_ascii_case(t)))
            .count();
        let ratio = matches as f32 / search_tags.len().max(tags.len()) as f32;
        (ratio * 10.0).round() as i32
    };
    title_score + speed_score + type_bonus + tag_bonus
}

#[derive(Debug, Clone, Default)]
pub struct SearchGroup {
    pub id: String,
    pub name: String,
    pub cover: Option<String>,
    pub year: Option<String>,
    pub type_name: Option<String>,
    pub tags: Vec<String>,
    pub sources: Vec<ScoredSource>,
    pub total_score: i32,
}

#[derive(Debug, Clone, Default)]
pub struct ScoredSource {
    pub result: SearchResult,
    pub score: i32,
    pub speed_ms: Option<u64>,
}

pub fn group_and_score(
    results: &[SearchResult],
    latency: &HashMap<String, u64>,
    query: &str,
    is_movie_search: bool,
    search_tags: &[String],
) -> Vec<SearchGroup> {
    let mut groups: Vec<SearchGroup> = Vec::new();
    for result in results {
        let norm = normalize_name(&result.vod_name);
        let tags = extract_tags(result);
        if let Some(existing) = groups.iter_mut().find(|g| normalize_name(&g.name) == norm) {
            // Merge when any tag overlaps or the name is identical.
            let overlap = tags
                .iter()
                .any(|t| existing.tags.iter().any(|e| e.eq_ignore_ascii_case(t)))
                || tags.is_empty();
            if overlap {
                if !existing
                    .sources
                    .iter()
                    .any(|s| s.result.source_code == result.source_code)
                {
                    existing.sources.push(ScoredSource {
                        result: result.clone(),
                        ..Default::default()
                    });
                }
                for tag in tags {
                    if !existing.tags.contains(&tag) {
                        existing.tags.push(tag);
                    }
                }
                continue;
            }
        }
        let first = result;
        let year = {
            let y = first.vod_year.trim();
            if y.is_empty() || y == "0" {
                None
            } else {
                Some(y.to_owned())
            }
        };
        groups.push(SearchGroup {
            id: format!("{}-{}", first.vod_id, first.source_code),
            name: first.vod_name.clone(),
            cover: if first.vod_pic.is_empty() {
                None
            } else {
                Some(first.vod_pic.clone())
            },
            year,
            type_name: Some(first.type_name.clone()),
            tags,
            sources: vec![ScoredSource {
                result: result.clone(),
                ..Default::default()
            }],
            total_score: 0,
        });
    }

    for group in &mut groups {
        for source in &mut group.sources {
            let latency_ms = latency.get(&source.result.source_code).copied();
            source.speed_ms = latency_ms;
            source.score = calculate_relevance_score(
                &source.result,
                query,
                latency_ms,
                is_movie_search,
                search_tags,
            );
        }
        group.sources.sort_by(|a, b| b.score.cmp(&a.score));
        let avg = if group.sources.is_empty() {
            0.0
        } else {
            group.sources.iter().map(|s| s.score as f64).sum::<f64>() / group.sources.len() as f64
        };
        group.total_score = (avg * group.sources.len() as f64).round() as i32;
    }
    groups.sort_by(|a, b| b.total_score.cmp(&a.total_score));
    groups
}

// ---------------------------------------------------------------------------
// Downloads (direct adapter over `backend::media::downloader`)
// ---------------------------------------------------------------------------

pub use backend::media::downloader::{
    DownloadFolder, DownloadItem, DownloadRequest, DownloadState,
};

pub async fn list_downloads() -> Vec<DownloadItem> {
    backend::media::downloader::list().await
}

pub fn start_download(request: DownloadRequest) -> DownloadItem {
    backend::media::downloader::start(request)
}

pub fn cancel_download(id: &str) -> Result<(), String> {
    backend::media::downloader::cancel(id)
}

pub fn resume_download(id: &str) -> Result<DownloadItem, String> {
    backend::media::downloader::resume(id)
}

pub async fn remove_download(id: &str) -> Result<(), String> {
    backend::media::downloader::remove(id).await
}

pub fn download_folder() -> DownloadFolder {
    backend::media::downloader::folder()
}

pub fn set_download_directory(path: Option<&str>) -> Result<String, String> {
    backend::media::downloader::set_directory(path)
}

pub fn download_state_label(state: DownloadState) -> &'static str {
    match state {
        DownloadState::Queued => "排队中",
        DownloadState::Downloading => "下载中",
        DownloadState::Completed => "已下载",
        DownloadState::Failed => "失败",
        DownloadState::Cancelled => "已取消",
    }
}

pub fn is_download_running(item: &DownloadItem) -> bool {
    matches!(
        item.state,
        DownloadState::Queued | DownloadState::Downloading
    )
}

// ---------------------------------------------------------------------------
// Speed testing
// ---------------------------------------------------------------------------

pub use backend::cache::SpeedTestResult;

pub async fn probe_source(source_id: String, custom_url: Option<String>) -> SpeedTestResult {
    backend::speedtest::probe(source_id, custom_url).await
}

// ---------------------------------------------------------------------------
// Anime mod (direct calls)
// ---------------------------------------------------------------------------

pub mod anime {
    pub use crate::backend::mods::anime::bangumi::{
        BangumiError, BangumiSubject, CalendarDay, SearchQuery,
    };
    pub use crate::backend::mods::anime::error::{AnimeError, AnimeResult};
    pub use crate::backend::mods::anime::schema::{
        AnimeSettings, MediaResolution, RepoCatalog, Road, RuleEntry, RuleSearchOutcome,
        SearchItem, SearchTrace,
    };
    use crate::backend::mods::anime::{bangumi, commands};

    pub async fn trending(
        limit: Option<usize>,
        offset: usize,
        refresh: bool,
    ) -> Result<Vec<BangumiSubject>, BangumiError> {
        bangumi::trending(limit.unwrap_or(24), offset, refresh).await
    }

    pub async fn calendar(refresh: bool) -> Result<Vec<CalendarDay>, BangumiError> {
        bangumi::calendar(refresh).await
    }

    pub async fn search_subjects(
        keyword: Option<&str>,
        sort: &str,
        tag: &str,
        score_min: Option<u8>,
        year: Option<u16>,
        limit: usize,
        offset: usize,
        refresh: bool,
    ) -> Result<Vec<BangumiSubject>, BangumiError> {
        let query = SearchQuery {
            keyword: keyword.unwrap_or("").to_owned(),
            sort: sort.to_owned(),
            tag: tag.to_owned(),
            score_min,
            year,
            limit,
            offset,
        };
        bangumi::search(&query, refresh).await
    }

    pub async fn subject(id: u32, refresh: bool) -> Result<BangumiSubject, BangumiError> {
        bangumi::subject(id, refresh).await
    }

    pub async fn list_rules() -> AnimeResult<Vec<RuleEntry>> {
        commands::anime_rules_list().await
    }

    pub async fn set_rule_enabled(id: String, enabled: bool) -> AnimeResult<RuleEntry> {
        commands::anime_rule_set_enabled(id, enabled).await
    }

    pub async fn delete_rule(id: String) -> AnimeResult<()> {
        commands::anime_rule_delete(id).await
    }

    pub async fn import_rules(json: String) -> AnimeResult<Vec<RuleEntry>> {
        commands::anime_rule_import(json).await
    }

    pub async fn export_rules(ids: Option<Vec<String>>) -> AnimeResult<String> {
        commands::anime_rule_export(ids).await
    }

    pub async fn trace_rule(rule_id: String, keyword: String) -> AnimeResult<SearchTrace> {
        commands::anime_rule_trace(rule_id, keyword).await
    }

    pub async fn get_settings() -> AnimeResult<AnimeSettings> {
        commands::anime_settings_get().await
    }

    pub async fn set_settings(repo_url: Option<String>, mirror: Option<String>) -> AnimeResult<()> {
        commands::anime_settings_set(repo_url, mirror).await
    }

    pub async fn update_all(
        repo_url: Option<String>,
        mirror: Option<String>,
    ) -> AnimeResult<Vec<RuleEntry>> {
        commands::anime_rule_update_all(repo_url, mirror).await
    }

    pub async fn catalog(
        repo_url: Option<String>,
        mirror: Option<String>,
    ) -> AnimeResult<RepoCatalog> {
        commands::anime_rule_catalog(repo_url, mirror).await
    }

    pub async fn install_rule(
        name: String,
        repo_url: Option<String>,
        mirror: Option<String>,
    ) -> AnimeResult<RuleEntry> {
        commands::anime_rule_install(name, repo_url, mirror).await
    }

    pub async fn search(
        keyword: String,
        rule_ids: Option<Vec<String>>,
    ) -> AnimeResult<Vec<RuleSearchOutcome>> {
        commands::anime_search(keyword, rule_ids).await
    }

    pub async fn chapters(rule_id: String, source: String) -> AnimeResult<Vec<Road>> {
        commands::anime_rule_chapters(rule_id, source).await
    }

    pub async fn resolve_media(
        rule_id: String,
        episode_url: String,
    ) -> AnimeResult<MediaResolution> {
        commands::anime_probe_media(rule_id, episode_url).await
    }

    pub fn describe_error(error: Option<&AnimeError>) -> (&'static str, &'static str) {
        let code = error.map(|e| e.code.as_str()).unwrap_or("");
        match code {
            "bad_rule" => (
                "规则不完整",
                "这条规则的搜索或剧集配置有问题，可以更新或换一条规则。",
            ),
            "http" => (
                "站点无法访问",
                "规则指向的站点拒绝了请求，稍后重试或换一条规则。",
            ),
            "timeout" => ("请求超时", "站点响应太慢，可以重试，或换一条规则。"),
            "no_results" => ("没有匹配到内容", "换个更短的关键词，或换一条规则试试。"),
            "captcha_required" => (
                "站点要求人机验证",
                "这条规则所在的站点暂时拦住了自动请求，可以过一会儿重试。",
            ),
            "parse" => ("页面结构变了", "选择器没有匹配到内容，规则可能需要更新。"),
            "webview_required" => (
                "需要解析播放流",
                "这条线路要在内嵌页面里等播放器真正发起请求。",
            ),
            "unsupported" => ("当前环境不支持", "这个功能需要桌面应用的完整能力。"),
            "io" => ("本地存储读写失败", "规则文件无法写入，请检查磁盘权限。"),
            "not_found" => ("找不到这条规则", "它可能已被删除，刷新规则列表后再试。"),
            "conflict" => ("规则已存在", "同名规则已经安装过了。"),
            _ => ("出了点问题", "请重试，或在规则库里换一条规则。"),
        }
    }
}

// Keep HashSet imported for future ranking helpers without warnings.
#[allow(dead_code)]
fn _hashset_marker(_: Option<HashSet<String>>) {}

#[cfg(test)]
mod search_tests {
    use super::SearchResult;

    #[test]
    fn search_result_parses_without_source_fields() {
        let value = serde_json::json!({
            "vod_id": 85062,
            "vod_name": "泥面人",
            "vod_pic": "https://example.test/poster.jpg",
            "type_name": "科幻片",
            "vod_year": "2026",
            "vod_remarks": "正片",
            "vod_content": "简介"
        });
        let result: SearchResult = serde_json::from_value(value).unwrap();
        assert_eq!(result.vod_name, "泥面人");
        assert_eq!(result.vod_id, "85062");
        assert!(result.source_name.is_empty());
        assert!(result.source_code.is_empty());
    }
}
