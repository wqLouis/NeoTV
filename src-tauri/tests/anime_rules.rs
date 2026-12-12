//! Fixture-driven checks for the anime mod.
//!
//! Every fixture under `tests/fixtures/anime/` is real data captured from a live
//! site (markup) or from `Predidit/KazumiRules` (rules), so these tests exercise
//! the same selectors a Kazumi rule ships with — no network involved.

use std::collections::BTreeMap;

use neotv_lib::mods::anime::engine;
use neotv_lib::mods::anime::error;
use neotv_lib::mods::anime::media;
use neotv_lib::mods::anime::schema::{ApiSearchConfig, KazumiRule, MediaResolution, RuleEntry};
use neotv_lib::mods::anime::store::Store;

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/anime/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path}: {err}"))
}

fn rule(name: &str) -> KazumiRule {
    let mut rule: KazumiRule = serde_json::from_str(&fixture(name))
        .unwrap_or_else(|err| panic!("{name} is not a Kazumi rule: {err}"));
    rule.normalize();
    rule
}

// ---------------------------------------------------------------------------
// Schema round-trip
// ---------------------------------------------------------------------------

#[test]
fn rules_round_trip_through_the_schema() {
    for name in ["AGE.json", "moonci.json", "7sefun.json"] {
        let original = rule(name);
        let encoded = serde_json::to_string(&original).unwrap();
        let reparsed: KazumiRule = serde_json::from_str(&encoded).unwrap();

        assert_eq!(reparsed, original, "{name} did not round-trip");
        assert!(!original.name.is_empty());
        assert_eq!(original.kind, "anime");
        assert_eq!(original.id(), original.name.to_lowercase());
    }
}

#[test]
fn age_rule_maps_every_documented_field() {
    let age = rule("AGE.json");
    assert_eq!(age.api, "5");
    assert_eq!(age.name, "AGE");
    assert_eq!(age.version, "1.6");
    assert_eq!(age.base_url, "https://www.agedm.io/");
    assert_eq!(age.search_url, "https://www.agedm.io/search?query=@keyword");
    assert_eq!(age.search_list, "//div[2]/div/section/div/div/div/div");
    assert_eq!(age.search_name, "//div/div[2]/h5/a");
    assert_eq!(age.search_result, "//div/div[2]/h5/a");
    assert_eq!(
        age.chapter_roads,
        "//div[2]/div/section/div/div[2]/div[2]/div[2]/div"
    );
    assert_eq!(age.chapter_result, "//ul/li/a");
    // Defaults the rule does not spell out.
    assert_eq!(age.search_mode, "xpath");
    assert_eq!(age.chapter_mode, "xpath");
    assert!(age.use_native_player);
    assert!(!age.use_post);
}

#[test]
fn unknown_fields_survive_an_import_export_cycle() {
    let raw = r#"{
        "api": "5", "type": "anime", "name": "Future", "version": "0.1",
        "baseURL": "https://h.example/", "searchURL": "https://h.example/s?q=@keyword",
        "searchList": "//div", "searchName": "//a", "searchResult": "//a",
        "chapterRoads": "//ul", "chapterResult": "//a",
        "brandNewField": {"nested": [1, 2, 3]},
        "searchMode": "api",
        "searchApiConfig": {"request": {"url": "https://h.example/api"}, "listPath": "$.data[*]"}
    }"#;
    let mut rule: KazumiRule = serde_json::from_str(raw).unwrap();
    rule.normalize();

    let encoded: serde_json::Value = serde_json::to_value(&rule).unwrap();
    assert_eq!(encoded["brandNewField"]["nested"][2], 3);
    assert_eq!(encoded["baseURL"], "https://h.example/");
    assert_eq!(encoded["searchURL"], "https://h.example/s?q=@keyword");
    assert_eq!(encoded["searchMode"], "api");
    // The api config keeps the fields the rule set and fills the documented
    // defaults for the rest.
    assert_eq!(encoded["searchApiConfig"]["listPath"], "$.data[*]");
    assert_eq!(encoded["searchApiConfig"]["namePath"], "$.name");
}

// ---------------------------------------------------------------------------
// XPath against captured pages
// ---------------------------------------------------------------------------

#[test]
fn age_search_selectors_find_the_captured_results() {
    let age = rule("AGE.json");
    let run = engine::parse_xpath_search(&age, &fixture("search_age.html")).unwrap();

    assert_eq!(run.items.len(), 2, "diagnostics: {:?}", run.diagnostics);
    assert_eq!(run.items[0].name, "葬送的芙莉莲 第二季");
    assert_eq!(run.items[0].source, "https://www.agedm.io/detail/20260029");
    assert_eq!(run.items[1].name, "葬送的芙莉莲");
    assert_eq!(run.items[1].source, "https://www.agedm.io/detail/20230207");
}

#[test]
fn se7fun_search_selectors_find_the_captured_results() {
    let rule = rule("7sefun.json");
    let run = engine::parse_xpath_search(&rule, &fixture("search_7sefun.html")).unwrap();

    assert!(!run.items.is_empty(), "diagnostics: {:?}", run.diagnostics);
    assert_eq!(run.items[0].name, "葬送的芙莉莲第二季");
    // The rule only ships a path; the baseURL makes it absolute.
    assert_eq!(
        run.items[0].source,
        "https://www.7sefun.top/voddetail/26976.html"
    );
}

