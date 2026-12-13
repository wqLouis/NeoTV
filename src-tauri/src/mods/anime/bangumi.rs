//! Bangumi (bgm.tv) discovery: trending, the weekly calendar, search, detail.
//!
//! This is the anime mod's metadata layer — the 番剧 discovery half of the same
//! feature, mirroring the Bangumi client Kazumi ships — while [`super::engine`]
//! and [`super::store`] own the playback rules themselves. The 番剧 surface
//! needs metadata only, so this module owns the whole discovery path: endpoints,
//! payload normalisation, response caching and the IPC commands.
//!
//! It lives in Rust because the two things the webview used to re-implement are
//! already here: the process-wide pooled HTTP client
//! ([`crate::http::client`]) and the tiered response cache ([`crate::cache`]).
//! Routing through them means one connection pool and one cache for the whole
//! app, and the webview only ever sees a normalised [`BangumiSubject`].
//!
//! bgm.tv answers in two shapes, and both collapse into [`BangumiSubject`]:
//!
//! - the "next" shape (`next.bgm.tv/p1/…`): `nameCN`, `metaTags`, an `info`
//!   line (`12话 / 2026年10月3日 / 龍輪直征 / …`), an `airtime` block on the
//!   detail endpoint, `platform` as an *object* (`{ typeCN: "TV" }`), and
//!   `rating.count` as a histogram array. Neither `date` nor `summary` exists
//!   outside the detail endpoint, which is why the air date and the episode
//!   count are recovered from `info` when nothing better is available.
//! - the v0 shape (`api.bgm.tv/v0/search/subjects`): `name_cn`, `meta_tags`,
//!   `date`, `eps`, `summary`, `platform` as a plain string, tags as
//!   `{ name, count }` objects and `rating.count` keyed by score.
//!
//! `next.bgm.tv` refuses the trending feed intermittently, so that one call
//! falls back to the Kazumi mirror, which serves the same subjects under the
//! next shape. The mirror is a fallback only: no setting, and no other endpoint
//! uses it.
//!
//! Every request carries the app's own `User-Agent`: bgm.tv rejects a blank one
//! outright, and the shared client sets no default.

use std::sync::LazyLock;
use std::time::Duration;

use bytes::Bytes;
use log::{debug, warn};
use phf::phf_set;
use regex::Regex;
use reqwest::header::{ACCEPT, CONTENT_TYPE, USER_AGENT};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::cache;
use crate::error::AppError;
use crate::http;

const TRENDING_URL: &str = "https://next.bgm.tv/p1/trending/subjects";
const CALENDAR_URL: &str = "https://next.bgm.tv/p1/calendar";
const SEARCH_URL: &str = "https://api.bgm.tv/v0/search/subjects";
const SUBJECT_URL: &str = "https://next.bgm.tv/p1/subjects";
/// Mirror for the trending grid: the same subjects under the next shape.
const MIRROR_POPULAR_URL: &str = "https://api.kazumi.fyi/kazumi/v1/popular/subjects";

/// bgm.tv refuses a blank `User-Agent`, so the app identifies itself.
const BANGUMI_USER_AGENT: &str = "NeoTV/0.2 (anime; +https://github.com/wqLouis/NeoTV)";

/// Answers are cached for ten minutes, the same lifetime the URL-keyed API
/// cache gives every other discovery response.
const CACHE_TTL_SECS: u64 = 7_200;

/// One request's budget: long enough for a slow bgm.tv answer, short enough
/// that the webview's own deadline (`withDeadline` in the frontend) still has
/// room for the reply to arrive before it gives up.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// The trending grid splits that budget between the primary and the mirror. A
/// primary that hangs would otherwise use the whole allowance and leave nothing
/// for the fallback — the exact case the fallback exists for.
const TRENDING_PRIMARY_TIMEOUT: Duration = Duration::from_secs(7);
const TRENDING_MIRROR_TIMEOUT: Duration = Duration::from_secs(5);

const DEFAULT_TRENDING_LIMIT: usize = 24;
const DEFAULT_SEARCH_LIMIT: usize = 20;

/// How many subject tags a card shows; the rest is noise at card size.
const TAG_LIMIT: usize = 6;

