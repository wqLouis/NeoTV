//! Self-contained feature mods.
//!
//! A mod owns its schema, its storage under `app_data_dir()/mods/<mod>/` and its
//! command surface. Nothing outside the mod knows about it: `lib.rs` only adds
//! `mod mods;` and the mod's `handler_commands!()` list to the invoke handler.
//!
//! Every mod is `pub` so integration tests and the `examples/` harnesses can
//! drive the same code the commands drive.

pub mod anime;
