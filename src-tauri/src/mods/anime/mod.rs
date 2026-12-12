//! Kazumi-compatible anime rule engine.
//!
//! Self-contained: schema ([`schema`]), storage ([`store`]), HTTP ([`net`]),
//! HTML→XPath ([`html`]), JSONPath ([`jsonpath`]), templates ([`template`]),
//! rule execution ([`engine`]), repositories ([`repo`]), static playback
//! resolution ([`media`]), the webview sniffer ([`probe`]) and the IPC surface
//! ([`commands`]).
//!
//! State lives in `app_data_dir()/mods/anime/`: `rules.json` and `settings.json`.

pub mod commands;
pub mod engine;
pub mod error;
pub mod html;
pub mod jsonpath;
pub mod media;
pub mod net;
pub mod probe;
pub mod repo;
pub mod schema;
pub mod store;
pub mod template;
pub mod urls;

pub(crate) use commands::handler_commands;

/// Unix seconds, the timestamp unit used by the rule store.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
