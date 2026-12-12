//! The mod's own storage: `rules.json` and `settings.json` under
//! `app_data_dir()/mods/anime/`.
//!
//! Everything is written with write-then-rename so an interrupted save cannot
//! truncate a user's rules, and reads degrade to empty defaults instead of
//! panicking on a corrupt file.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use log::{info, warn};
use parking_lot::RwLock;
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use super::error::{AnimeError, AnimeResult};
use super::schema::{AnimeSettings, KazumiRule, RuleEntry};

const RULES_FILE: &str = "rules.json";
const SETTINGS_FILE: &str = "settings.json";
const MOD_DIR: &str = "anime";

static STORE: OnceLock<Store> = OnceLock::new();

/// The process-wide store, initialised from the app's data dir on first use.
pub fn store(app: &AppHandle) -> AnimeResult<&'static Store> {
    if let Some(store) = STORE.get() {
        return Ok(store);
    }

    let root = app.path().app_data_dir().map_err(|err| {
        AnimeError::io("app data directory is unavailable").with_details(err.to_string())
    })?;
    let loaded = Store::open(root.join("mods").join(MOD_DIR));

    // Another command may have won the race; either store reads the same files.
    Ok(STORE.get_or_init(|| loaded))
}

pub struct Store {
    dir: PathBuf,
    rules: RwLock<Vec<RuleEntry>>,
    settings: RwLock<AnimeSettings>,
}

