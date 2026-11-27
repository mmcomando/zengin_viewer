//! Entity residency: one generational handle per managed object, a rough
//! meter-cell position, and tiered round-robin significance evaluation.
//!
//! The manager owns no payload. A caller that needs to recreate an entity keeps
//! its data in a map keyed by its own stable id and uses [`StreamingProxy`] to
//! connect the ECS entity to the handle. The bounding radius defaults to one
//! meter; [`ResidencyManager::set_radius`] rejects non-positive and non-finite
//! values.
//!
//! The three generic systems are registered by [`ResidencyManagerPlugin`] but
//! not ordered; the caller must order [`ResidencySet::UpdatePositions`],
//! [`ResidencySet::SyncPositions`] and [`ResidencySet::Tick`]:
//!
//! ```text
//! app.configure_sets(Update, (
//!     ResidencySet::UpdatePositions,
//!     ResidencySet::SyncPositions,
//!     ResidencySet::Tick,
//! ).chain());
//! ```
//!
//! [`ResidencyConfig`] has no defaults. Its tier list must not be empty, must
//! be ordered by ascending `max_significance`, and every `period_frames` must
//! be at least one.

mod config;
mod handle;
mod manager;
mod plugin;
mod position;
mod state;
mod systems;

pub use config::{ResidencyConfig, TierConfig};
pub use handle::{ResidencyHandle, StreamingProxy};
pub use manager::ResidencyManager;
pub use plugin::ResidencyManagerPlugin;
pub use position::{RoughPositionXZ, ViewpointPosition};
pub use state::{ResidencyRequest, ResidencyState};
pub use systems::{ResidencySet, sync_position_changes, tick_residency, update_rough_positions};
