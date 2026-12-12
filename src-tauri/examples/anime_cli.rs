//! Offline-first harness for the anime mod backend.
//!
//! Drives the same engine the IPC commands drive, without the UI:
//!
//! ```text
//! cargo run --example anime_cli -- search AGE 芙莉莲
//! cargo run --example anime_cli -- chapters AGE https://www.agedm.io/detail/20260029
//! cargo run --example anime_cli -- media AGE https://www.agedm.io/play/20260029/1/1
//! cargo run --example anime_cli -- probe AGE https://www.agedm.io/play/20260029/1/1
//! cargo run --example anime_cli -- catalog
//! ```
//!
//! Rules are read from `target/anime-rules/<Name>.json` when present (so a run
//! works offline), otherwise fetched from the Kazumi rules repository and
//! cached there. `ANIME_RULES_DIR` and `ANIME_REPO` override both.
//!
//! `probe` cannot open the invisible sniffer window — that needs the running
//! desktop app (`anime_probe_media`) — so it prints the static outcome and the
//! `webview_required`/`unsupported` path instead.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use neotv_lib::mods::anime::error;
use neotv_lib::mods::anime::schema::{is_hls, KazumiRule, DEFAULT_REPO_URL};
use neotv_lib::mods::anime::{engine, media, repo};

const USAGE: &str = "\
anime_cli — drive the NeoTV anime mod backend

USAGE:
    anime_cli search   <RULE> <KEYWORD>
    anime_cli chapters <RULE> <DETAIL-URL>
    anime_cli media    <RULE> <EPISODE-URL>
    anime_cli probe    <RULE> <EPISODE-URL>
    anime_cli catalog  [REPO-URL]

ENV:
    ANIME_RULES_DIR  rule cache directory (default: target/anime-rules)
    ANIME_REPO       rules repository (default: the Kazumi rules repo)
";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    match run(&args).await {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: &[String]) -> Result<ExitCode, String> {
    let action = args[0].as_str();

    if action == "catalog" {
        let repo_url = args.get(1).cloned().unwrap_or_else(|| {
            std::env::var("ANIME_REPO").unwrap_or_else(|_| DEFAULT_REPO_URL.to_owned())
        });
        let store = temp_store()?;
        let catalog = repo::fetch_catalog(store, &repo_url, "direct")
            .await
            .map_err(|err| format!("catalog failed: {err}"))?;
        println!(
            "repo:  {}\nmirror: {}\nrules: {}",
            catalog.repo,
            catalog.mirror,
            catalog.entries.len()
        );
        for entry in catalog.entries.iter().take(50) {
            println!(
                "  {:<16} v{:<6} update={:<14} native={}",
                entry.name, entry.version, entry.last_update, entry.use_native_player
            );
        }
        return Ok(ExitCode::SUCCESS);
    }

    let (rule_name, argument) = match (args.get(1), args.get(2)) {
        (Some(name), Some(argument)) => (name, argument),
        _ => {
            print!("{USAGE}");
            return Ok(ExitCode::FAILURE);
        }
    };

    let rule = load_rule(rule_name).await?;
    println!(
        "rule:  {} v{} (api {}) modes: search={} chapters={}",
        rule.name, rule.version, rule.api, rule.search_mode, rule.chapter_mode
    );
    println!("base:  {}\n", rule.base_url);

    match action {
        "search" => {
            let started = std::time::Instant::now();
            let run = engine::search_traced(&rule, argument)
                .await
                .map_err(|err| format!("search failed: {err}"))?;
            println!(
                "items: {} ({} ms, json={})",
                run.items.len(),
                started.elapsed().as_millis(),
                run.json
            );
            for item in &run.items {
                println!("  {}\n    {}", item.name, item.source);
            }
            for diagnostic in &run.diagnostics {
                println!("  ! {diagnostic}");
            }
            Ok(ExitCode::SUCCESS)
        }
        "chapters" => {
            let started = std::time::Instant::now();
            let run = engine::chapters_traced(&rule, argument)
                .await
                .map_err(|err| format!("chapters failed: {err}"))?;
            println!(
                "roads: {} ({} ms)",
                run.roads.len(),
                started.elapsed().as_millis()
            );
            for road in &run.roads {
                println!("  {} — {} episode(s)", road.name, road.urls.len());
                for (name, url) in road.identifiers.iter().zip(&road.urls).take(3) {
                    println!("    {name}  {url}");
                }
                if road.urls.len() > 3 {
                    println!("    …");
                }
            }
            for diagnostic in &run.diagnostics {
                println!("  ! {diagnostic}");
            }
            Ok(ExitCode::SUCCESS)
        }
        "media" => report_media(media::resolve_static(&rule, argument).await),
        "probe" => {
            // The static pass first, exactly like `anime_probe_media`.
            match media::resolve_static(&rule, argument).await {
                Ok(resolution) => report_media(Ok(resolution)),
                Err(err) => {
                    println!("static: {} — {}", err.code, err.message);
                    println!(
                        "webview: not available in this harness (needs the desktop app; \
                         `anime_probe_media` opens the invisible anime-probe window)"
                    );
                    Ok(ExitCode::from(2))
                }
            }
        }
        other => {
            eprintln!("unknown action: {other}\n");
            print!("{USAGE}");
            Ok(ExitCode::FAILURE)
        }
    }
}

