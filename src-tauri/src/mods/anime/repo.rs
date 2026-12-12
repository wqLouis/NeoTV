//! Rules repositories: `index.json` + `<Name>.json` (Predidit/KazumiRules).
//!
//! Mirrors are plain URL prefixes, exactly like Kazumi: `direct` fetches the raw
//! URL, `ghProxy`/`ghfast` put a GitHub proxy in front of it.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use url::Url;

use super::error::{AnimeError, AnimeResult};
use super::html::decode_body;
use super::schema::{
    KazumiRule, RepoCatalog, RepoEntry, RuleEntry, GHFAST_PREFIX, GH_PROXY_PREFIX, MIRROR_DIRECT,
    MIRROR_GHFAST, MIRROR_GH_PROXY,
};
use super::store::Store;

const REPO_TIMEOUT: Duration = Duration::from_secs(25);
const INDEX_FILE: &str = "index.json";

/// A row of the repository index (`PluginHTTPItem` in Kazumi).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexEntry {
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    last_update: i64,
    #[serde(default)]
    anti_crawler_enabled: bool,
    #[serde(default)]
    use_native_player: bool,
    #[serde(default)]
    author: String,
    #[serde(default)]
    anti_crawler_config: Option<Value>,
}

/// Applies a mirror prefix to a repository URL.
pub fn apply_mirror(repo_url: &str, mirror: &str) -> String {
    let repo = repo_url.trim();
    match mirror.trim() {
        MIRROR_GH_PROXY => format!("{GH_PROXY_PREFIX}{repo}"),
        MIRROR_GHFAST => format!("{GHFAST_PREFIX}{repo}"),
        _ => repo.to_owned(),
    }
}

/// Joins a repository base and a file name, keeping exactly one slash.
pub fn join(repo_base: &str, file: &str) -> String {
    format!(
        "{}/{}",
        repo_base.trim_end_matches('/'),
        file.trim_start_matches('/')
    )
}

fn normalize_mirror(mirror: &str) -> String {
    match mirror.trim() {
        MIRROR_GH_PROXY => MIRROR_GH_PROXY.to_owned(),
        MIRROR_GHFAST => MIRROR_GHFAST.to_owned(),
        _ => MIRROR_DIRECT.to_owned(),
    }
}

/// Fetches and decodes a repository file.
async fn fetch_text(url: &str) -> AnimeResult<String> {
    let parsed = Url::parse(url).map_err(|err| {
        AnimeError::bad_rule(format!("invalid repository URL: {url}")).with_details(err.to_string())
    })?;
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(AnimeError::bad_rule(format!(
            "invalid repository URL: {url}"
        )));
    }

    let client = crate::http::client().map_err(AnimeError::from_app)?;
    let response = client
        .get(parsed)
        .timeout(REPO_TIMEOUT)
        .header(reqwest::header::USER_AGENT, crate::http::BROWSER_USER_AGENT)
        .send()
        .await
        .map_err(|err| {
            if err.is_timeout() {
                AnimeError::timeout("repository request timed out").with_details(err.to_string())
            } else {
                AnimeError::http("repository request failed").with_details(err.to_string())
            }
        })?;

    let status = response.status();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let bytes = response.bytes().await.map_err(|err| {
        AnimeError::http("repository request failed").with_details(err.to_string())
    })?;

    if !status.is_success() {
        if status.as_u16() == 404 {
            return Err(AnimeError::not_found(format!("{url} was not found")));
        }
        return Err(AnimeError::http(format!(
            "HTTP {} from {url}",
            status.as_u16()
        )));
    }

    Ok(decode_body(&bytes, Some(&content_type)))
}

/// Reads the repository index and marks what is already installed.
pub async fn fetch_catalog(
    store: &Store,
    repo_url: &str,
    mirror: &str,
) -> AnimeResult<RepoCatalog> {
    let mirror = normalize_mirror(mirror);
    let mirrored = apply_mirror(repo_url, &mirror);
    let text = fetch_text(&join(&mirrored, INDEX_FILE)).await?;

    let entries: Vec<IndexEntry> = serde_json::from_str(&text).map_err(|err| {
        AnimeError::parse("repository index is not valid JSON").with_details(err.to_string())
    })?;

    let installed = store.rules();
    let mapped = entries
        .into_iter()
        .map(|entry| {
            let id = entry.name.trim().to_lowercase();
            let local = installed.iter().find(|rule| rule.id == id);
            let anti_crawler_enabled = entry
                .anti_crawler_config
                .as_ref()
                .and_then(|config| config.get("enabled"))
                .and_then(Value::as_bool)
                .unwrap_or(entry.anti_crawler_enabled);
            let _ = &entry.author;
            RepoEntry {
                name: entry.name,
                version: entry.version,
                last_update: entry.last_update,
                anti_crawler_enabled,
                use_native_player: entry.use_native_player,
                installed: local.is_some(),
                installed_version: local.map(|rule| rule.rule.version.clone()),
            }
        })
        .collect();

    Ok(RepoCatalog {
        repo: repo_url.trim().to_owned(),
        mirror,
        entries: mapped,
    })
}

