//! Static configuration: the catalogue of supported video API sources.
//!
//! The map is built at compile time with a perfect hash function (`phf`), so
//! lookups are a single multiply/shift with no allocation or lazy init.
//!
//! Every entry is verified to answer `ac=videolist&wd=<title>` and to serve a
//! playable HLS stream; see `docs/API_SOURCES.md` for the probe results.

use phf::phf_map;

#[derive(Debug, Clone, Copy)]
pub struct ApiSourceInfo {
    pub api_base_url: &'static str,
    pub name: &'static str,
}

pub static API_SITES: phf::Map<&'static str, ApiSourceInfo> = phf_map! {
    "dyttzy" => ApiSourceInfo { api_base_url: "http://caiji.dyttzyapi.com", name: "电影天堂资源" },
    "ruyi" => ApiSourceInfo { api_base_url: "https://cj.rycjapi.com", name: "如意资源" },
    "bfzy" => ApiSourceInfo { api_base_url: "https://bfzyapi.com", name: "暴风资源" },
    "ffzy" => ApiSourceInfo { api_base_url: "http://ffzy5.tv", name: "非凡影视" },
    "zy360" => ApiSourceInfo { api_base_url: "https://360zy.com", name: "360资源" },
    "mdzy" => ApiSourceInfo { api_base_url: "https://www.mdzyapi.com", name: "魔都资源" },
    "zuid" => ApiSourceInfo { api_base_url: "https://api.zuidapi.com", name: "最大资源" },
    "wujin" => ApiSourceInfo { api_base_url: "https://api.wujinapi.me", name: "无尽资源" },
    "ikun" => ApiSourceInfo { api_base_url: "https://ikunzyapi.com", name: "iKUN资源" },
};

/// Look up a source by its id, e.g. `"dyttzy"`.
pub fn source(source_id: &str) -> Option<&'static ApiSourceInfo> {
    API_SITES.get(source_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_known_sources() {
        assert_eq!(source("dyttzy").unwrap().name, "电影天堂资源");
        assert!(source("does-not-exist").is_none());
    }
}
