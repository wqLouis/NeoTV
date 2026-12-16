//! URL normalisation for rule output.
//!
//! Port of Kazumi `lib/utils/episode_url.dart` (`normalizeEpisodeUrl`):
//!
//! * blank input stays blank; unresolvable input is returned trimmed;
//! * an absolute `http(s)` URL on the base host/port adopts the base scheme
//!   (rules run on `https`, pages hard-code `http` links);
//! * empty query and fragment are dropped, the path is kept as-is;
//! * idempotent.

use url::Url;

fn parse_absolute(raw: &str) -> Option<Url> {
    let parsed = Url::parse(raw).ok()?;
    if parsed.host_str().is_none_or(str::is_empty) {
        return None;
    }
    Some(parsed)
}

fn is_http(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// Resolves `raw` against `base_url` into the absolute URL the mod stores.
pub fn normalize_episode_url(base_url: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let base = parse_absolute(base_url.trim());
    let resolved = match parse_absolute(trimmed) {
        Some(absolute) => Some(absolute),
        None => base.as_ref().and_then(|base| base.join(trimmed).ok()),
    };

    let Some(mut resolved) = resolved else {
        return trimmed.to_owned();
    };
    if resolved.host_str().is_none_or(str::is_empty) {
        return trimmed.to_owned();
    }

    if let Some(base) = &base {
        if is_http(base)
            && is_http(&resolved)
            && resolved.scheme() != base.scheme()
            && resolved.host_str() == base.host_str()
            && resolved.port() == base.port()
        {
            // `set_scheme` only fails across incompatible scheme families; the
            // http↔https pair above is always allowed.
            let _ = resolved.set_scheme(base.scheme());
        }
    }

    if resolved.query() == Some("") {
        resolved.set_query(None);
    }
    if resolved.fragment() == Some("") {
        resolved.set_fragment(None);
    }

    resolved.to_string()
}

/// Identity key that ignores trailing slashes (Kazumi `episodeUrlKey`).
pub fn episode_url_key(url: &str) -> String {
    let path_end = url.find(['?', '#']).unwrap_or(url.len());
    let mut end = path_end;
    let bytes = url.as_bytes();
    while end > 0 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    format!("{}{}", &url[..end], &url[path_end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_hrefs_against_the_rule_base_url() {
        assert_eq!(
            normalize_episode_url("https://www.7sefun.top/", "/voddetail/26976.html"),
            "https://www.7sefun.top/voddetail/26976.html"
        );
        assert_eq!(
            normalize_episode_url("https://h.example/dir/page.html", "ep2.html"),
            "https://h.example/dir/ep2.html"
        );
        assert_eq!(
            normalize_episode_url("https://h.example/", "//cdn.example/a.m3u8"),
            "https://cdn.example/a.m3u8"
        );
    }

    #[test]
    fn fixes_the_scheme_of_absolute_links_on_the_same_host() {
        assert_eq!(
            normalize_episode_url(
                "https://www.agedm.io/",
                "http://www.agedm.io/detail/20260029"
            ),
            "https://www.agedm.io/detail/20260029"
        );
        // different host: keep it untouched
        assert_eq!(
            normalize_episode_url("https://www.agedm.io/", "http://mirror.example/detail/1"),
            "http://mirror.example/detail/1"
        );
    }

    #[test]
    fn drops_empty_query_and_fragment() {
        assert_eq!(
            normalize_episode_url("https://h.example/", "https://h.example/a?#"),
            "https://h.example/a"
        );
        assert_eq!(
            normalize_episode_url("https://h.example/", "/a?x=1#frag"),
            "https://h.example/a?x=1#frag"
        );
    }

    #[test]
    fn degrades_gracefully() {
        assert_eq!(normalize_episode_url("https://h.example/", "   "), "");
        assert_eq!(normalize_episode_url("", "not a url"), "not a url");
        assert_eq!(normalize_episode_url("", "/play/1"), "/play/1");
    }

    #[test]
    fn is_idempotent_and_keyed() {
        let once = normalize_episode_url("https://h.example/", "http://h.example/play/1");
        assert_eq!(normalize_episode_url("https://h.example/", &once), once);
        assert_eq!(
            episode_url_key("https://h.example/play/1/"),
            "https://h.example/play/1"
        );
        assert_eq!(
            episode_url_key("https://h.example/play/1/?a=1"),
            "https://h.example/play/1?a=1"
        );
    }
}
