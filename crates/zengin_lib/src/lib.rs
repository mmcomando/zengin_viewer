//! Compatibility façade re-exporting the world crate.
//!
//! The world modules live in `zengin_world`; the viewer still imports through
//! `zengin_lib` until P7.3 rewires it to the world crate and the app crate.

pub use zengin_world::*;