fn report_media(
    result: Result<neotv_lib::mods::anime::schema::MediaResolution, error::AnimeError>,
) -> Result<ExitCode, String> {
    match result {
        Ok(resolution) => {
            println!(
                "media: {} ({}, {})",
                resolution.url, resolution.kind, resolution.strategy
            );
            assert_eq!(
                resolution.kind,
                if is_hls(&resolution.url) {
                    "hls"
                } else {
                    "native"
                }
            );
            for (name, value) in &resolution.headers {
                println!("  {name}: {value}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(err) => {
            println!("media: {} — {}", err.code, err.message);
            if let Some(details) = &err.details {
                println!("  details: {details}");
            }
            // `webview_required` and `unsupported` are documented outcomes, not
            // crashes: the play page needs JavaScript to produce a playlist.
            if err.code == error::WEBVIEW_REQUIRED || err.code == error::UNSUPPORTED {
                println!("hint: use `probe` (in the desktop app) to sniff it from a webview");
                return Ok(ExitCode::from(2));
            }
            Ok(ExitCode::FAILURE)
        }
    }
}

async fn load_rule(name: &str) -> Result<KazumiRule, String> {
    let cached = rule_cache_path(name)?;
    if cached.exists() {
        let text = std::fs::read_to_string(&cached)
            .map_err(|err| format!("cannot read {}: {err}", cached.display()))?;
        let mut rule: KazumiRule = serde_json::from_str(&text)
            .map_err(|err| format!("{} is not a Kazumi rule: {err}", cached.display()))?;
        rule.normalize();
        eprintln!("loaded: {}", cached.display());
        return Ok(rule);
    }

    let repo_url = std::env::var("ANIME_REPO").unwrap_or_else(|_| DEFAULT_REPO_URL.to_owned());
    eprintln!("fetching: {repo_url}{name}.json");
    let rule = repo::fetch_rule(&repo_url, "direct", name)
        .await
        .map_err(|err| format!("cannot fetch rule {name}: {err}"))?;

    if let Some(parent) = cached.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&rule) {
        let _ = std::fs::write(&cached, text);
    }
    Ok(rule)
}

fn rule_cache_path(name: &str) -> Result<PathBuf, String> {
    let dir = match std::env::var("ANIME_RULES_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => PathBuf::from("target").join("anime-rules"),
    };
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    Ok(dir.join(format!("{safe}.json")))
}

/// A throwaway store so catalog/install paths can be exercised without touching
/// the real app data directory.
fn temp_store() -> Result<&'static neotv_lib::mods::anime::store::Store, String> {
    let dir = std::env::temp_dir().join("neotv-anime-cli");
    if !Path::new(&dir).exists() {
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    }
    // Leak on purpose: the process is short-lived and the store outlives calls.
    Ok(Box::leak(Box::new(
        neotv_lib::mods::anime::store::Store::open(dir),
    )))
}
