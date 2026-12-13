//! Tauri commands for the anime mod.
//!
//! Every command is a thin adapter over the store/engine/media layers and
//! answers with the mod's camelCase payloads. Errors are
//! `{ code, message, details? }` ([`AnimeError`]).
//!
//! `handler_commands!()` expands to the command paths only, because a nested
//! `generate_handler!` cannot be returned as a value; `lib.rs` splices it into
//! the app's own `generate_handler!` list.

use std::time::{Duration, Instant};

use log::warn;
use tauri::AppHandle;
use tokio::task::JoinSet;

use super::engine;
use super::error::{AnimeError, AnimeResult};
use super::media;
use super::probe;
use super::repo;
use super::schema::{
    AnimeSettings, KazumiRule, MediaResolution, RepoCatalog, Road, RuleEntry, RuleSearchOutcome,
    SearchItem, SearchTrace,
};
use super::store::{self, Store};

/// Wall-clock budget for one rule during a fan-out search.
const SEARCH_BUDGET: Duration = Duration::from_secs(20);

/// Expands to the app's `generate_handler!` list with the mod's commands
/// appended.
///
/// Tauri's `generate_handler!` is itself a macro, and a nested macro call is
/// passed to it as literal tokens ("expected `,`"), so the mod cannot hand back
/// a bare list of paths. It therefore takes the app's own command list as
/// tokens and emits the single `generate_handler!` invocation — `lib.rs` still
/// only grows one call, and the mod's commands stay listed in the mod.
macro_rules! handler_commands {
    ($($app:tt)*) => {
        tauri::generate_handler![
            $($app)*
            $crate::mods::anime::commands::anime_rules_list,
            $crate::mods::anime::commands::anime_rule_get,
            $crate::mods::anime::commands::anime_rule_save,
            $crate::mods::anime::commands::anime_rule_delete,
            $crate::mods::anime::commands::anime_rule_set_enabled,
            $crate::mods::anime::commands::anime_rule_import,
            $crate::mods::anime::commands::anime_rule_export,
            $crate::mods::anime::commands::anime_rule_catalog,
            $crate::mods::anime::commands::anime_rule_install,
            $crate::mods::anime::commands::anime_rule_update_all,
            $crate::mods::anime::commands::anime_settings_get,
            $crate::mods::anime::commands::anime_settings_set,
            $crate::mods::anime::commands::anime_search,
            $crate::mods::anime::commands::anime_rule_search,
            $crate::mods::anime::commands::anime_rule_chapters,
            $crate::mods::anime::commands::anime_rule_trace,
            $crate::mods::anime::commands::anime_rule_media,
            $crate::mods::anime::commands::anime_probe_media,
            $crate::mods::anime::bangumi::bangumi_trending,
            $crate::mods::anime::bangumi::bangumi_calendar,
            $crate::mods::anime::bangumi::bangumi_search,
            $crate::mods::anime::bangumi::bangumi_subject
        ]
    };
}

pub(crate) use handler_commands;

fn require_rule(store: &Store, id: &str) -> AnimeResult<RuleEntry> {
    store
        .rule(id)
        .ok_or_else(|| AnimeError::not_found(format!("rule `{id}` is not installed")))
}

// ---------------------------------------------------------------------------
// Rule management
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn anime_rules_list(app: AppHandle) -> AnimeResult<Vec<RuleEntry>> {
    Ok(store::store(&app)?.rules())
}

#[tauri::command]
pub async fn anime_rule_get(app: AppHandle, id: String) -> AnimeResult<RuleEntry> {
    require_rule(store::store(&app)?, &id)
}

#[tauri::command]
pub async fn anime_rule_save(app: AppHandle, rule: KazumiRule) -> AnimeResult<RuleEntry> {
    store::store(&app)?.save_rule(rule, None)
}

#[tauri::command]
pub async fn anime_rule_delete(app: AppHandle, id: String) -> AnimeResult<()> {
    store::store(&app)?.delete_rule(&id)
}

#[tauri::command]
pub async fn anime_rule_set_enabled(
    app: AppHandle,
    id: String,
    enabled: bool,
) -> AnimeResult<RuleEntry> {
    store::store(&app)?.set_enabled(&id, enabled)
}

#[tauri::command]
pub async fn anime_rule_import(app: AppHandle, json: String) -> AnimeResult<Vec<RuleEntry>> {
    store::store(&app)?.import(&json)
}

#[tauri::command]
pub async fn anime_rule_export(app: AppHandle, ids: Option<Vec<String>>) -> AnimeResult<String> {
    store::store(&app)?.export(ids.as_deref())
}

// ---------------------------------------------------------------------------
// Rules repository
// ---------------------------------------------------------------------------

fn repo_target(
    store: &Store,
    repo_url: Option<String>,
    mirror: Option<String>,
) -> (String, String) {
    let settings = store.settings();
    (
        repo_url
            .filter(|url| !url.trim().is_empty())
            .unwrap_or(settings.repo_url),
        mirror
            .filter(|mirror| !mirror.trim().is_empty())
            .unwrap_or(settings.mirror),
    )
}

#[tauri::command]
pub async fn anime_rule_catalog(
    app: AppHandle,
    repo_url: Option<String>,
    mirror: Option<String>,
) -> AnimeResult<RepoCatalog> {
    let store = store::store(&app)?;
    let (repo_url, mirror) = repo_target(store, repo_url, mirror);
    repo::fetch_catalog(store, &repo_url, &mirror).await
}