/// Subject tags that describe what kind of release this is rather than what it
/// is about. They are already shown as `platform`, so repeating them in the tag
/// row is noise.
static PLATFORM_TAGS: phf::Set<&'static str> = phf_set! {
    "tv", "web", "ova", "oad", "剧场版", "动画电影", "mv", "cm", "pv", "其他"
};

/// bgm.tv numbers weekdays 1 = 星期一 … 7 = 星期日.
const WEEKDAY_LABELS: [&str; 7] = [
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
    "星期日",
];

/// The next shape hides the air date in `info`: `12话 / 2026年10月3日 / …`.
static INFO_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{4})年(\d{1,2})月(\d{1,2})日").expect("valid date regex"));

/// The same line is the only episode count a trending entry carries.
static INFO_EPS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{1,4})\s*话").expect("valid episode regex"));

/// An already-normalised ISO date (`2024-07-13`).
static ISO_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{4})-(\d{2})-(\d{2})").expect("valid ISO date regex"));

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Kinds the frontend switches on, mirroring its own `BangumiError`.
pub const NETWORK: &str = "network";
pub const PAYLOAD: &str = "payload";
pub const EMPTY: &str = "empty";

/// A discovery failure that survives the IPC boundary with its cause intact.
///
/// The webview maps `{ kind, message }` back onto its own `BangumiError`, so a
/// screen can tell "bgm.tv is down" from "the payload was unusable" without
/// parsing a string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BangumiError {
    pub kind: String,
    pub message: String,
}

impl BangumiError {
    pub fn new(kind: &str, message: impl Into<String>) -> Self {
        Self {
            kind: kind.to_owned(),
            message: message.into(),
        }
    }

    /// The request did not produce a usable answer (transport or status).
    pub fn network(detail: impl std::fmt::Display) -> Self {
        Self::new(NETWORK, format!("番剧数据加载失败，请稍后重试（{detail}）"))
    }

    /// bgm.tv answered, but not in a shape this module understands.
    pub fn payload(message: impl Into<String>) -> Self {
        Self::new(PAYLOAD, message)
    }

    /// bgm.tv answered a well-formed "nothing here" (an unknown subject id).
    pub fn empty(message: impl Into<String>) -> Self {
        Self::new(EMPTY, message)
    }
}

impl std::fmt::Display for BangumiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.kind, self.message)
    }
}

impl std::error::Error for BangumiError {}

impl From<AppError> for BangumiError {
    fn from(err: AppError) -> Self {
        match err {
            AppError::Json(_) | AppError::Decode(_) | AppError::Encode(_) => {
                Self::payload("番剧数据格式异常")
            }
            other => Self::network(other),
        }
    }
}

pub type BangumiResult<T> = Result<T, BangumiError>;

// ---------------------------------------------------------------------------
// Payloads
// ---------------------------------------------------------------------------

/// One subject, normalised from either shape.
///
/// Serialised camelCase, which is the shape the frontend's `BangumiSubject`
/// already declares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BangumiSubject {
    pub id: u32,
    /// Chinese title when the entry has one, else the original.
    pub title: String,
    /// Original title, for the detail view's secondary line.
    pub original: String,
    pub cover: String,
    /// `0` when unrated.
    pub score: f64,
    /// `0` when unranked.
    pub rank: u32,
    pub rating_total: u32,
    /// `2026-10-03`, or `""` when no date could be recovered.
    pub air_date: String,
    /// `1..=7`, or `0` when the schedule is unknown.
    pub air_weekday: u8,
    /// `0` when unknown.
    pub eps: u32,
    /// `TV` / `WEB` / `剧场版` / `""`.
    pub platform: String,
    pub tags: Vec<String>,
    /// `""` for the next shape outside the detail endpoint.
    pub summary: String,
    /// The raw `12话 / 2026年10月3日 / …` line, `""` when absent.
    pub info: String,
}

/// One row of the weekly schedule. Always seven rows, empty ones included, so
/// the UI can render the whole week without inventing placeholders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDay {
    pub weekday: u8,
    pub label: String,
    pub items: Vec<BangumiSubject>,
}

/// A search request as the command receives it.
///
/// Kept as a struct because the body is built once per call and takes part in
/// the cache key.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub keyword: String,
    pub sort: String,
    pub tag: String,
    pub score_min: Option<u8>,
    pub year: Option<u16>,
    pub limit: usize,
    pub offset: usize,
}

