//! Rule execution: search, chapters, and the trace view the rule editor uses.
//!
//! The two modes of a Kazumi rule (`xpath` and `api`) are implemented side by
//! side for both phases, and the parsing helpers are pure so fixtures can drive
//! them without a network.

use std::collections::BTreeMap;

use regex::Regex;
use serde_json::{Map, Value};
use url::Url;

use super::error::{AnimeError, AnimeResult};
use super::html::{self, HtmlDocument};
use super::jsonpath::JsonPath;
use super::net::{self, PreparedRequest};
use super::schema::{
    AntiCrawlerConfig, ApiChapterConfig, ApiSearchConfig, KazumiRule, Road, SearchItem,
};
use super::template::{self, value_to_string};
use super::urls::normalize_episode_url;

/// What one search run saw and produced.
#[derive(Debug, Clone, Default)]
pub struct SearchRun {
    pub raw: String,
    pub items: Vec<SearchItem>,
    pub diagnostics: Vec<String>,
    pub matched: Vec<String>,
    pub json: bool,
}

/// What one chapter run saw and produced.
#[derive(Debug, Clone, Default)]
pub struct ChapterRun {
    pub raw: String,
    pub roads: Vec<Road>,
    pub diagnostics: Vec<String>,
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

/// Searches one rule.
pub async fn search(rule: &KazumiRule, keyword: &str) -> AnimeResult<Vec<SearchItem>> {
    Ok(search_traced(rule, keyword).await?.items)
}

/// Searches one rule, keeping the raw response and diagnostics.
pub async fn search_traced(rule: &KazumiRule, keyword: &str) -> AnimeResult<SearchRun> {
    rule.validate_for_search()?;

    if rule.uses_api_search() {
        let config = rule.search_api_config.clone().unwrap_or_default();
        let request = prepare_api_request(&config.request, keyword)?;
        let page = net::execute(rule, &request).await?;
        if detect_captcha(&page.text, &rule.anti_crawler_config) {
            return Err(captcha_error(rule));
        }
        let mut run = parse_api_search(&config, &page.text, &rule.base_url)?;
        run.json = true;
        run.raw = page.text;
        return Ok(run);
    }

    let request = prepare_xpath_search(rule, keyword)?;
    let page = net::execute(rule, &request).await?;
    if detect_captcha(&page.text, &rule.anti_crawler_config) {
        return Err(captcha_error(rule));
    }

    let mut run = parse_xpath_search(rule, &page.text)?;
    run.raw = page.text;
    Ok(run)
}

/// Builds the search request for an XPath rule (`usePost` moves the query into
/// a form body).
pub fn prepare_xpath_search(rule: &KazumiRule, keyword: &str) -> AnimeResult<PreparedRequest> {
    let url = template::substitute_keyword(rule.search_url.trim(), keyword);
    validate_absolute(&url, "searchURL")?;

    if rule.use_post {
        let (base, pairs) = net::split_query(&url);
        return Ok(PreparedRequest::post_form(base, pairs));
    }

    Ok(PreparedRequest::get(url))
}

/// Parses an XPath search page. Item selectors run in item context.
pub fn parse_xpath_search(rule: &KazumiRule, raw: &str) -> AnimeResult<SearchRun> {
    let document = HtmlDocument::parse(raw);
    let root = document.root();
    let nodes = document.query(root, &rule.search_list)?;

    let mut run = SearchRun::default();
    for (index, node) in nodes.iter().enumerate() {
        let name = document
            .query_first(*node, &rule.search_name)?
            .map(html::string_value)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let source = document
            .query_first(*node, &rule.search_result)?
            .and_then(|node| html::attribute(node, "href"))
            .unwrap_or_default();

        if name.is_empty() || source.is_empty() {
            run.diagnostics
                .push(format!("搜索节点 {index} 缺少名称或来源，已跳过"));
            continue;
        }

        run.items.push(SearchItem {
            name,
            source: normalize_episode_url(&rule.base_url, &source),
        });
        run.matched
            .push(html::string_value(*node).trim().to_owned());
    }

    Ok(run)
}

/// Parses an API search response.
pub fn parse_api_search(
    config: &ApiSearchConfig,
    raw: &str,
    base_url: &str,
) -> AnimeResult<SearchRun> {
    JsonPath::parse(&config.list_path)?;
    JsonPath::parse(&config.name_path)?;
    JsonPath::parse(&config.source_path)?;
    if !config.source_template.is_empty() && !config.source_template.contains("@source") {
        return Err(AnimeError::bad_rule(
            "searchApiConfig.sourceTemplate must reference @source",
        ));
    }

    let document = decode_json(raw)?;
    let list_path = JsonPath::parse(&config.list_path)?;
    let name_path = JsonPath::parse(&config.name_path)?;
    let source_path = JsonPath::parse(&config.source_path)?;

    let mut run = SearchRun {
        json: true,
        ..SearchRun::default()
    };

    for (index, node) in list_path.read(&document).into_iter().enumerate() {
        let name = name_path
            .read_first(&node)
            .map(|value| value_to_string(&value).trim().to_owned())
            .unwrap_or_default();
        let source = source_path
            .read_first(&node)
            .map(|value| value_to_string(&value).trim().to_owned())
            .unwrap_or_default();

        if name.is_empty() || source.is_empty() {
            run.diagnostics
                .push(format!("搜索节点 {index} 缺少名称或来源，已跳过"));
            continue;
        }

        let src = if config.source_template.is_empty() {
            source.clone()
        } else {
            template::substitute_source(&config.source_template, &source)
        };
        run.items.push(SearchItem {
            name,
            source: normalize_episode_url(base_url, &src),
        });
        run.matched.push(node.to_string());
    }

    Ok(run)
}

pub fn prepare_api_request(
    config: &super::schema::ApiRequestConfig,
    keyword: &str,
) -> AnimeResult<PreparedRequest> {
    let mut variables = Map::new();
    variables.insert("keyword".to_owned(), Value::String(keyword.to_owned()));
    net::prepare_api_request(config, &variables)
}

// ---------------------------------------------------------------------------
// Chapters
// ---------------------------------------------------------------------------

/// Queries the roads of one title.
pub async fn chapters(rule: &KazumiRule, source: &str) -> AnimeResult<Vec<Road>> {
    Ok(chapters_traced(rule, source).await?.roads)
}

/// Queries the roads and keeps the raw response plus diagnostics.
pub async fn chapters_traced(rule: &KazumiRule, source: &str) -> AnimeResult<ChapterRun> {
    rule.validate_for_chapters()?;

    let url = normalize_episode_url(&rule.base_url, source);
    validate_absolute(&url, "chapter source")?;

    let page = net::fetch_page(rule, &url).await?;

    if rule.uses_api_chapters() {
        let config = rule.chapter_api_config.clone().unwrap_or_default();
        let mut run = parse_api_chapters(&config, &page.text, &rule.base_url, &url)?;
        run.raw = page.text;
        if run.roads.is_empty() {
            return Err(AnimeError::no_results(format!(
                "rule {} returned no playable roads",
                rule.name
            )));
        }
        return Ok(run);
    }

    let mut run = parse_xpath_chapters(rule, &page.text)?;
    run.raw = page.text;
    if run.roads.is_empty() {
        return Err(AnimeError::no_results(format!(
            "rule {} returned no playable roads",
            rule.name
        )));
    }
    Ok(run)
}

/// Parses chapter roads out of a detail page.
pub fn parse_xpath_chapters(rule: &KazumiRule, raw: &str) -> AnimeResult<ChapterRun> {
    let document = HtmlDocument::parse(raw);
    let root = document.root();
    let road_nodes = document.query(root, &rule.chapter_roads)?;

    let mut run = ChapterRun::default();
    for (road_index, road) in road_nodes.iter().enumerate() {
        let episodes = document.query(*road, &rule.chapter_result)?;
        let mut urls = Vec::new();
        let mut names = Vec::new();

        for (episode_index, episode) in episodes.iter().enumerate() {
            let Some(href) = html::attribute(*episode, "href") else {
                run.diagnostics.push(format!(
                    "线路 {road_index} 的剧集节点 {episode_index} 缺少 URL，已跳过"
                ));
                continue;
            };
            if href.is_empty() {
                run.diagnostics.push(format!(
                    "线路 {road_index} 的剧集节点 {episode_index} 缺少 URL，已跳过"
                ));
                continue;
            }
            let name = strip_whitespace(&html::string_value(*episode));
            urls.push(normalize_episode_url(&rule.base_url, &href));
            names.push(if name.is_empty() {
                format!("第{}集", episode_index + 1)
            } else {
                name
            });
        }

        if urls.is_empty() {
            run.diagnostics
                .push(format!("线路 {road_index} 没有有效剧集，已跳过"));
            continue;
        }

        run.roads.push(Road {
            name: format!("播放线路{}", run.roads.len() + 1),
            identifiers: names,
            urls,
        });
    }

    Ok(run)
}

/// Parses an API chapter response (nested or delimited format).
pub fn parse_api_chapters(
    config: &ApiChapterConfig,
    raw: &str,
    base_url: &str,
    source: &str,
) -> AnimeResult<ChapterRun> {
    config.validate()?;
    let document = decode_json(raw)?;

    let mut root_variables = Map::new();
    root_variables.insert("source".to_owned(), Value::String(source.to_owned()));

    for (name, path) in &config.variables {
        let expression = path.as_str().unwrap_or_default();
        let json_path = JsonPath::parse(expression)?;
        let value = json_path.read_first(&document).ok_or_else(|| {
            AnimeError::bad_rule(format!(
                "chapter variable {name} matched nothing: {expression}"
            ))
        })?;
        root_variables.insert(name.clone(), value);
    }

    let mut run = ChapterRun::default();
    if config.format == "delimited" {
        parse_delimited(config, &document, &root_variables, base_url, &mut run)?;
    } else {
        parse_nested(config, &document, &root_variables, base_url, &mut run)?;
    }
    Ok(run)
}

fn parse_nested(
    config: &ApiChapterConfig,
    document: &Value,
    root_variables: &Map<String, Value>,
    base_url: &str,
    run: &mut ChapterRun,
) -> AnimeResult<()> {
    let has_roads = !config.roads_path.trim().is_empty();
    let road_nodes = if has_roads {
        JsonPath::parse(&config.roads_path)?.read(document)
    } else {
        vec![document.clone()]
    };

    let episodes_path = JsonPath::parse(&config.episodes_path)?;
    let episode_name_path = JsonPath::parse(&config.episode_name_path)?;
    let episode_url_path = if config.episode_url_path.trim().is_empty() {
        None
    } else {
        Some(JsonPath::parse(&config.episode_url_path)?)
    };
    let road_name_path = if has_roads && !config.road_name_path.trim().is_empty() {
        Some(JsonPath::parse(&config.road_name_path)?)
    } else {
        None
    };

    for (road_index, road_node) in road_nodes.iter().enumerate() {
        let road_name = road_name_path
            .as_ref()
            .and_then(|path| path.read_first(road_node))
            .map(|value| value_to_string(&value).trim().to_owned())
            .unwrap_or_default();

        let mut urls = Vec::new();
        let mut names = Vec::new();

        for (episode_index, episode) in episodes_path.read(road_node).into_iter().enumerate() {
            let episode_name = episode_name_path
                .read_first(&episode)
                .map(|value| value_to_string(&value).trim().to_owned())
                .unwrap_or_default();
            let raw_url = episode_url_path
                .as_ref()
                .and_then(|path| path.read_first(&episode))
                .map(|value| value_to_string(&value).trim().to_owned())
                .unwrap_or_default();

            let page_url = resolve_episode_url(
                config,
                root_variables,
                &raw_url,
                road_index,
                episode_index,
                base_url,
            )?;
            if page_url.is_empty() {
                run.diagnostics.push(format!(
                    "线路 {road_index} 的剧集节点 {episode_index} 缺少 URL，已跳过"
                ));
                continue;
            }

            urls.push(page_url);
            names.push(if episode_name.is_empty() {
                format!("第{}集", episode_index + 1)
            } else {
                episode_name
            });
        }

        if urls.is_empty() {
            run.diagnostics
                .push(format!("线路节点 {road_index} 没有有效剧集，已跳过"));
            continue;
        }

        run.roads.push(Road {
            name: if road_name.is_empty() {
                format!("播放线路{}", run.roads.len() + 1)
            } else {
                road_name
            },
            identifiers: names,
            urls,
        });
    }

    Ok(())
}

fn parse_delimited(
    config: &ApiChapterConfig,
    document: &Value,
    root_variables: &Map<String, Value>,
    base_url: &str,
    run: &mut ChapterRun,
) -> AnimeResult<()> {
    let road_names = JsonPath::parse(&config.road_names_path)?
        .read_first(document)
        .map(|value| value_to_string(&value))
        .unwrap_or_default();
    let episodes = JsonPath::parse(&config.road_episodes_path)?
        .read_first(document)
        .map(|value| value_to_string(&value))
        .unwrap_or_default();

    if episodes.is_empty() {
        return Ok(());
    }

    let road_names: Vec<&str> = road_names.split(&config.road_separator).collect();
    let groups: Vec<&str> = episodes.split(&config.road_separator).collect();

    for (road_index, group) in groups.iter().enumerate() {
        let mut urls = Vec::new();
        let mut names = Vec::new();

        for (episode_index, entry) in group.split(&config.episode_separator).enumerate() {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            let Some((name, url)) = entry.split_once(&config.field_separator) else {
                run.diagnostics.push(format!(
                    "线路 {road_index} 的剧集条目 {episode_index} 缺少字段分隔符，已跳过"
                ));
                continue;
            };

            let page_url = resolve_episode_url(
                config,
                root_variables,
                url.trim(),
                road_index,
                episode_index,
                base_url,
            )?;
            if page_url.is_empty() {
                run.diagnostics.push(format!(
                    "线路 {road_index} 的剧集条目 {episode_index} 缺少 URL，已跳过"
                ));
                continue;
            }

            urls.push(page_url);
            let name = strip_whitespace(name);
            names.push(if name.is_empty() {
                format!("第{}集", episode_index + 1)
            } else {
                name
            });
        }

        if urls.is_empty() {
            run.diagnostics
                .push(format!("线路 {road_index} 没有有效剧集，已跳过"));
            continue;
        }

        let configured = road_names
            .get(road_index)
            .map(|name| name.trim())
            .unwrap_or_default();
        run.roads.push(Road {
            name: if configured.is_empty() {
                format!("播放线路{}", run.roads.len() + 1)
            } else {
                configured.to_owned()
            },
            identifiers: names,
            urls,
        });
    }

    Ok(())
}

fn resolve_episode_url(
    config: &ApiChapterConfig,
    root_variables: &Map<String, Value>,
    raw_url: &str,
    road_index: usize,
    episode_index: usize,
    base_url: &str,
) -> AnimeResult<String> {
    let Some(page) = config.episode_page.as_ref() else {
        return Ok(normalize_episode_url(base_url, raw_url));
    };
    if page.url.trim().is_empty() {
        return Err(AnimeError::bad_rule("episodePage.url cannot be empty"));
    }

    let mut variables = root_variables.clone();
    variables.insert("episodeUrl".to_owned(), Value::String(raw_url.to_owned()));
    variables.insert("roadIndex".to_owned(), Value::from(road_index));
    variables.insert("roadNumber".to_owned(), Value::from(road_index + 1));
    variables.insert("episodeIndex".to_owned(), Value::from(episode_index));
    variables.insert("episodeNumber".to_owned(), Value::from(episode_index + 1));

    let rendered = template::render(page.url.trim(), &variables, true)?;
    let mut parsed = Url::parse(&rendered).map_err(|err| {
        AnimeError::bad_rule(format!("invalid episode page URL: {rendered}"))
            .with_details(err.to_string())
    })?;

    let rendered_query = template::render_map(&page.query, &variables)?;
    if !rendered_query.is_empty() {
        let mut merged: BTreeMap<String, String> = parsed
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        for (key, value) in rendered_query {
            merged.insert(key, value_to_string(&value));
        }
        parsed.query_pairs_mut().clear().extend_pairs(merged);
    }

    Ok(normalize_episode_url(base_url, parsed.as_str()))
}

// ---------------------------------------------------------------------------
// Captcha detection
// ---------------------------------------------------------------------------

/// Kazumi `detectsCaptchaChallenge`: only relevant for rules that opt in.
pub fn detect_captcha(raw: &str, config: &AntiCrawlerConfig) -> bool {
    if !config.enabled {
        return false;
    }

    let detect_value = config.captcha_detect_value.trim();
    if !detect_value.is_empty() {
        return match config.captcha_detect_type {
            2 => raw.contains(detect_value),
            3 => Regex::new(&format!("(?is){detect_value}"))
                .map(|regex| regex.is_match(raw))
                .unwrap_or(false),
            _ => {
                let document = HtmlDocument::parse(raw);
                document
                    .query(document.root(), detect_value)
                    .map(|nodes| !nodes.is_empty())
                    .unwrap_or(false)
            }
        };
    }

    let document = HtmlDocument::parse(raw);
    let root = document.root();
    for selector in [&config.captcha_image, &config.captcha_button] {
        if selector.trim().is_empty() {
            continue;
        }
        if let Ok(nodes) = document.query(root, selector) {
            if !nodes.is_empty() {
                return true;
            }
        }
    }
    false
}

fn captcha_error(rule: &KazumiRule) -> AnimeError {
    AnimeError::captcha_required(format!("rule {} requires captcha verification", rule.name))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn decode_json(raw: &str) -> AnimeResult<Value> {
    serde_json::from_str(raw).map_err(|err| {
        AnimeError::parse("API response is not valid JSON").with_details(err.to_string())
    })
}

fn validate_absolute(url: &str, field: &str) -> AnimeResult<()> {
    let parsed = Url::parse(url).map_err(|err| {
        AnimeError::bad_rule(format!("invalid {field} URL: {url}")).with_details(err.to_string())
    })?;
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(AnimeError::bad_rule(format!("invalid {field} URL: {url}")));
    }
    Ok(())
}

fn strip_whitespace(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_whitespace()).collect()
}

