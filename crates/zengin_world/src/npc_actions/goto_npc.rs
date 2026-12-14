use bevy::prelude::*;

use crate::GameNpc;
use crate::common::horizontal_offset;
use crate::npc_actions::action::ExecutingActionMarker;
use crate::npc_routines::{NpcWalkMode, queue_root_motion_animation, queue_stand_unless_wounded};
use crate::{AnimationController, AutoAnimSequencer, DesiredAnimation, SetDesiredAnimation};
use dev_util::perf_debug;

/// Walks the npc to another entity, following it while it moves. With `flee`
/// the npc runs away from the target instead and never arrives; the action ends
/// when the target disappears or the action is canceled.
#[derive(Component)]
#[require(ExecutingActionMarker)]
pub struct GoToNpcAction {
    pub target: Entity,
    pub flee: bool,
}

/// Horizontal distance in Bevy meters within which the npc counts as having
/// reached the target.
const ARRIVE_DISTANCE: f32 = 1.0;

pub fn start_goto_npc_action(
    mut commands: Commands,
    targets: Query<&GlobalTransform>,
    mut npcs: Query<(Entity, &GoToNpcAction, &mut AnimationController), Added<GoToNpcAction>>,
) {
    let perf = perf_debug!();
    for (entity, action, mut controller) in &mut npcs {
        perf.increment_tag("actions", 1);
        if targets.get(action.target).is_err() {
            warn!(
                "npc entity({entity}) goto npc target({}) is gone, dropping action",
                action.target
            );
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        }
        controller.set_root_motion(true);
    }
}

#[allow(clippy::type_complexity)]
pub fn run_goto_npc_action(
    mut commands: Commands,
    targets: Query<&GlobalTransform>,
    mut desired: MessageWriter<SetDesiredAnimation>,
    mut npcs: Query<(
        Entity,
        &GameNpc,
        &GoToNpcAction,
        &Transform,
        &mut AnimationController,
        Option<&NpcWalkMode>,
    )>,
) {
    let perf = perf_debug!();
    for (entity, npc, action, transform, mut controller, walk_mode) in &mut npcs {
        perf.increment_tag("actions", 1);
        let Ok(target_tr) = targets.get(action.target) else {
            warn!(
                "npc({}) goto npc target({}) is gone, dropping action",
                npc.instance_id(),
                action.target
            );
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        };
        let horizontal = horizontal_offset(transform.translation, target_tr.translation());
        if !action.flee && horizontal.length() <= ARRIVE_DISTANCE {
            debug!(
                "npc({}) reached goto npc target({})",
                npc.instance_id(),
                action.target
            );
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        }
        let direction = movement_direction(horizontal, action.flee);
        let animation = match walk_mode.map_or(0, |mode| mode.0) {
            1 => DesiredAnimation::Walk,
            2 => DesiredAnimation::Sneak,
            _ => DesiredAnimation::Run,
        };
        queue_root_motion_animation(&mut desired, entity, &mut controller, animation, direction);
    }
}

/// Unit direction to move the npc, away from `horizontal` when fleeing. `None`
/// when the npc is already on the target.
fn movement_direction(horizontal: Vec3, flee: bool) -> Option<Vec3> {
    let direction = horizontal.normalize_or_zero();
    let direction = if flee { -direction } else { direction };
    (direction.length_squared() > 0.0).then_some(direction)
}

pub fn end_goto_npc_action(
    mut removed: RemovedComponents<GoToNpcAction>,
    mut npcs: Query<(&mut AutoAnimSequencer, &mut AnimationController)>,
) {
    let perf = perf_debug!();
    for entity in removed.read() {
        perf.increment_tag("actions", 1);
        let Ok((mut sequencer, mut controller)) = npcs.get_mut(entity) else {
            continue;
        };
        controller.set_root_motion(false);
        queue_stand_unless_wounded(&mut sequencer, &controller);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goto_points_towards_the_target() {
        let direction = movement_direction(Vec3::new(0.0, 0.0, 3.0), false).expect("direction");

        assert!(direction.z > 0.0, "must walk towards +z, got {direction:?}");
    }

    #[test]
    fn flee_points_away_from_the_target() {
        let direction = movement_direction(Vec3::new(0.0, 0.0, 3.0), true).expect("direction");

        assert!(
            direction.z < 0.0,
            "must flee away from +z, got {direction:?}"
        );
        assert!((direction.length() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn flee_direction_is_none_on_the_target() {
        assert_eq!(movement_direction(Vec3::ZERO, true), None);
    }
}