impl SearchQuery {
    /// bgm.tv's own filter object.
    ///
    /// `rank` keeps unranked fan art out of the grid. The optional filters are
    /// added only when the UI asked for them, and `0` counts as "not asked":
    /// the chips send `0` for "no minimum", and `>=0` would match every entry
    /// while changing the request body — and therefore the cache key — for what
    /// is the same query.
    fn body(&self) -> Value {
        let mut filter = Map::new();
        filter.insert("type".to_owned(), json!([2]));
        filter.insert("rank".to_owned(), json!([">0", "<=99999"]));
        filter.insert("nsfw".to_owned(), Value::Bool(false));

        if !self.tag.is_empty() {
            filter.insert("tag".to_owned(), json!([self.tag]));
        }
        if let Some(score_min) = self.score_min.filter(|score| *score > 0) {
            filter.insert("rating".to_owned(), json!([format!(">={score_min}")]));
        }
        if let Some(year) = self.year.filter(|year| *year > 0) {
            filter.insert(
                "air_date".to_owned(),
                json!([
                    format!(">={year}-01-01"),
                    format!("<{}-01-01", year.saturating_add(1))
                ]),
            );
        }

        json!({
            /* An empty keyword is how browse mode is spelled: filters only. */
            "keyword": self.keyword,
            "sort": self.sort,
            "filter": filter,
        })
    }
}

// ---------------------------------------------------------------------------
// Payload reading
// ---------------------------------------------------------------------------

fn as_string(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("")
}

/// Numbers arrive as numbers, numeric strings, or nothing at all.
fn as_f64(value: Option<&Value>) -> f64 {
    let parsed = match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or_default(),
        Some(Value::String(text)) => text.trim().parse().unwrap_or_default(),
        _ => 0.0,
    };
    if parsed.is_finite() {
        parsed
    } else {
        0.0
    }
}

/// [`as_f64`] for the fields the UI only ever shows as whole numbers.
fn as_u32(value: Option<&Value>) -> u32 {
    let number = as_f64(value).round();
    if number > 0.0 && number <= f64::from(u32::MAX) {
        number as u32
    } else {
        0
    }
}

fn as_weekday(value: Option<&Value>) -> u8 {
    match as_u32(value) {
        1..=7 => as_u32(value) as u8,
        _ => 0,
    }
}

fn pad2(value: u32) -> String {
    format!("{value:02}")
}

/// `2024-07-13` as-is, so a caller can sort or display it without parsing.
fn iso_date(value: &str) -> String {
    ISO_DATE
        .captures(value.trim())
        .map(|caps| format!("{}-{}-{}", &caps[1], &caps[2], &caps[3]))
        .unwrap_or_default()
}

fn date_from_info(info: &str) -> String {
    let Some(caps) = INFO_DATE.captures(info) else {
        return String::new();
    };
    let (Some(month), Some(day)) = (caps[2].parse::<u32>().ok(), caps[3].parse::<u32>().ok())
    else {
        return String::new();
    };
    format!("{}-{}-{}", &caps[1], pad2(month), pad2(day))
}

fn eps_from_info(info: &str) -> u32 {
    INFO_EPS
        .captures(info)
        .and_then(|caps| caps[1].parse::<u32>().ok())
        .unwrap_or(0)
}

/// Day number for a civil date, days since 1970-01-01 (Howard Hinnant's
/// `days_from_civil`).
///
/// `chrono` is not a dependency, and this is the whole of what "which weekday is
/// bgm.tv's date" needs — a trending entry carries a date but no
/// `airtime.weekday`.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// bgm.tv numbers weekdays 1 = 星期一 … 7 = 星期日, so 1970-01-01 (a Thursday)
/// is 4.
fn weekday_of_date(air_date: &str) -> u8 {
    let Some(caps) = ISO_DATE.captures(air_date) else {
        return 0;
    };
    let (Ok(year), Ok(month), Ok(day)) = (
        caps[1].parse::<i64>(),
        caps[2].parse::<u32>(),
        caps[3].parse::<u32>(),
    ) else {
        return 0;
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return 0;
    }

    ((days_from_civil(year, month, day) + 3).rem_euclid(7) + 1) as u8
}

fn is_platform_tag(name: &str) -> bool {
    PLATFORM_TAGS.contains(name.to_lowercase().as_str())
}

