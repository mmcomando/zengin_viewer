//! Room detection: the world-mesh sector an actor stands in.

use std::sync::Arc;

use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::prelude::*;

use crate::{GameNpc, GameScriptReadyMarker, STATIC_OBJECT};

/// Lift of the downward probe above the actor origin, in meters.
const ROOM_PROBE_LIFT: f32 = 1.0;
/// Length of the downward probe, in meters.
const ROOM_PROBE_DISTANCE: f32 = 4.0;

pub struct RoomsPlugin;

impl Plugin for RoomsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            track_npc_room.run_if(resource_exists::<GameScriptReadyMarker>),
        );
    }
}

/// Room of the world-mesh collision surface, parsed from the
/// `S:<ROOM>_<TEXTURE>` material name.
#[derive(Component, Debug, Clone)]
pub struct RoomName(pub Arc<str>);

/// Room the npc currently stands in, `None` outdoors or before the first probe.
#[derive(Component, Debug, Clone, Default)]
pub struct NpcRoom(pub Option<Arc<str>>);

#[allow(clippy::type_complexity)]
fn track_npc_room(
    spatial_query: SpatialQuery,
    room_surfaces: Query<&RoomName>,
    npcs: Query<
        (Entity, &GlobalTransform, Option<&NpcRoom>),
        (
            With<GameNpc>,
            Or<(Changed<GlobalTransform>, Added<GameNpc>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, transform, current) in &npcs {
        let origin = transform.translation() + Vec3::Y * ROOM_PROBE_LIFT;
        let hit = spatial_query.cast_ray_predicate(
            origin,
            Dir3::NEG_Y,
            ROOM_PROBE_DISTANCE,
            false,
            &SpatialQueryFilter::from_mask(STATIC_OBJECT),
            &|entity| room_surfaces.contains(entity),
        );
        let room = hit
            .and_then(|hit| room_surfaces.get(hit.entity).ok())
            .map(|room| Arc::clone(&room.0));
        if current.and_then(|current| current.0.as_deref()) == room.as_deref() {
            continue;
        }
        commands.entity(entity).insert(NpcRoom(room));
    }
}
