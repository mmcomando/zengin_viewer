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
    Tick,
}

/// Refreshes [`RoughPositionXZ`] from the entity's local [`Transform`] and
/// forwards meter-cell changes to the manager.
///
/// Managed entities are expected to be roots; a parented entity would need its
/// global transform instead.
#[allow(clippy::type_complexity)]
pub fn update_and_sync_positions(
    mut query: Query<
        (&StreamingProxy, &Transform, &mut RoughPositionXZ),
        Or<(Changed<Transform>, Added<StreamingProxy>)>,
    >,
    mut manager: ResMut<ResidencyManager>,
) {
    let _perf = perf_debug!();
    for (proxy, transform, mut position) in &mut query {
        let next = RoughPositionXZ::from_world(transform.translation);
        if *position == next {
            continue;
        }
        *position = next;
        manager.set_position(proxy.handle, next);
    }
}

/// Advances the manager by one frame.
pub fn tick_residency(viewpoint: Res<ViewpointPosition>, mut manager: ResMut<ResidencyManager>) {
    let _perf = perf_debug!();
    manager.tick(viewpoint.0);
}
