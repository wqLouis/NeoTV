//! Live checks against real sites and the real rules repository.
//!
//! Everything here needs the network and a site that still answers, so the
//! tests are `#[ignore]`d. Run them deliberately:
//!
//! ```text
//! cargo test --offline --test anime_live -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Run them serially: several tests hit agedm.io, and the site rate-limits
//! parallel requests hard enough that the whole batch looks broken.
//! Targets: AGE (XPath search + chapters + play page), moonci (JSON API search +
//! XPath chapters), 7sefun (XPath search). dmbus/mutefun are WAF-blocked and LMM
//! is captcha-gated, so they are deliberately not used as pass/fail gates.

use neotv_lib::mods::anime::engine;
use neotv_lib::mods::anime::error;
use neotv_lib::mods::anime::media;
use neotv_lib::mods::anime::repo;
use neotv_lib::mods::anime::schema::{KazumiRule, DEFAULT_REPO_URL};

const AGE_DETAIL: &str = "https://www.agedm.io/detail/20260029";
const AGE_EPISODE: &str = "https://www.agedm.io/play/20260029/1/1";
const MOONCI_DETAIL: &str = "https://www.moonci.com/anime/272.html";
const KEYWORD: &str = "芙莉莲";

async fn rule(name: &str) -> KazumiRule {
    let mut rule = repo::fetch_rule(DEFAULT_REPO_URL, "direct", name)
        .await
        .unwrap_or_else(|err| panic!("cannot fetch rule {name}: {err}"));
    rule.normalize();
    rule
}

#[tokio::test]
#[ignore = "network: Kazumi rules repo + agedm.io"]
async fn age_xpath_search_returns_results() {
    let age = rule("AGE").await;
    let run = engine::search_traced(&age, KEYWORD)
        .await
        .expect("AGE search");
    println!(
        "AGE search: {} item(s) diagnostics={:?}",
        run.items.len(),
        run.diagnostics
    );

    assert!(
        !run.items.is_empty(),
        "AGE returned no results for {KEYWORD}"
    );
    for item in run.items.iter().take(5) {
        println!("  {} -> {}", item.name, item.source);
        assert!(
            item.source.starts_with("https://www.agedm.io/"),
            "unexpected source: {}",
            item.source
        );
    }
}

#[tokio::test]
#[ignore = "network: Kazumi rules repo + agedm.io"]
async fn age_chapters_return_roads() {
    let age = rule("AGE").await;
    let roads = engine::chapters(&age, AGE_DETAIL)
        .await
        .expect("AGE chapters");
    println!("AGE roads: {}", roads.len());

    assert!(!roads.is_empty());
    for road in roads.iter().take(3) {
        println!(
            "  {} — {} episode(s), first {}",
            road.name,
            road.urls.len(),
            road.urls[0]
        );
        assert!(!road.urls.is_empty());
        assert_eq!(road.identifiers.len(), road.urls.len());
        assert!(road.urls[0].starts_with("https://www.agedm.io/play/"));
    }
}

#[tokio::test]
#[ignore = "network: Kazumi rules repo + moonci.com"]
async fn moonci_api_search_returns_results() {
    let moonci = rule("moonci").await;
    assert!(moonci.uses_api_search());

    let run = engine::search_traced(&moonci, KEYWORD)
        .await
        .expect("moonci search");
    println!(
        "moonci search: {} item(s) json={}",
        run.items.len(),
        run.json
    );

    assert!(!run.items.is_empty(), "moonci returned no results");
    for item in run.items.iter().take(5) {
        println!("  {} -> {}", item.name, item.source);
        assert!(
            item.source.contains("moonci.com/anime/"),
            "unexpected source: {}",
            item.source
        );
    }
}

#[tokio::test]
#[ignore = "network: Kazumi rules repo + moonci.com"]
async fn moonci_chapters_return_roads() {
    let moonci = rule("moonci").await;
    let roads = engine::chapters(&moonci, MOONCI_DETAIL)
        .await
        .expect("moonci chapters");
    println!("moonci roads: {}", roads.len());

    assert!(!roads.is_empty());
    for road in roads.iter().take(3) {
        println!(
            "  {} — {} episode(s), first {}",
            road.name,
            road.urls.len(),
            road.urls[0]
        );
        assert!(road.urls[0].contains("/play/"));
    }
}

#[tokio::test]
#[ignore = "network: Kazumi rules repo + 7sefun.top"]
async fn se7fun_xpath_search_returns_results() {
    let rule = rule("7sefun").await;
    let run = engine::search_traced(&rule, KEYWORD)
        .await
        .expect("7sefun search");
    println!(
        "7sefun search: {} item(s) diagnostics={:?}",
        run.items.len(),
        run.diagnostics
    );

    assert!(!run.items.is_empty(), "7sefun returned no results");
    for item in run.items.iter().take(5) {
        println!("  {} -> {}", item.name, item.source);
        assert!(
            item.source.starts_with("https://www.7sefun.top/"),
            "unexpected source: {}",
            item.source
        );
    }
}

/// AGE's play page embeds a cloud-parse iframe whose playlist only exists after
/// JavaScript runs, so the static pass must either find a URL or answer with the
/// documented `webview_required` code — never a panic or an unrelated error.
#[tokio::test]
#[ignore = "network: Kazumi rules repo + agedm.io"]
async fn age_media_static_is_a_url_or_the_documented_webview_path() {
    let age = rule("AGE").await;

    match media::resolve_static(&age, AGE_EPISODE).await {
        Ok(resolution) => {
            println!(
                "AGE static media: {} ({}, {})",
                resolution.url, resolution.kind, resolution.strategy
            );
            assert!(resolution.url.starts_with("http"));
            assert!(resolution.headers.contains_key("user-agent"));
        }
        Err(err) => {
            println!("AGE static media: {} — {}", err.code, err.message);
            assert!(
                matches!(
                    err.code.as_str(),
                    error::WEBVIEW_REQUIRED | error::UNSUPPORTED
                ),
                "unexpected error code: {err}"
            );
        }
    }
}

#[tokio::test]
#[ignore = "network: Kazumi rules repo"]
async fn repository_catalog_lists_the_shared_rules() {
    let dir = tempfile::tempdir().unwrap();
    let store = neotv_lib::mods::anime::store::Store::open(dir.path().to_path_buf());

    let catalog = repo::fetch_catalog(&store, DEFAULT_REPO_URL, "direct")
        .await
        .expect("catalog");
    println!("catalog: {} entries", catalog.entries.len());

    assert!(catalog.entries.len() > 5);
    let age = catalog
        .entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case("AGE"))
        .expect("AGE is in the index");
    assert!(!age.version.is_empty());
    assert!(!age.installed);
}