/// `platform` is an object in the next shape and a string in v0.
fn normalize_platform(value: Option<&Value>) -> String {
    let raw = match value {
        Some(Value::String(text)) => text.as_str(),
        other => as_string(other.and_then(|record| record.get("typeCN"))),
    };
    normalize_platform_name(raw)
}

/// Canonicalises the names bgm.tv uses, so `tv`, `TV` and `typeCN: "TV"` agree.
fn normalize_platform_name(raw: &str) -> String {
    let text = raw.trim();
    if text.is_empty() {
        return String::new();
    }

    match text.to_ascii_lowercase().as_str() {
        "tv" => "TV".to_owned(),
        "web" => "WEB".to_owned(),
        "ova" => "OVA".to_owned(),
        "oad" => "OAD".to_owned(),
        _ => text.to_owned(),
    }
}

/// Tag names, from the string array or the `{ name }` array.
///
/// `metaTags` is the next shape, `meta_tags` the v0 one, and `tags` is the
/// detail endpoint's fallback. An explicit `null` counts as absent, exactly as
/// `??` does in the frontend.
fn tag_names(record: &Map<String, Value>) -> Vec<String> {
    let raw = ["metaTags", "meta_tags", "tags"]
        .iter()
        .filter_map(|key| record.get(*key))
        .find(|value| !value.is_null());
    let Some(entries) = raw.and_then(Value::as_array) else {
        return Vec::new();
    };

    entries
        .iter()
        .map(|entry| match entry {
            Value::String(name) => name.trim().to_owned(),
            other => as_string(other.get("name")).trim().to_owned(),
        })
        .filter(|name| !name.is_empty())
        .collect()
}

/// Cover URL, best size first: the grid wants the largest the entry has.
fn cover_of(record: &Map<String, Value>) -> String {
    let images = record.get("images").and_then(Value::as_object);
    for key in ["large", "common", "medium", "small", "grid"] {
        let url = as_string(images.and_then(|images| images.get(key)));
        if !url.is_empty() {
            return url.to_owned();
        }
    }
    as_string(record.get("image")).to_owned()
}

/// Both shapes collapse into [`BangumiSubject`] here.
///
/// A single malformed entry returns `None` and the caller drops it: one bad
/// record must not empty a whole page.
fn normalize_subject(raw: &Value, weekday: u8) -> Option<BangumiSubject> {
    let record = raw.as_object()?;

    let id = as_u32(record.get("id"));
    let original = as_string(record.get("name"));
    /* A Chinese-only entry repeats its title in both fields, so the last
    fallback is the original rather than ''. */
    let title = [
        as_string(record.get("nameCN")),
        as_string(record.get("name_cn")),
    ]
    .into_iter()
    .find(|name| !name.is_empty())
    .unwrap_or(original);
    if id == 0 || title.is_empty() {
        return None;
    }

    let info = as_string(record.get("info"));
    let airtime = record.get("airtime").and_then(Value::as_object);
    let air_date = [
        iso_date(as_string(record.get("date"))),
        iso_date(as_string(airtime.and_then(|airtime| airtime.get("date")))),
        date_from_info(info),
    ]
    .into_iter()
    .find(|date| !date.is_empty())
    .unwrap_or_default();

    let names = tag_names(record);
    /* A next-shape entry without `platform` still lists `TV` / `剧场版` as a
    tag, which is where the fallback reads it from. */
    let platform = {
        let declared = normalize_platform(record.get("platform"));
        if declared.is_empty() {
            names
                .iter()
                .find(|name| is_platform_tag(name))
                .map_or_else(String::new, |name| normalize_platform_name(name))
        } else {
            declared
        }
    };

    let mut tags: Vec<String> = Vec::new();
    for name in &names {
        if tags.len() >= TAG_LIMIT {
            break;
        }
        if is_platform_tag(name) || tags.iter().any(|tag| tag == name) {
            continue;
        }
        tags.push(name.clone());
    }

    let rating = record.get("rating").and_then(Value::as_object);
    let rating_of = |key: &str| rating.and_then(|rating| rating.get(key));
    let eps = as_u32(record.get("eps"));

    /* The calendar's own key wins: it is bgm.tv's schedule, not a guess from a
    date that may be missing. */
    let air_weekday = if weekday > 0 {
        weekday
    } else {
        match as_weekday(airtime.and_then(|airtime| airtime.get("weekday"))) {
            0 => weekday_of_date(&air_date),
            scheduled => scheduled,
        }
    };

    Some(BangumiSubject {
        id,
        title: title.to_owned(),
        original: if original.is_empty() {
            title.to_owned()
        } else {
            original.to_owned()
        },
        cover: cover_of(record),
        score: as_f64(rating_of("score")),
        rank: as_u32(rating_of("rank")),
        rating_total: as_u32(rating_of("total")),
        air_date,
        air_weekday,
        eps: if eps > 0 { eps } else { eps_from_info(info) },
        platform,
        tags,
        summary: as_string(record.get("summary")).to_owned(),
        info: info.to_owned(),
    })
}

