use bevy::prelude::*;

use crate::perf_debug;

use super::handle::StreamingProxy;
use super::manager::ResidencyManager;
use super::position::{RoughPositionXZ, ViewpointPosition};

/// Ordering points for the systems registered by
/// [`ResidencyManagerPlugin`](super::ResidencyManagerPlugin).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResidencySet {
    UpdatePositions,
    SyncPositions,
    Tick,
}

/// Refreshes [`RoughPositionXZ`] from [`GlobalTransform`] when the meter cell
/// changes.
pub fn update_rough_positions(mut query: Query<(&GlobalTransform, &mut RoughPositionXZ)>) {
    let _perf = perf_debug!();
    for (transform, mut position) in &mut query {
        let next = RoughPositionXZ::from_world(transform.translation());
        if *position != next {
            *position = next;
        }
    }
}

/// Copies changed rough positions into the manager.
#[allow(clippy::type_complexity)]
pub fn sync_position_changes(
    query: Query<
        (&StreamingProxy, &RoughPositionXZ),
        Or<(Changed<RoughPositionXZ>, Added<StreamingProxy>)>,
    >,
    mut manager: ResMut<ResidencyManager>,
) {
    let _perf = perf_debug!();
    for (proxy, position) in &query {
        manager.set_position(proxy.handle, *position);
    }
}

/// Advances the manager by one frame.
pub fn tick_residency(viewpoint: Res<ViewpointPosition>, mut manager: ResMut<ResidencyManager>) {
    let _perf = perf_debug!();
    manager.tick(viewpoint.0);
}