/// Fetches one rule file and parses it, keeping unknown fields.
pub async fn fetch_rule(repo_url: &str, mirror: &str, name: &str) -> AnimeResult<KazumiRule> {
    let mirrored = apply_mirror(repo_url, &normalize_mirror(mirror));
    let file = format!("{}.json", name.trim());
    let text = fetch_text(&join(&mirrored, &file)).await?;

    let mut rule: KazumiRule = serde_json::from_str(&text).map_err(|err| {
        AnimeError::parse(format!("{file} is not a Kazumi rule")).with_details(err.to_string())
    })?;
    rule.normalize();

    if rule.id().is_empty() {
        return Err(AnimeError::parse(format!("{file} has no name")));
    }

    Ok(rule)
}

/// Resolves the canonical file name from the index (rules are stored with their
/// repository spelling, e.g. `AGE.json`, while ids are lowercase).
async fn canonical_name(repo_url: &str, mirror: &str, name: &str) -> AnimeResult<String> {
    let mirrored = apply_mirror(repo_url, &normalize_mirror(mirror));
    let Ok(text) = fetch_text(&join(&mirrored, INDEX_FILE)).await else {
        return Ok(name.trim().to_owned());
    };
    let Ok(entries) = serde_json::from_str::<Vec<IndexEntry>>(&text) else {
        return Ok(name.trim().to_owned());
    };

    let wanted = name.trim().to_lowercase();
    Ok(entries
        .into_iter()
        .find(|entry| entry.name.trim().to_lowercase() == wanted)
        .map_or_else(|| name.trim().to_owned(), |entry| entry.name))
}

/// Installs (or updates) one rule from a repository.
pub async fn install_rule(
    store: &Store,
    name: &str,
    repo_url: &str,
    mirror: &str,
) -> AnimeResult<RuleEntry> {
    let file_name = canonical_name(repo_url, mirror, name).await?;
    let rule = fetch_rule(repo_url, mirror, &file_name).await?;
    store.save_rule(rule, Some(repo_url.trim().to_owned()))
}

/// Re-fetches every installed rule whose repository version differs.
pub async fn update_all(
    store: &Store,
    repo_url: &str,
    mirror: &str,
) -> AnimeResult<Vec<RuleEntry>> {
    let catalog = fetch_catalog(store, repo_url, mirror).await?;
    let mut updated = Vec::new();

    for entry in catalog.entries {
        if !entry.installed {
            continue;
        }
        let stale = entry
            .installed_version
            .as_deref()
            .is_none_or(|version| version != entry.version);
        if !stale {
            continue;
        }
        match install_rule(store, &entry.name, repo_url, &catalog.mirror).await {
            Ok(rule) => updated.push(rule),
            Err(err) => log::warn!("anime: cannot update {}: {err}", entry.name),
        }
    }

    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_prefix_the_url() {
        let repo = "https://raw.githubusercontent.com/Predidit/KazumiRules/main/";
        assert_eq!(apply_mirror(repo, "direct"), repo);
        assert_eq!(
            apply_mirror(repo, "ghProxy"),
            "https://gh-proxy.org/https://raw.githubusercontent.com/Predidit/KazumiRules/main/"
        );
        assert_eq!(
            apply_mirror(repo, "ghfast"),
            "https://ghfast.top/https://raw.githubusercontent.com/Predidit/KazumiRules/main/"
        );
        assert_eq!(apply_mirror(repo, "nonsense"), repo);
    }

    #[test]
    fn joins_without_doubling_slashes() {
        assert_eq!(
            join("https://h.example/rules/", "index.json"),
            "https://h.example/rules/index.json"
        );
        assert_eq!(
            join("https://h.example/rules", "/AGE.json"),
            "https://h.example/rules/AGE.json"
        );
    }

    #[test]
    fn index_entries_deserialize_kazumi_shape() {
        let raw = r#"[{"name":"AGE","version":"1.6","useNativePlayer":true,"author":"",
            "lastUpdate":1793200411000,"antiCrawlerEnabled":false},
            {"name":"LMM","version":"2.6","antiCrawlerConfig":{"enabled":true}}]"#;
        let entries: Vec<IndexEntry> = serde_json::from_str(raw).unwrap();
        assert_eq!(entries[0].name, "AGE");
        assert!(entries[0].use_native_player);
        assert_eq!(entries[0].last_update, 1793200411000);
        assert_eq!(
            entries[1]
                .anti_crawler_config
                .as_ref()
                .and_then(|config| config.get("enabled"))
                .and_then(Value::as_bool),
            Some(true)
        );
    }
}
