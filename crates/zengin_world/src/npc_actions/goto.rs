use avian3d::prelude::SpatialQuery;
use bevy::prelude::*;

use crate::npc_actions::action::ExecutingActionMarker;
use crate::npc_routines::{NPC_BODY_Y_OFFSET, NpcPath, WayPoints, queue_stand_unless_wounded};
use crate::waypoint_graph::{WaypointGraph, WaypointNodeIndex, nearest_waypoint_node};
use crate::{AnimationController, AutoAnimSequencer};
use dev_util::perf_debug;
use zengin_protocol::StringCanon;

/// Walks the npc to a named waypoint.
#[derive(Component)]
#[require(ExecutingActionMarker)]
pub struct GoToWaypointAction {
    pub waypoint: StringCanon,
}

/// Distance in Bevy meters within which an npc counts as standing on the target
/// waypoint and only has to align.
const ARRIVE_DISTANCE: f32 = 0.5;

#[allow(clippy::too_many_arguments)]
pub fn start_goto_action(
    mut commands: Commands,
    way_points: Res<WayPoints>,
    graph: Res<WaypointGraph>,
    spatial_query: SpatialQuery,
    waypoint_nodes: Query<&WaypointNodeIndex>,
    mut npcs: Query<(Entity, &GoToWaypointAction, &mut Transform), Added<GoToWaypointAction>>,
) {
    let perf = perf_debug!();
    for (entity, action, mut transform) in &mut npcs {
        perf.increment_tag("actions", 1);
        // A canceled goto may still carry the previous path.
        commands.entity(entity).remove::<NpcPath>();
        start_goto(
            entity,
            &action.waypoint,
            &mut transform,
            &mut commands,
            &way_points,
            &graph,
            &spatial_query,
            &waypoint_nodes,
        );
    }
}

pub fn run_goto_action(
    mut commands: Commands,
    way_points: Res<WayPoints>,
    mut npcs: Query<(
        Entity,
        &GoToWaypointAction,
        &mut Transform,
        Option<&NpcPath>,
    )>,
) {
    let perf = perf_debug!();
    for (entity, action, mut transform, path) in &mut npcs {
        perf.increment_tag("actions", 1);
        if path.is_some() {
            continue;
        }
        // `move_along_path` removed the path, so the npc arrived.
        if let Some(waypoint_tr) = way_points.points.get(action.waypoint.as_str()) {
            transform.rotation = waypoint_tr.rotation;
        }
        commands.entity(entity).remove::<ExecutingActionMarker>();
    }
}

#[allow(clippy::type_complexity)]
pub fn end_goto_action(
    mut commands: Commands,
    mut removed: RemovedComponents<GoToWaypointAction>,
    mut npcs: Query<(
        Option<&NpcPath>,
        &mut AutoAnimSequencer,
        &mut AnimationController,
    )>,
) {
    let perf = perf_debug!();
    for entity in removed.read() {
        perf.increment_tag("actions", 1);
        let Ok((path, mut sequencer, mut controller)) = npcs.get_mut(entity) else {
            continue;
        };
        // A path means `move_along_path` did not finish, the action was canceled.
        if path.is_none() {
            continue;
        }
        commands.entity(entity).remove::<NpcPath>();
        controller.set_root_motion(false);
        queue_stand_unless_wounded(&mut sequencer, &controller);
    }
}

#[allow(clippy::too_many_arguments, clippy::cognitive_complexity)]
fn start_goto(
    entity: Entity,
    waypoint: &StringCanon,
    transform: &mut Transform,
    commands: &mut Commands,
    way_points: &WayPoints,
    graph: &WaypointGraph,
    spatial_query: &SpatialQuery,
    waypoint_nodes: &Query<&WaypointNodeIndex>,
) {
    let Some(waypoint_tr) = way_points.points.get(waypoint.as_str()) else {
        warn!("npc({entity}) action goto({waypoint}), waypoint not found");
        commands.entity(entity).remove::<ExecutingActionMarker>();
        return;
    };

    let target_position = waypoint_tr.translation + Vec3::Y * NPC_BODY_Y_OFFSET;
    if transform.translation.distance(target_position) <= ARRIVE_DISTANCE {
        transform.rotation = waypoint_tr.rotation;
        commands.entity(entity).remove::<ExecutingActionMarker>();
        return;
    }

    let path = nearest_waypoint_node(spatial_query, waypoint_nodes, graph, transform.translation)
        .and_then(|start| {
            let target = graph.node_by_name(waypoint.as_str())?;
            graph.shortest_path(start, target)
        });
    let Some(mut path) = path else {
        // A spot (freepoint) is not part of the way net: walk to the nearest
        // node and cover the short remaining distance directly.
        start_goto_spot(
            entity,
            transform,
            commands,
            graph,
            spatial_query,
            waypoint_nodes,
            target_position,
            waypoint,
        );
        return;
    };

    let entry = entry_point(&mut path, graph, transform.translation);
    commands
        .entity(entity)
        .insert(NpcPath::with_entry(entry, path));
}