#[cfg(test)]
mod tests {
    use super::super::schema::ApiEpisodePageConfig;
    use super::*;

    fn age_like_rule() -> KazumiRule {
        KazumiRule {
            name: "Demo".to_owned(),
            base_url: "https://www.agedm.io/".to_owned(),
            search_url: "https://www.agedm.io/search?query=@keyword".to_owned(),
            search_list: "//div[@class='item']".to_owned(),
            search_name: "//div[2]/h5/a".to_owned(),
            search_result: "//div[2]/h5/a".to_owned(),
            chapter_roads: "//div[@class='road']".to_owned(),
            chapter_result: "//ul/li/a".to_owned(),
            ..KazumiRule::default()
        }
    }

    const SEARCH_HTML: &str = r#"<html><body>
        <div class="item"><div class="pic"></div>
            <div class="meta"><h5><a href="http://www.agedm.io/detail/1">Alpha</a></h5></div></div>
        <div class="item"><div class="pic"></div>
            <div class="meta"><h5><a href="http://www.agedm.io/detail/2">Beta</a></h5></div></div>
    </body></html>"#;

    const CHAPTER_HTML: &str = r#"<html><body>
        <div class="road"><ul>
            <li><a href="/play/1/1"> 第01集 </a></li>
            <li><a href="/play/1/2">第02集</a></li></ul></div>
        <div class="road"><ul><li><a href="/play/2/1">第01集</a></li></ul></div>
        <div class="road"><ul><li>no link</li></ul></div>
    </body></html>"#;