/// Filters the unusable entries out of a list.
///
/// `None` means the payload is not a list at all, which is a real failure worth
/// an error; an empty list is a real answer (an offset past the end).
fn subjects_of(data: Option<&Value>, weekday: u8) -> Option<Vec<BangumiSubject>> {
    let entries = data?.as_array()?;
    Some(
        entries
            .iter()
            /* Trending and the calendar wrap each subject in
            `{ subject, count }` / `{ subject, watchers }`. */
            .filter_map(|entry| normalize_subject(entry.get("subject").unwrap_or(entry), weekday))
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// Caching
// ---------------------------------------------------------------------------

/// Key for one API call.
///
/// The shared cache is keyed on the URL alone (`commands::make_http_request`),
/// which cannot tell two searches apart: they share a URL and differ only in
/// their filter body. The key therefore carries the method and a digest of the
/// body, so both the method and the payload are part of the identity. Any
/// stable string is a valid key — the cache is a map plus a disk tier — and the
/// digest keeps a whole filter payload out of a file name.
fn cache_key(method: Method, url: &str, body: Option<&Value>) -> String {
    let digest = body.map_or_else(
        || "no-body".to_owned(),
        |body| hex::encode(Sha256::digest(body.to_string().as_bytes())),
    );
    format!("bangumi:v1:{method} {url} {digest}")
}

/// A previously validated answer, unless the caller asked for a fresh one.
///
/// A manual refresh skips this *read* only: [`remember`] still stores the new
/// answer under the same key and TTL, so the next launch opens warm again.
async fn cached_answer<T: DeserializeOwned>(key: &str, refresh: bool) -> Option<T> {
    if refresh {
        return None;
    }

    let entry = cache::get(key).await?;
    let text = entry.text()?;
    match serde_json::from_str(text) {
        Ok(value) => Some(value),
        Err(err) => {
            warn!("Ignoring cached {key}: {err}");
            None
        }
    }
}

/// Stores an answer. Only ever called after the payload was parsed and
/// validated: a refusal stored for two hours outlives the reason it happened.
async fn remember<T: Serialize>(key: &str, value: &T) {
    let Ok(body) = serde_json::to_vec(value) else {
        warn!("Cannot serialise the answer for {key}");
        return;
    };
    cache::set(
        key,
        Bytes::from(body),
        "application/json".to_owned(),
        CACHE_TTL_SECS,
    )
    .await;
}

// ---------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------

/// Maps a transport failure onto the kind the frontend shows.
fn request_error(err: reqwest::Error) -> BangumiError {
    if err.is_timeout() {
        return BangumiError::network("请求超时");
    }
    if err.is_body() || err.is_decode() {
        return BangumiError::payload("番剧数据格式异常");
    }
    BangumiError::network(err.without_url())
}

/// Fetches `url` and decodes it as JSON.
///
/// The request is bounded by `timeout`: bgm.tv occasionally accepts a
/// connection and then says nothing, and an unbounded await there would leave
/// the webview spinning until its own deadline fired.
async fn fetch_json(
    method: Method,
    url: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> BangumiResult<Value> {
    let client = http::client()?;
    let mut request = client
        .request(method.clone(), url)
        .timeout(timeout)
        .header(USER_AGENT, BANGUMI_USER_AGENT)
        .header(ACCEPT, "application/json");

    if let Some(body) = body {
        request = request.header(CONTENT_TYPE, "application/json").json(body);
    }

    debug!("bgm.tv {method} {url}");
    let response = request.send().await.map_err(request_error)?;
    let status = response.status();
    if !status.is_success() {
        return Err(BangumiError::network(format!("HTTP {}", status.as_u16())));
    }

    let text = response.text().await.map_err(request_error)?;
    serde_json::from_str(&text).map_err(|err| {
        debug!("bgm.tv {url} answered non-JSON: {err}");
        BangumiError::payload("番剧数据格式异常")
    })
}

// ---------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------

/// The trending grid: `next.bgm.tv` first, the Kazumi mirror when it refuses.
pub async fn trending(
    limit: usize,
    offset: usize,
    refresh: bool,
) -> BangumiResult<Vec<BangumiSubject>> {
    let url = format!("{TRENDING_URL}?type=2&limit={limit}&offset={offset}");
    let key = cache_key(Method::GET, &url, None);
    if let Some(subjects) = cached_answer(&key, refresh).await {
        return Ok(subjects);
    }

    match fetch_json(Method::GET, &url, None, TRENDING_PRIMARY_TIMEOUT).await {
        Ok(value) => match subjects_of(value.get("data"), 0) {
            /* An empty page is a real answer (offset past the end) and is
            returned as such, but not cached: a stored empty page would hide
            a list published a minute later. */
            Some(subjects) if subjects.is_empty() => return Ok(subjects),
            Some(subjects) => {
                remember(&key, &subjects).await;
                return Ok(subjects);
            }
            None => warn!("bgm.tv trending answered an unexpected payload"),
        },
        Err(err) => warn!("bgm.tv trending unavailable ({err}), trying the mirror"),
    }

    trending_from_mirror(limit, offset, refresh).await
}

/// The mirror answers a bare array, or the trending envelope when it is an
/// older deployment, both under the next shape.
async fn trending_from_mirror(
    limit: usize,
    offset: usize,
    refresh: bool,
) -> BangumiResult<Vec<BangumiSubject>> {
    let url = format!("{MIRROR_POPULAR_URL}?limit={limit}&offset={offset}");
    let key = cache_key(Method::GET, &url, None);
    if let Some(subjects) = cached_answer(&key, refresh).await {
        return Ok(subjects);
    }

    let value = fetch_json(Method::GET, &url, None, TRENDING_MIRROR_TIMEOUT).await?;
    let data = if value.is_array() {
        Some(&value)
    } else {
        value.get("data")
    };
    let subjects = subjects_of(data, 0).ok_or_else(|| BangumiError::payload("番剧列表格式异常"))?;

    if !subjects.is_empty() {
        remember(&key, &subjects).await;
    }
    Ok(subjects)
}

/// The weekly schedule, always seven rows in bgm.tv's own weekday order.
pub async fn calendar(refresh: bool) -> BangumiResult<Vec<CalendarDay>> {
    let key = cache_key(Method::GET, CALENDAR_URL, None);
    if let Some(days) = cached_answer(&key, refresh).await {
        return Ok(days);
    }

    let value = fetch_json(Method::GET, CALENDAR_URL, None, REQUEST_TIMEOUT).await?;
    let record = value
        .as_object()
        .ok_or_else(|| BangumiError::payload("番剧放送表格式异常"))?;

    /* A payload without a single weekday array is not a schedule; anything
    else is read as "that day is empty". */
    let has_schedule = (1..=7u8).any(|weekday| {
        record
            .get(&weekday.to_string())
            .is_some_and(Value::is_array)
    });
    if !has_schedule {
        return Err(BangumiError::payload("番剧放送表格式异常"));
    }

    let days: Vec<CalendarDay> = WEEKDAY_LABELS
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let weekday = (index + 1) as u8;
            CalendarDay {
                weekday,
                label: (*label).to_owned(),
                items: subjects_of(record.get(&weekday.to_string()), weekday).unwrap_or_default(),
            }
        })
        .collect();

    if days.iter().any(|day| !day.items.is_empty()) {
        remember(&key, &days).await;
    }
    Ok(days)
}

/// Subject search: the browse grid (empty keyword, filters only) and the
/// keyword box are the same request.
pub async fn search(query: &SearchQuery, refresh: bool) -> BangumiResult<Vec<BangumiSubject>> {
    let body = query.body();
    let url = format!("{SEARCH_URL}?limit={}&offset={}", query.limit, query.offset);
    let key = cache_key(Method::POST, &url, Some(&body));
    if let Some(subjects) = cached_answer(&key, refresh).await {
        return Ok(subjects);
    }

    let value = fetch_json(Method::POST, &url, Some(&body), REQUEST_TIMEOUT).await?;
    let subjects = subjects_of(value.get("data"), 0)
        .ok_or_else(|| BangumiError::payload("番剧搜索格式异常"))?;

    if !subjects.is_empty() {
        remember(&key, &subjects).await;
    }
    Ok(subjects)
}

/// One entry, for the detail sheet.
pub async fn subject(id: u32, refresh: bool) -> BangumiResult<BangumiSubject> {
    let url = format!("{SUBJECT_URL}/{id}");
    let key = cache_key(Method::GET, &url, None);
    if let Some(subject) = cached_answer(&key, refresh).await {
        return Ok(subject);
    }

    let value = fetch_json(Method::GET, &url, None, REQUEST_TIMEOUT).await?;
    let subject =
        normalize_subject(&value, 0).ok_or_else(|| BangumiError::empty("未找到该番剧"))?;

    remember(&key, &subject).await;
    Ok(subject)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// `refresh` is the manual 刷新: skip the cached copy, store the fresh one.
#[tauri::command]
pub async fn bangumi_trending(
    limit: Option<usize>,
    offset: Option<usize>,
    refresh: Option<bool>,
) -> BangumiResult<Vec<BangumiSubject>> {
    trending(
        limit.unwrap_or(DEFAULT_TRENDING_LIMIT),
        offset.unwrap_or(0),
        refresh.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn bangumi_calendar(refresh: Option<bool>) -> BangumiResult<Vec<CalendarDay>> {
    calendar(refresh.unwrap_or(false)).await
}

#[tauri::command]
pub async fn bangumi_search(
    keyword: Option<String>,
    sort: Option<String>,
    tag: Option<String>,
    score_min: Option<u8>,
    year: Option<u16>,
    limit: Option<usize>,
    offset: Option<usize>,
    refresh: Option<bool>,
) -> BangumiResult<Vec<BangumiSubject>> {
    let query = SearchQuery {
        keyword: keyword.unwrap_or_default(),
        sort: sort
            .map(|sort| sort.trim().to_owned())
            .filter(|sort| !sort.is_empty())
            .unwrap_or_else(|| "heat".to_owned()),
        tag: tag.map(|tag| tag.trim().to_owned()).unwrap_or_default(),
        score_min,
        year,
        limit: limit.unwrap_or(DEFAULT_SEARCH_LIMIT),
        offset: offset.unwrap_or(0),
    };

    search(&query, refresh.unwrap_or(false)).await
}

#[tauri::command]
pub async fn bangumi_subject(id: u32, refresh: Option<bool>) -> BangumiResult<BangumiSubject> {
    subject(id, refresh.unwrap_or(false)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next_entry() -> Value {
        json!({
            "id": 554779,
            "name": "生徒会にも穴はある！",
            "nameCN": "学生会也有洞！",
            "info": "12话 / 2026年10月3日 / 龍輪直征 / むちまろ",
            "metaTags": ["喜剧", "校园", "TV", "日本", "漫画改", "日常"],
            "rating": { "rank": 400, "score": 7.82, "total": 4241 },
            "platform": { "typeCN": "TV" },
            "images": { "large": "https://lain.bgm.tv/l/554779.jpg" }
        })
    }

    fn v0_entry() -> Value {
        json!({
            "id": 10380,
            "name": "STEINS;GATE",
            "name_cn": "命运石之门",
            "date": "2011-04-06",
            "eps": 25,
            "platform": "TV",
            "meta_tags": ["科幻", "悬疑", "TV", "日本", "游戏改"],
            "tags": [{ "name": "科幻", "count": 14225 }],
            "summary": "故事发生在涩谷崩坏之后……",
            "rating": { "rank": 7, "total": 41424, "score": 8.8 }
        })
    }

    #[test]
    fn normalises_the_next_shape() {
        let subject = normalize_subject(&next_entry(), 0).expect("valid entry");

        assert_eq!(subject.id, 554779);
        assert_eq!(subject.title, "学生会也有洞！");
        assert_eq!(subject.original, "生徒会にも穴はある！");
        assert_eq!(subject.cover, "https://lain.bgm.tv/l/554779.jpg");
        assert_eq!(subject.score, 7.82);
        assert_eq!(subject.rank, 400);
        assert_eq!(subject.rating_total, 4241);
        assert_eq!(subject.air_date, "2026-10-03");
        assert_eq!(subject.air_weekday, 6); // a Saturday
        assert_eq!(subject.eps, 12); // recovered from `info`
        assert_eq!(subject.platform, "TV");
        assert_eq!(subject.tags, ["喜剧", "校园", "日本", "漫画改", "日常"]);
        assert_eq!(subject.summary, "");
    }

    #[test]
    fn normalises_the_v0_shape() {
        let subject = normalize_subject(&v0_entry(), 3).expect("valid entry");

        assert_eq!(subject.title, "命运石之门");
        assert_eq!(subject.air_date, "2011-04-06");
        assert_eq!(subject.air_weekday, 3); // the calendar key wins
        assert_eq!(subject.eps, 25);
        assert_eq!(subject.platform, "TV");
        assert_eq!(subject.tags, ["科幻", "悬疑", "日本", "游戏改"]);
        assert_eq!(subject.rating_total, 41424);
    }

    #[test]
    fn drops_unusable_entries_instead_of_failing_the_page() {
        let value = json!({
            "data": [
                { "subject": next_entry(), "count": 4108 },
                { "subject": { "id": 0, "name": "" } },
                { "subject": "nonsense" }
            ]
        });

        let subjects = subjects_of(value.get("data"), 0).expect("a list");
        assert_eq!(subjects.len(), 1);
        assert_eq!(subjects[0].id, 554779);
    }

    #[test]
    fn reads_dates_and_episodes_out_of_the_info_line() {
        assert_eq!(
            date_from_info("12话 / 2026年10月3日 / 龍輪直征"),
            "2026-10-03"
        );
        assert_eq!(date_from_info("2023年1月2日 / 监督"), "2023-01-02");
        assert_eq!(date_from_info("no date here"), "");
        assert_eq!(eps_from_info("12话 / 2026年10月3日"), 12);
        assert_eq!(eps_from_info("全24话"), 24);
        assert_eq!(eps_from_info("nothing"), 0);
    }

    #[test]
    fn weekday_numbers_follow_bgm() {
        assert_eq!(weekday_of_date("2023-09-29"), 5); // Friday
        assert_eq!(weekday_of_date("2023-01-01"), 7); // Sunday
        assert_eq!(weekday_of_date("1970-01-01"), 4); // Thursday
        assert_eq!(weekday_of_date("2026-10-03"), 6); // Saturday
        assert_eq!(weekday_of_date(""), 0);
        assert_eq!(weekday_of_date("2023-13-01"), 0);
    }

    #[test]
    fn platform_falls_back_to_the_tag_list() {
        let mut entry = next_entry();
        entry.as_object_mut().expect("object").remove("platform");
        entry["metaTags"] = json!(["剧场版", "日本"]);

        let subject = normalize_subject(&entry, 0).expect("valid entry");
        assert_eq!(subject.platform, "剧场版");
        assert_eq!(subject.tags, ["日本"]);
    }

    #[test]
    fn cache_keys_separate_the_search_bodies() {
        let url = format!("{SEARCH_URL}?limit=20&offset=0");
        let romance = SearchQuery {
            tag: "恋爱".to_owned(),
            limit: 20,
            ..SearchQuery::default()
        };
        let comedy = SearchQuery {
            tag: "搞笑".to_owned(),
            limit: 20,
            ..SearchQuery::default()
        };

        let key = cache_key(Method::POST, &url, Some(&romance.body()));
        assert_eq!(key, cache_key(Method::POST, &url, Some(&romance.body())));
        assert_ne!(key, cache_key(Method::POST, &url, Some(&comedy.body())));
        assert_ne!(key, cache_key(Method::GET, &url, Some(&romance.body())));
        assert!(key.starts_with(&format!("bangumi:v1:POST {url} ")));
    }

    #[test]
    fn an_empty_filter_is_not_part_of_the_body() {
        let bare = SearchQuery::default();
        let zeroed = SearchQuery {
            score_min: Some(0),
            year: Some(0),
            ..SearchQuery::default()
        };

        assert_eq!(bare.body(), zeroed.body());
        assert_eq!(bare.body()["filter"]["nsfw"], json!(false));
    }
}
