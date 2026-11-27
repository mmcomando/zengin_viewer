use bevy::prelude::*;

use super::config::ResidencyConfig;
use super::manager::ResidencyManager;
use super::position::ViewpointPosition;
use super::systems::{ResidencySet, tick_residency, update_and_sync_positions};

/// Adds [`ResidencyManager`], [`ViewpointPosition`] and the two residency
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
                update_and_sync_positions.in_set(ResidencySet::UpdatePositions),
                tick_residency.in_set(ResidencySet::Tick),
            ),
        );
    }
}
