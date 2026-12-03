//! Compatibility façade re-exporting the world and app crates.
//!
//! The world modules live in `zengin_world` and the wiring in `zengin_app`; the
//! viewer still imports through `zengin_lib` until P7.3 rewires it.

pub use zengin_app::{ScriptSymbolName, ZenginPlugin};
pub use zengin_world::*;
