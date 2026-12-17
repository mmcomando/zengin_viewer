//! Small developer-facing utilities shared by the zengin_viewer crates.
//!
//! - [`perf_debug`] opt-in per-function timing and counter logging, gated behind
//!   the `debug_perf` feature and a no-op without it.
//! - [`test_log!`] a stable `TEST_LOG` log target for scenario assertions.
//! - [`warn_once!`] and [`warn_unimplemented!`] log a warning only the first
//!   time the call site runs.
//! - [`amortized_executor`] runs a set of callbacks on a virtual clock under a
//!   per-frame work budget.
//! - [`hash`] a stable 64-bit FNV-1a hash for fixed on-disk contracts.
//! - [`external_messages`] bridges messages produced outside the ECS into the
//!   regular Bevy message buffers.
//! - [`ui_kit`] small Bevy UI pieces shared by the overlay screens.
//! - [`updater`] periodic entity update streams driven by the amortized
//!   executor.
//! - [`residency_manager`] generational handles and tiered round-robin
//!   significance evaluation for entity streaming.
//! - [`important_loading`] pending visual load markers and important-object
//!   counting for the streaming loading indicator.
//! - [`wav_duration`] reads the play time out of a wav byte buffer.
//! - [`time_format`] formats save timestamps, the in-game clock and play time.
//! - [`statistics`] the debug statistics resource, refresh message and plugin.

pub mod amortized_executor;
pub mod external_messages;
pub mod hash;
mod important_loading;
mod logging;
pub mod perf_debug;
mod residency_manager;
pub mod statistics;
pub mod time_format;
pub mod ui_kit;
pub mod updater;
mod wav;

pub use crate::important_loading::{
    ImportantLoadConfig, ImportantLoadedManager, ObjectLoadingMarker, track_important_loading,
};
pub use crate::residency_manager::{
    ResidencyConfig, ResidencyHandle, ResidencyManager, ResidencyManagerPlugin,
    ResidencyRegistration, ResidencyRequest, ResidencySet, ResidencyState, RoughPositionXZ,
    StreamingProxy, TierConfig, ViewpointPosition, tick_residency, update_and_sync_positions,
};
pub use crate::wav::wav_duration;