    #[test]
    fn xpath_search_parses_items_and_normalizes_sources() {
        let run = parse_xpath_search(&age_like_rule(), SEARCH_HTML).unwrap();
        assert_eq!(run.items.len(), 2);
        assert_eq!(run.items[0].name, "Alpha");
        assert_eq!(run.items[0].source, "https://www.agedm.io/detail/1");
        assert!(run.diagnostics.is_empty());
    }

    #[test]
    fn xpath_chapters_build_roads_and_skip_empty_ones() {
        let run = parse_xpath_chapters(&age_like_rule(), CHAPTER_HTML).unwrap();
        assert_eq!(run.roads.len(), 2);
        assert_eq!(run.roads[0].name, "播放线路1");
        assert_eq!(run.roads[0].identifiers, vec!["第01集", "第02集"]);
        assert_eq!(
            run.roads[0].urls,
            vec![
                "https://www.agedm.io/play/1/1",
                "https://www.agedm.io/play/1/2"
            ]
        );
        assert_eq!(run.roads[1].name, "播放线路2");
        assert_eq!(run.diagnostics.len(), 1);
    }

    #[test]
    fn xpath_search_skips_nodes_without_href() {
        let html = r#"<html><body>
            <div class="item"><div></div><div><h5><a href="/detail/1">Alpha</a></h5></div></div>
            <div class="item"><div></div><div><h5><span>NoLink</span></h5></div></div>
        </body></html>"#;
        let run = parse_xpath_search(&age_like_rule(), html).unwrap();
        assert_eq!(run.items.len(), 1);
        assert_eq!(run.diagnostics.len(), 1);
    }

