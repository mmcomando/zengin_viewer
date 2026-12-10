use bevy::prelude::*;

use crate::NpcCorpseMarker;
use crate::NpcUnconsciousMarker;
use crate::common::face_direction_quat;
use crate::gameplay::character::NpcPhysicsMarker;
use crate::waypoint_graph::WaypointGraph;
use crate::{AnimationController, AutoAnimSequencer, DesiredAnimation, SetDesiredAnimation};
use dev_util::perf_debug;

use super::NPC_BODY_Y_OFFSET;
use super::animation::{queue_root_motion_animation, queue_stand_animation};

/// Walk mode requested by the script (`AI_SetWalkMode`), mirrored from the
/// script runtime state by the bridge. `0` run, `1` walk, `2` sneak.
#[derive(Component, Clone, Copy, Default)]
pub struct NpcWalkMode(pub i32);

/// Distance to the next path node under which the npc advances along the path.
const PATH_NODE_REACHED_DISTANCE: f32 = 0.5;

/// Remaining waypoint node indices an npc walks through (`AI_GoToWP`).
#[derive(Component, Default)]
pub struct NpcPath {
    /// Point walked to before the first graph node. The nearest waypoint is
    /// skipped in favor of the closest point on the first edge, so an npc that
    /// already stands near the route does not detour to the waypoint.
    entry: Option<Vec3>,
    nodes: Vec<usize>,
    /// World position walked to after the last graph node, used for targets that
    /// are not part of the way net (spots).
    target: Option<Vec3>,
}

impl NpcPath {
    pub fn with_entry(entry: Option<Vec3>, nodes: Vec<usize>) -> Self {
        Self {
            entry,
            nodes,
            target: None,
        }
    }

    pub fn with_target(entry: Option<Vec3>, nodes: Vec<usize>, target: Vec3) -> Self {
        Self {
            entry,
            nodes,
            target: Some(target),
        }
    }
}

/// Moves npcs along their [`NpcPath`]. The npc is moved by the root motion of
/// the run animation through the [`AutoAnimSequencer`]. The npc faces the next
/// node, keeps its height from the path nodes and restores the standing idle on
/// arrival. The body offset matches npc placement, otherwise they would float
/// above the ground while moving.
#[allow(clippy::type_complexity)]
pub fn move_along_path(
    graph: Res<WaypointGraph>,
    mut commands: Commands,
    mut desired: MessageWriter<SetDesiredAnimation>,
    mut npcs: Query<
        (
            Entity,
            &mut Transform,
            &mut NpcPath,
            &mut AutoAnimSequencer,
            &mut AnimationController,
            Option<&NpcWalkMode>,
            Option<&NpcPhysicsMarker>,
        ),
        (Without<NpcCorpseMarker>, Without<NpcUnconsciousMarker>),
    >,
) {
    let perf = perf_debug!();
    for (entity, mut transform, mut path, mut sequencer, mut controller, walk_mode, physics) in
        &mut npcs
    {
        perf.increment_tag("npcs", 1);
        let Some(direction) =
            direction_to_next_node(&mut transform, &mut path, &graph, physics.is_none())
        else {
            perf.increment_tag("finished", 1);
            // The path is done, restore the standing idle
            commands.entity(entity).remove::<NpcPath>();
            controller.set_root_motion(false);
            queue_stand_animation(&mut sequencer);
            continue;
        };
        transform.rotation = face_direction_quat(direction);
        let animation = match walk_mode.map_or(0, |mode| mode.0) {
            1 => DesiredAnimation::Walk,
            2 => DesiredAnimation::Sneak,
            _ => DesiredAnimation::Run,
        };
        queue_root_motion_animation(&mut desired, entity, &mut controller, animation, None);
    }
}

/// Removes already reached nodes from the front of the path and returns the
/// direction to the next one, `None` once the path is complete. Without a
/// physics body the npc height is taken from the current path node, root motion
/// only moves it horizontally. A physics npc follows the terrain instead, so its
/// height is left to gravity and ground detection.
fn direction_to_next_node(
    transform: &mut Transform,
    path: &mut NpcPath,
    graph: &WaypointGraph,
    snap_height: bool,
) -> Option<Vec3> {
    if let Some(direction) = approach_point(transform, &mut path.entry, snap_height) {
        return Some(direction);
    }
    while let Some(node) = path.nodes.first().copied() {
        let target = graph.nodes[node].position + Vec3::Y * NPC_BODY_Y_OFFSET;
        if snap_height {
            transform.translation.y = target.y;
        }
        let to_target = target - transform.translation;
        let horizontal = Vec3::new(to_target.x, 0.0, to_target.z);
        let distance = horizontal.length();
        if distance <= PATH_NODE_REACHED_DISTANCE {
            path.nodes.remove(0);
            continue;
        }
        return Some(horizontal / distance);
    }
    approach_point(transform, &mut path.target, snap_height)
}

/// Horizontal direction toward `point`, clearing it once the npc is within
/// [`PATH_NODE_REACHED_DISTANCE`]. `None` when the point is absent or already
/// reached.
fn approach_point(
    transform: &mut Transform,
    point: &mut Option<Vec3>,
    snap_height: bool,
) -> Option<Vec3> {
    let target = (*point)?;
    if snap_height {
        transform.translation.y = target.y;
    }
    let to_target = target - transform.translation;
    let horizontal = Vec3::new(to_target.x, 0.0, to_target.z);
    let distance = horizontal.length();
    if distance <= PATH_NODE_REACHED_DISTANCE {
        *point = None;
        return None;
    }
    Some(horizontal / distance)
}
