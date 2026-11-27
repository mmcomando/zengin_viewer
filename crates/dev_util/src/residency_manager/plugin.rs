use bevy::prelude::*;

use super::config::ResidencyConfig;
use super::manager::ResidencyManager;
use super::position::ViewpointPosition;
use super::systems::{ResidencySet, sync_position_changes, tick_residency, update_rough_positions};

/// Adds [`ResidencyManager`], [`ViewpointPosition`] and the three residency
/// systems. The systems are registered in [`ResidencySet`]s but not ordered;
/// see the module docs for the required ordering.
pub struct ResidencyManagerPlugin {
    pub config: ResidencyConfig,
}

impl Plugin for ResidencyManagerPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ResidencyManager::new(self.config.clone()));
        app.init_resource::<ViewpointPosition>();
        app.add_systems(
            Update,
            (
                update_rough_positions.in_set(ResidencySet::UpdatePositions),
                sync_position_changes.in_set(ResidencySet::SyncPositions),
                tick_residency.in_set(ResidencySet::Tick),
            ),
        );
    }
}