impl Store {
    /// Opens (and creates) the mod directory. Never fails: a corrupt file is
    /// logged and replaced by the default value in memory.
    pub fn open(dir: PathBuf) -> Self {
        if let Err(err) = fs::create_dir_all(&dir) {
            warn!("anime: cannot create {}: {err}", dir.display());
        }

        let rules = read_json::<Vec<RuleEntry>>(&dir.join(RULES_FILE))
            .map(|mut rules| {
                for entry in &mut rules {
                    entry.rule.normalize();
                    if entry.id.is_empty() {
                        entry.id = entry.rule.id();
                    }
                }
                rules.retain(|entry| !entry.id.is_empty());
                rules
            })
            .unwrap_or_default();

        let settings = read_json::<AnimeSettings>(&dir.join(SETTINGS_FILE))
            .map(|settings| AnimeSettings {
                repo_url: if settings.repo_url.trim().is_empty() {
                    AnimeSettings::default().repo_url
                } else {
                    settings.repo_url
                },
                mirror: settings.mirror,
            })
            .unwrap_or_default();

        info!("anime: opened {} ({} rule(s))", dir.display(), rules.len());

        Self {
            dir,
            rules: RwLock::new(rules),
            settings: RwLock::new(settings),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn rules(&self) -> Vec<RuleEntry> {
        self.rules.read().clone()
    }

    pub fn rule(&self, id: &str) -> Option<RuleEntry> {
        let id = id.trim().to_lowercase();
        self.rules
            .read()
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
    }

    /// Inserts or replaces a rule, preserving `installedAt` for known ids.
    pub fn save_rule(
        &self,
        mut rule: KazumiRule,
        source_repo: Option<String>,
    ) -> AnimeResult<RuleEntry> {
        rule.normalize();
        let id = rule.id();
        if id.is_empty() {
            return Err(AnimeError::bad_rule("rule name is required"));
        }

        let now = super::now_secs();
        let mut rules = self.rules.write();
        let entry = match rules.iter().position(|entry| entry.id == id) {
            Some(index) => {
                let existing = &mut rules[index];
                existing.rule = rule;
                existing.updated_at = now;
                if source_repo.is_some() {
                    existing.source_repo = source_repo;
                }
                existing.clone()
            }
            None => {
                let entry = RuleEntry::new(rule, source_repo);
                rules.push(entry.clone());
                entry
            }
        };

        persist_rules(&self.dir, &rules)?;
        Ok(entry)
    }

    pub fn delete_rule(&self, id: &str) -> AnimeResult<()> {
        let id = id.trim().to_lowercase();
        let mut rules = self.rules.write();
        let before = rules.len();
        rules.retain(|entry| entry.id != id);
        if rules.len() == before {
            return Err(AnimeError::not_found(format!(
                "rule `{id}` is not installed"
            )));
        }
        persist_rules(&self.dir, &rules)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> AnimeResult<RuleEntry> {
        let id = id.trim().to_lowercase();
        let mut rules = self.rules.write();
        let entry = rules
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or_else(|| AnimeError::not_found(format!("rule `{id}` is not installed")))?;
        entry.enabled = enabled;
        entry.updated_at = super::now_secs();
        let snapshot = entry.clone();
        persist_rules(&self.dir, &rules)?;
        Ok(snapshot)
    }

    /// Accepts a single rule object, an array of rules, or `{ "rules": [...] }`.
    pub fn import(&self, json: &str) -> AnimeResult<Vec<RuleEntry>> {
        let document: Value = serde_json::from_str(json).map_err(|err| {
            AnimeError::bad_rule("import is not valid JSON").with_details(err.to_string())
        })?;

        let values: Vec<Value> = match document {
            Value::Array(items) => items,
            Value::Object(mut map) => match map.remove("rules") {
                Some(Value::Array(items)) => items,
                Some(_) => {
                    return Err(AnimeError::bad_rule("`rules` must be an array"));
                }
                None => vec![Value::Object(map)],
            },
            _ => {
                return Err(AnimeError::bad_rule(
                    "import must be a rule object or array",
                ))
            }
        };

        if values.is_empty() {
            return Err(AnimeError::bad_rule("import contains no rules"));
        }

        let mut imported = Vec::with_capacity(values.len());
        for (index, value) in values.into_iter().enumerate() {
            let mut rule: KazumiRule = serde_json::from_value(value).map_err(|err| {
                AnimeError::bad_rule(format!("rule #{index} does not match the Kazumi schema"))
                    .with_details(err.to_string())
            })?;
            rule.normalize();
            if rule.id().is_empty() {
                return Err(AnimeError::bad_rule(format!("rule #{index} has no name")));
            }
            imported.push(self.save_rule(rule, None)?);
        }
        Ok(imported)
    }

    /// Kazumi-shaped export: a JSON array of rule objects.
    pub fn export(&self, ids: Option<&[String]>) -> AnimeResult<String> {
        let rules = self.rules.read();
        let selected: Vec<&KazumiRule> = rules
            .iter()
            .filter(|entry| match ids {
                Some(ids) if !ids.is_empty() => {
                    ids.iter().any(|id| id.trim().to_lowercase() == entry.id)
                }
                _ => true,
            })
            .map(|entry| &entry.rule)
            .collect();

        serde_json::to_string_pretty(&selected).map_err(AnimeError::from)
    }

    pub fn settings(&self) -> AnimeSettings {
        self.settings.read().clone()
    }

    pub fn set_settings(&self, settings: AnimeSettings) -> AnimeResult<()> {
        let settings = AnimeSettings {
            repo_url: if settings.repo_url.trim().is_empty() {
                AnimeSettings::default().repo_url
            } else {
                settings.repo_url.trim().to_owned()
            },
            mirror: settings.mirror.trim().to_owned(),
        };
        write_json(&self.dir.join(SETTINGS_FILE), &settings)?;
        *self.settings.write() = settings;
        Ok(())
    }
}

fn persist_rules(dir: &Path, rules: &[RuleEntry]) -> AnimeResult<()> {
    write_json(&dir.join(RULES_FILE), &rules)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Writes `value` as pretty JSON through `<name>.tmp` + rename.
fn write_json<T: Serialize>(path: &Path, value: &T) -> AnimeResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let encoded = serde_json::to_vec_pretty(value)?;
    let tmp = tmp_path(path);

    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&encoded)?;
        file.sync_all()?;
    }

    fs::rename(&tmp, path)?;
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            warn!("anime: cannot read {}: {err}", path.display());
            return None;
        }
    };

    match serde_json::from_slice(&bytes) {
        Ok(value) => Some(value),
        Err(err) => {
            warn!("anime: cannot parse {}: {err}", path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("mods").join("anime"));
        (dir, store)
    }

    fn demo_rule(name: &str, version: &str) -> KazumiRule {
        KazumiRule {
            name: name.to_owned(),
            version: version.to_owned(),
            base_url: "https://h.example/".to_owned(),
            search_url: "https://h.example/search?q=@keyword".to_owned(),
            ..KazumiRule::default()
        }
    }

    #[test]
    fn saves_and_reloads_rules_atomically() {
        let (dir, store) = temp_store();
        store.save_rule(demo_rule("Demo", "1.0"), None).unwrap();

        let rules_path = dir.path().join("mods").join("anime").join(RULES_FILE);
        assert!(rules_path.exists());
        assert!(
            !tmp_path(&rules_path).exists(),
            "no .tmp may be left behind"
        );

        // A fresh store on the same directory sees the same rules.
        let reopened = Store::open(dir.path().join("mods").join("anime"));
        let rules = reopened.rules();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].id, "demo");
        assert_eq!(rules[0].rule.version, "1.0");
        assert!(rules[0].enabled);
    }

    #[test]
    fn saving_the_same_id_updates_instead_of_duplicating() {
        let (_dir, store) = temp_store();
        let first = store.save_rule(demo_rule("Demo", "1.0"), None).unwrap();
        let second = store.save_rule(demo_rule("demo", "2.0"), None).unwrap();

        assert_eq!(store.rules().len(), 1);
        assert_eq!(second.rule.version, "2.0");
        assert_eq!(second.installed_at, first.installed_at);
        assert!(second.updated_at >= first.updated_at);
    }

    #[test]
    fn corrupt_files_degrade_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mod_dir = dir.path().join("mods").join("anime");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::write(mod_dir.join(RULES_FILE), b"{not json").unwrap();
        fs::write(mod_dir.join(SETTINGS_FILE), b"[1,2,3]").unwrap();

        let store = Store::open(mod_dir);
        assert!(store.rules().is_empty());
        assert_eq!(store.settings(), AnimeSettings::default());
    }

    #[test]
    fn enable_disable_and_delete() {
        let (_dir, store) = temp_store();
        store.save_rule(demo_rule("Demo", "1.0"), None).unwrap();

        assert!(!store.set_enabled("demo", false).unwrap().enabled);
        assert!(!store.rule("demo").unwrap().enabled);

        store.delete_rule("demo").unwrap();
        assert!(store.rule("demo").is_none());
        assert_eq!(
            store.delete_rule("demo").unwrap_err().code,
            super::super::error::NOT_FOUND
        );
    }

    #[test]
    fn import_accepts_all_three_shapes_and_export_round_trips() {
        let (_dir, store) = temp_store();
        let single = r#"{"name":"One","api":"5","extraKey":true}"#;
        assert_eq!(store.import(single).unwrap().len(), 1);

        let array = r#"[{"name":"Two"},{"name":"Three"}]"#;
        assert_eq!(store.import(array).unwrap().len(), 2);

        let envelope = r#"{"rules":[{"name":"Four"}]}"#;
        assert_eq!(store.import(envelope).unwrap().len(), 1);

        assert_eq!(store.rules().len(), 4);

        let exported = store.export(None).unwrap();
        let parsed: Vec<KazumiRule> = serde_json::from_str(&exported).unwrap();
        assert_eq!(parsed.len(), 4);
        let one = parsed.iter().find(|rule| rule.name == "One").unwrap();
        assert_eq!(one.api, "5");
        assert_eq!(one.extra.get("extraKey"), Some(&Value::Bool(true)));

        let only = store.export(Some(&["two".to_owned()])).unwrap();
        let parsed: Vec<KazumiRule> = serde_json::from_str(&only).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Two");
    }

    #[test]
    fn settings_round_trip() {
        let (dir, store) = temp_store();
        let settings = AnimeSettings {
            repo_url: "https://rules.example/".to_owned(),
            mirror: "ghProxy".to_owned(),
        };
        store.set_settings(settings.clone()).unwrap();
        assert_eq!(store.settings(), settings);

        let reopened = Store::open(dir.path().join("mods").join("anime"));
        assert_eq!(reopened.settings(), settings);
    }
}