#[allow(clippy::too_many_arguments)]
fn start_goto_spot(
    entity: Entity,
    transform: &Transform,
    commands: &mut Commands,
    graph: &WaypointGraph,
    spatial_query: &SpatialQuery,
    waypoint_nodes: &Query<&WaypointNodeIndex>,
    target_position: Vec3,
    waypoint: &StringCanon,
) {
    let path = nearest_waypoint_node(spatial_query, waypoint_nodes, graph, transform.translation)
        .and_then(|start| graph.shortest_path(start, graph.nearest_node(target_position)?));
    let Some(mut path) = path else {
        warn!("npc({entity}) action goto spot({waypoint}), no path");
        commands.entity(entity).remove::<ExecutingActionMarker>();
        return;
    };
    let entry = entry_point(&mut path, graph, transform.translation);
    commands
        .entity(entity)
        .insert(NpcPath::with_target(entry, path, target_position));
}

/// Removes the first path node and returns the point the npc should head for
/// instead: the closest point on the first edge, i.e. between that node and the
/// next one. Starting from the edge instead of the node avoids walking back to a
/// waypoint the npc already passed. `None` when the path has no edge to cut.
fn entry_point(path: &mut Vec<usize>, graph: &WaypointGraph, from: Vec3) -> Option<Vec3> {
    if path.len() < 2 {
        return None;
    }
    let first = path.remove(0);
    let second = path[0];
    let first_pos = graph.nodes[first].position;
    let second_pos = graph.nodes[second].position;
    Some(closest_point_on_segment(from, first_pos, second_pos) + Vec3::Y * NPC_BODY_Y_OFFSET)
}

/// Point on the horizontal segment `start`-`end` closest to `point`. The height
/// is interpolated along the segment.
fn closest_point_on_segment(point: Vec3, start: Vec3, end: Vec3) -> Vec3 {
    let segment = end - start;
    let flat = Vec3::new(segment.x, 0.0, segment.z);
    let length_squared = flat.length_squared();
    if length_squared <= f32::EPSILON {
        return start;
    }
    let along = ((point - start).dot(flat) / length_squared).clamp(0.0, 1.0);
    start + segment * along
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waypoint_graph::WaypointNode;
    use std::collections::HashMap;

    fn graph() -> WaypointGraph {
        WaypointGraph {
            nodes: vec![
                WaypointNode {
                    position: Vec3::ZERO,
                    free: false,
                },
                WaypointNode {
                    position: Vec3::new(0.0, 0.0, 10.0),
                    free: false,
                },
            ],
            name_to_index: HashMap::new(),
            adjacency: vec![vec![(1, 10.0)], vec![(0, 10.0)]],
        }
    }

    #[test]
    fn entry_point_skips_the_first_node_for_the_closest_edge_point() {
        let mut path = vec![0, 1];

        let entry = entry_point(&mut path, &graph(), Vec3::new(3.0, 0.0, 5.0)).expect("entry");

        assert_eq!(path, vec![1]);
        assert!(entry.x.abs() < f32::EPSILON);
        assert!((entry.z - 5.0).abs() < f32::EPSILON);
    }

    #[test]
    fn entry_point_keeps_a_single_node_path() {
        let mut path = vec![0];

        assert_eq!(entry_point(&mut path, &graph(), Vec3::ZERO), None);
        assert_eq!(path, vec![0]);
    }

    #[test]
    fn closest_point_clamps_to_the_segment_ends() {
        let start = Vec3::ZERO;
        let end = Vec3::new(0.0, 0.0, 10.0);

        assert_eq!(
            closest_point_on_segment(Vec3::new(0.0, 0.0, -5.0), start, end),
            start
        );
        assert_eq!(
            closest_point_on_segment(Vec3::new(0.0, 0.0, 15.0), start, end),
            end
        );
    }
}