#[tauri::command]
pub async fn anime_rule_install(
    app: AppHandle,
    name: String,
    repo_url: Option<String>,
    mirror: Option<String>,
) -> AnimeResult<RuleEntry> {
    let store = store::store(&app)?;
    let (repo_url, mirror) = repo_target(store, repo_url, mirror);
    repo::install_rule(store, &name, &repo_url, &mirror).await
}

#[tauri::command]
pub async fn anime_rule_update_all(
    app: AppHandle,
    repo_url: Option<String>,
    mirror: Option<String>,
) -> AnimeResult<Vec<RuleEntry>> {
    let store = store::store(&app)?;
    let (repo_url, mirror) = repo_target(store, repo_url, mirror);
    repo::update_all(store, &repo_url, &mirror).await
}

#[tauri::command]
pub async fn anime_settings_get(app: AppHandle) -> AnimeResult<AnimeSettings> {
    Ok(store::store(&app)?.settings())
}

#[tauri::command]
pub async fn anime_settings_set(
    app: AppHandle,
    repo_url: Option<String>,
    mirror: Option<String>,
) -> AnimeResult<()> {
    let store = store::store(&app)?;
    let current = store.settings();
    store.set_settings(AnimeSettings {
        repo_url: repo_url.unwrap_or(current.repo_url),
        mirror: mirror.unwrap_or(current.mirror),
    })
}

// ---------------------------------------------------------------------------
// Search / chapters / trace
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn anime_search(
    app: AppHandle,
    keyword: String,
    rule_ids: Option<Vec<String>>,
) -> AnimeResult<Vec<RuleSearchOutcome>> {
    let store = store::store(&app)?;

    let wanted: Option<Vec<String>> = rule_ids.map(|ids| {
        ids.into_iter()
            .map(|id| id.trim().to_lowercase())
            .filter(|id| !id.is_empty())
            .collect()
    });

    let selected: Vec<RuleEntry> = store
        .rules()
        .into_iter()
        .filter(|entry| entry.enabled)
        .filter(|entry| match &wanted {
            Some(ids) if !ids.is_empty() => ids.contains(&entry.id),
            _ => true,
        })
        .collect();

    let mut tasks: JoinSet<RuleSearchOutcome> = JoinSet::new();
    for entry in selected {
        let keyword = keyword.clone();
        tasks.spawn(async move {
            let started = Instant::now();
            let outcome =
                tokio::time::timeout(SEARCH_BUDGET, engine::search(&entry.rule, &keyword)).await;

            let (items, error) = match outcome {
                Ok(Ok(items)) => (items, None),
                Ok(Err(err)) => (Vec::new(), Some(err)),
                Err(_) => (
                    Vec::new(),
                    Some(AnimeError::timeout(format!(
                        "rule {} exceeded {}s",
                        entry.rule.name,
                        SEARCH_BUDGET.as_secs()
                    ))),
                ),
            };

            RuleSearchOutcome {
                rule_id: entry.id.clone(),
                rule_name: entry.rule.name.clone(),
                items,
                error,
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            }
        });
    }

    let mut outcomes = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok(outcome) => outcomes.push(outcome),
            // A panic inside one rule must not take the batch down.
            Err(err) if err.is_panic() => warn!("anime: search task panicked: {err}"),
            Err(err) => warn!("anime: search task cancelled: {err}"),
        }
    }

    outcomes.sort_by(|left, right| left.rule_name.cmp(&right.rule_name));
    Ok(outcomes)
}

#[tauri::command]
pub async fn anime_rule_search(
    app: AppHandle,
    rule_id: String,
    keyword: String,
) -> AnimeResult<Vec<SearchItem>> {
    let entry = require_rule(store::store(&app)?, &rule_id)?;
    engine::search(&entry.rule, &keyword).await
}

#[tauri::command]
pub async fn anime_rule_chapters(
    app: AppHandle,
    rule_id: String,
    source: String,
) -> AnimeResult<Vec<Road>> {
    let entry = require_rule(store::store(&app)?, &rule_id)?;
    engine::chapters(&entry.rule, &source).await
}

#[tauri::command]
pub async fn anime_rule_trace(
    app: AppHandle,
    rule_id: String,
    keyword: String,
) -> AnimeResult<SearchTrace> {
    let entry = require_rule(store::store(&app)?, &rule_id)?;
    let run = engine::search_traced(&entry.rule, &keyword).await?;
    Ok(SearchTrace {
        raw: run.raw,
        items: run.items,
        diagnostics: run.diagnostics,
        json: run.json,
    })
}

// ---------------------------------------------------------------------------
// Playback
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn anime_rule_media(
    app: AppHandle,
    rule_id: String,
    episode_url: String,
) -> AnimeResult<MediaResolution> {
    let entry = require_rule(store::store(&app)?, &rule_id)?;
    media::resolve_static(&entry.rule, &episode_url).await
}

#[tauri::command]
pub async fn anime_probe_media(
    app: AppHandle,
    rule_id: String,
    episode_url: String,
) -> AnimeResult<MediaResolution> {
    let entry = require_rule(store::store(&app)?, &rule_id)?;
    probe::resolve(&app, &entry.rule, &episode_url).await
}