    fn moonci_like_rule() -> KazumiRule {
        let config = ApiSearchConfig {
            request: super::super::schema::ApiRequestConfig {
                method: "GET".to_owned(),
                url: "https://www.moonci.com/index.php/ajax/suggest".to_owned(),
                query: Map::from_iter([
                    ("mid".to_owned(), Value::String("1".to_owned())),
                    ("wd".to_owned(), Value::String("@keyword".to_owned())),
                ]),
                ..super::super::schema::ApiRequestConfig::default()
            },
            list_path: "$.list[*]".to_owned(),
            name_path: "$.name".to_owned(),
            source_path: "$.id".to_owned(),
            source_template: "https://www.moonci.com/anime/@source.html".to_owned(),
            ..ApiSearchConfig::default()
        };
        KazumiRule {
            name: "moonci".to_owned(),
            base_url: "https://www.moonci.com/".to_owned(),
            search_mode: "api".to_owned(),
            search_api_config: Some(config),
            ..KazumiRule::default()
        }
    }

    #[test]
    fn api_search_parses_items_and_applies_the_template() {
        let rule = moonci_like_rule();
        let raw =
            r#"{"code":1,"list":[{"id":272,"name":"芙莉莲"},{"id":"9","name":"其它"}],"msg":"ok"}"#;
        let run = parse_api_search(
            rule.search_api_config.as_ref().unwrap(),
            raw,
            &rule.base_url,
        )
        .unwrap();
        assert_eq!(run.items.len(), 2);
        assert_eq!(run.items[0].name, "芙莉莲");
        assert_eq!(run.items[0].source, "https://www.moonci.com/anime/272.html");
        assert!(run.json);

        let bad = parse_api_search(
            rule.search_api_config.as_ref().unwrap(),
            "not json",
            &rule.base_url,
        );
        assert_eq!(bad.unwrap_err().code, super::super::error::PARSE);
    }

