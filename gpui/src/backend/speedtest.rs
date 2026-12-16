//! Latency and throughput probes for the configured video API sources.

use std::collections::HashMap;
use std::time::Instant;

use log::debug;

use crate::backend::api::{self, HttpRequestOptions};
use crate::cache::{self, SpeedTestResult};
use crate::config;

const PROBE_TIMEOUT_SECS: f64 = 10.0;
/// Results are a shared bucket; the webview stores them per network id.
const NETWORK_ID: &str = "default";
const CUSTOM_SOURCE_NAME: &str = "自定义源";
const UNKNOWN_SOURCE_NAME: &str = "未知";

/// Probes `source_id` (or `custom_url`) and caches the outcome.
pub async fn probe(source_id: String, custom_url: Option<String>) -> SpeedTestResult {
    let cache_key = cache_key(&source_id, custom_url.as_deref());

    if let Some(cached) = cache::speed_get(&cache_key) {
        return cached;
    }

    let Some((api_base_url, source_name)) = resolve(&source_id, custom_url) else {
        return SpeedTestResult {
            source_id,
            source_name: UNKNOWN_SOURCE_NAME.to_owned(),
            latency_ms: 0,
            download_speed_kbps: 0.0,
            status: "error".to_owned(),
            error: Some("Unknown source".to_owned()),
            network_id: NETWORK_ID.to_owned(),
        };
    };

    let result = measure(&source_id, source_name, &api_base_url).await;
    debug!(
        "Probed {source_id} in {} ms ({})",
        result.latency_ms, result.status
    );
    cache::speed_set(&cache_key, result.clone());
    result
}

fn cache_key(source_id: &str, custom_url: Option<&str>) -> String {
    if source_id == "custom" {
        format!("speed_custom_{}", custom_url.unwrap_or_default())
    } else {
        format!("speed_{source_id}")
    }
}

fn resolve(source_id: &str, custom_url: Option<String>) -> Option<(String, String)> {
    if source_id == "custom" {
        return Some((
            custom_url.unwrap_or_default(),
            CUSTOM_SOURCE_NAME.to_owned(),
        ));
    }

    config::source(source_id).map(|source| (source.api_base_url.to_owned(), source.name.to_owned()))
}

async fn measure(source_id: &str, source_name: String, api_base_url: &str) -> SpeedTestResult {
    let probe_url = format!(
        "{}/api.php/provide/vod/?ac=videolist&wd=test",
        api_base_url.trim_end_matches('/')
    );

    let started = Instant::now();
    let outcome = api::http_request(HttpRequestOptions {
        url: probe_url,
        method: Some("GET".to_owned()),
        headers: Some(HashMap::from([
            ("User-Agent".to_owned(), "Mozilla/5.0".to_owned()),
            ("Accept".to_owned(), "application/json".to_owned()),
        ])),
        body: None,
        timeout_secs: Some(PROBE_TIMEOUT_SECS),
        // A probe answers "how fast is this source right now": replaying a
        // cached body would report a latency the source never had.
        cache: false,
    })
    .await;
    let elapsed = started.elapsed();

    let (status, error, download_speed_kbps) = match outcome {
        Ok(response) => {
            let kilobytes = response.body.len() as f64 / 1024.0;
            (
                "success".to_owned(),
                None,
                kilobytes / elapsed.as_secs_f64().max(f64::EPSILON),
            )
        }
        Err(err) => ("error".to_owned(), Some(err.to_string()), 0.0),
    };

    SpeedTestResult {
        source_id: source_id.to_owned(),
        source_name,
        latency_ms: elapsed.as_millis() as u64,
        download_speed_kbps,
        status,
        error,
        network_id: NETWORK_ID.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_sources_use_the_provided_url() {
        let (url, name) = resolve("custom", Some("https://example.com".into())).unwrap();
        assert_eq!(url, "https://example.com");
        assert_eq!(name, CUSTOM_SOURCE_NAME);
    }

    #[test]
    fn known_sources_come_from_the_static_catalogue() {
        let (url, name) = resolve("dyttzy", None).unwrap();
        assert_eq!(url, "http://caiji.dyttzyapi.com");
        assert_eq!(name, "电影天堂资源");
    }

    #[test]
    fn unknown_sources_are_rejected() {
        assert!(resolve("nope", None).is_none());
    }

    #[test]
    fn cache_keys_are_stable() {
        assert_eq!(cache_key("dyttzy", None), "speed_dyttzy");
        assert_eq!(
            cache_key("custom", Some("https://example.com")),
            "speed_custom_https://example.com"
        );
    }
}