#[test]
fn age_chapter_selectors_build_roads() {
    let age = rule("AGE.json");
    let run = engine::parse_xpath_chapters(&age, &fixture("chapters_age.html")).unwrap();

    assert_eq!(run.roads.len(), 7, "diagnostics: {:?}", run.diagnostics);
    assert_eq!(run.roads[0].name, "播放线路1");
    assert_eq!(run.roads[0].urls.len(), 10);
    assert_eq!(run.roads[0].identifiers[0], "第01集");
    assert_eq!(
        run.roads[0].urls[0],
        "https://www.agedm.io/play/20260029/1/1"
    );
    assert_eq!(
        run.roads[6].urls[0],
        "https://www.agedm.io/play/20260029/7/1"
    );
}

#[test]
fn moonci_chapter_selectors_build_roads() {
    let moonci = rule("moonci.json");
    let run = engine::parse_xpath_chapters(&moonci, &fixture("chapters_moonci.html")).unwrap();

    assert_eq!(run.roads.len(), 3, "diagnostics: {:?}", run.diagnostics);
    assert_eq!(run.roads[0].urls.len(), 10);
    assert_eq!(
        run.roads[0].urls[0],
        "https://www.moonci.com/anime/272/play/1-1.html"
    );
    assert_eq!(run.roads[2].identifiers[0], "第01话");
}

// ---------------------------------------------------------------------------
// API mode
// ---------------------------------------------------------------------------

#[test]
fn moonci_api_search_parses_the_captured_payload() {
    let moonci = rule("moonci.json");
    assert!(moonci.uses_api_search());
    let config: ApiSearchConfig = moonci.search_api_config.clone().unwrap();

    let run = engine::parse_api_search(&config, &fixture("moonci_suggest.json"), &moonci.base_url)
        .unwrap();
    assert!(run.json);
    assert_eq!(run.items.len(), 2);
    assert_eq!(run.items[0].name, "葬送的芙莉莲 第二季");
    assert_eq!(run.items[0].source, "https://www.moonci.com/anime/272.html");
    assert_eq!(run.items[1].source, "https://www.moonci.com/anime/9.html");
}

#[test]
fn api_search_rejects_a_payload_that_is_not_json() {
    let moonci = rule("moonci.json");
    let config = moonci.search_api_config.clone().unwrap();
    let error = engine::parse_api_search(&config, "<html></html>", &moonci.base_url).unwrap_err();
    assert_eq!(error.code, error::PARSE);
}

// ---------------------------------------------------------------------------
// Static media extraction
// ---------------------------------------------------------------------------

#[test]
fn static_extraction_handles_the_captured_media_shapes() {
    let direct = media::extract(
        &fixture("media_direct.html"),
        "https://www.agedm.io/play/20260029/1/1",
    );
    assert_eq!(
        direct.media,
        vec!["https://cdn.example.com/hls/20260029/1/index.m3u8?token=abc"]
    );

    let maccms = media::extract(
        &fixture("media_player_aaaa.html"),
        "https://www.example.com/vodplay/1-1-1.html",
    );
    assert_eq!(
        maccms.media,
        vec!["https://cdn.example.com/maccms/index.m3u8"]
    );

    let iframe = media::extract(
        &fixture("media_iframe.html"),
        "https://www.agedm.io/play/20260029/1/1",
    );
    assert_eq!(iframe.iframes.len(), 1);
    assert!(iframe.iframes[0].contains("yyds.wuzhoupai.com"));

    // The real AGE play page only embeds a cloud-parse page: no static playlist.
    let play_page = fixture("media_cloud_parse.html");
    assert!(
        media::extract(&play_page, "https://yyds.wuzhoupai.com:8443/?url=age_x")
            .media
            .is_empty()
    );
}

#[test]
fn media_resolution_shape_is_camel_case() {
    let mut headers = BTreeMap::new();
    headers.insert("user-agent".to_owned(), "UA".to_owned());
    let resolution = MediaResolution::new(
        "https://cdn.example/a.m3u8".to_owned(),
        "static",
        headers,
        "https://www.agedm.io/play/1/1",
    );
    let encoded = serde_json::to_value(&resolution).unwrap();
    assert_eq!(encoded["kind"], "hls");
    assert_eq!(encoded["strategy"], "static");
    assert_eq!(encoded["pageUrl"], "https://www.agedm.io/play/1/1");
    assert_eq!(encoded["headers"]["user-agent"], "UA");
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

#[test]
fn store_writes_rules_atomically_and_reloads_them() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("mods").join("anime"));

    let age = rule("AGE.json");
    let entry = store
        .save_rule(age.clone(), Some("https://rules.example/".to_owned()))
        .unwrap();
    assert_eq!(entry.id, "age");
    assert!(entry.enabled);
    assert_eq!(entry.source_repo.as_deref(), Some("https://rules.example/"));

    let rules_path = dir.path().join("mods").join("anime").join("rules.json");
    let on_disk = std::fs::read_to_string(&rules_path).unwrap();
    let parsed: Vec<RuleEntry> = serde_json::from_str(&on_disk).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].rule.version, "1.6");

    // No temp file may survive an atomic write.
    assert!(!rules_path.with_file_name("rules.json.tmp").exists());

    let reopened = Store::open(dir.path().join("mods").join("anime"));
    assert_eq!(reopened.rules(), store.rules());

    let exported = store.export(None).unwrap();
    let exported: Vec<KazumiRule> = serde_json::from_str(&exported).unwrap();
    assert_eq!(exported, vec![age]);
}

#[test]
fn store_defaults_to_the_kazumi_rules_repository() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("mods").join("anime"));
    let settings = store.settings();
    assert_eq!(
        settings.repo_url,
        "https://raw.githubusercontent.com/Predidit/KazumiRules/main/"
    );
    assert_eq!(settings.mirror, "direct");
}