    #[test]
    fn api_chapters_nested_format() {
        let config = ApiChapterConfig::default();
        let raw = r#"{"data":{"roads":[
            {"name":"主线","episodes":[{"name":"第1话","url":"/play/1-1.html"},{"name":"第2话","url":"https://www.moonci.com/play/1-2.html"}]},
            {"name":"备用","episodes":[{"name":"第1话","url":"/play/2-1.html"}]},
            {"name":"空","episodes":[]}
        ]}}"#;
        let run = parse_api_chapters(
            &config,
            raw,
            "https://www.moonci.com/",
            "https://www.moonci.com/anime/272.html",
        )
        .unwrap();
        assert_eq!(run.roads.len(), 2);
        assert_eq!(run.roads[0].name, "主线");
        assert_eq!(
            run.roads[0].urls,
            vec![
                "https://www.moonci.com/play/1-1.html",
                "https://www.moonci.com/play/1-2.html"
            ]
        );
        assert_eq!(run.roads[1].name, "备用");
        assert_eq!(run.diagnostics.len(), 1);
    }

    #[test]
    fn api_chapters_delimited_format_and_episode_page() {
        let config = ApiChapterConfig {
            format: "delimited".to_owned(),
            road_names_path: "$.roads".to_owned(),
            road_episodes_path: "$.eps".to_owned(),
            road_separator: "$$$".to_owned(),
            episode_separator: "#".to_owned(),
            field_separator: "$".to_owned(),
            variables: Map::from_iter([("vid".to_owned(), Value::String("$.vid".to_owned()))]),
            episode_page: Some(ApiEpisodePageConfig {
                url: "https://h.example/play/@vid/@episodeNumber".to_owned(),
                query: Map::from_iter([(
                    "ep".to_owned(),
                    Value::String("@episodeIndex".to_owned()),
                )]),
                extra: Map::new(),
            }),
            ..ApiChapterConfig::default()
        };
        let raw = r#"{"vid":"v9","roads":"线路A$$$线路B","eps":"第1话$/a#第2话$/b$$$第1话$/c"}"#;
        let run = parse_api_chapters(
            &config,
            raw,
            "https://h.example/",
            "https://h.example/anime/1",
        )
        .unwrap();
        assert_eq!(run.roads.len(), 2);
        assert_eq!(run.roads[0].name, "线路A");
        assert_eq!(run.roads[0].identifiers, vec!["第1话", "第2话"]);
        assert_eq!(
            run.roads[0].urls,
            vec![
                "https://h.example/play/v9/1?ep=0",
                "https://h.example/play/v9/2?ep=1"
            ]
        );
        assert_eq!(run.roads[1].name, "线路B");
    }

    #[test]
    fn captcha_detection_honours_the_config() {
        let html = r#"<html><body><div id="captcha"></div></body></html>"#;
        let mut config = AntiCrawlerConfig {
            enabled: false,
            captcha_detect_type: 1,
            captcha_detect_value: "//div[@id='captcha']".to_owned(),
            ..AntiCrawlerConfig::default()
        };
        assert!(!detect_captcha(html, &config));

        config.enabled = true;
        assert!(detect_captcha(html, &config));
        assert!(!detect_captcha("<html><body></body></html>", &config));

        config.captcha_detect_type = 2;
        config.captcha_detect_value = "captcha".to_owned();
        assert!(detect_captcha(html, &config));

        config.captcha_detect_type = 3;
        config.captcha_detect_value = "cap[tx]+cha".to_owned();
        assert!(detect_captcha(html, &config));
    }

    #[test]
    fn post_rules_move_the_query_into_a_body() {
        let mut rule = age_like_rule();
        rule.search_url = "https://h.example/search?wd=@keyword&page=1".to_owned();
        rule.use_post = true;
        let request = prepare_xpath_search(&rule, "芙 莉莲").unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://h.example/search");
        assert_eq!(
            request.body,
            net::RequestBody::Form(vec![
                ("wd".to_owned(), "芙 莉莲".to_owned()),
                ("page".to_owned(), "1".to_owned())
            ])
        );
    }

    #[test]
    fn missing_selectors_are_rule_errors() {
        let mut rule = age_like_rule();
        rule.search_name = "  ".to_owned();
        let error = rule.validate_for_search().unwrap_err();
        assert_eq!(error.code, super::super::error::BAD_RULE);
    }
}
