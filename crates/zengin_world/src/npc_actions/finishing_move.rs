//! `AI_FinishingMove`: kill a knocked-out npc with the finish animation.

use bevy::prelude::*;

use crate::common::{choose_animation_scheme, get_animation_path};
use crate::gameplay::objects::NpcModel;
use crate::npc_actions::action::ExecutingActionMarker;
use crate::npc_routines::{
    AnimationFiles, NpcEquippedWeapon, NpcOverlay, has_animation, queue_stand_unless_wounded,
};
use crate::resources::CachedAssetHandles;
use crate::sim_port::{SimPort, SimRequest};
use crate::{
    AnimationController, AnimationData, AnimationEnds, AutoAnimSequencer, GameNpc, NpcHitReaction,
};
use dev_util::perf_debug;
use zengin_protocol::WeaponClass;

/// Horizontal range within which a finishing move can reach its target. The
/// engine walks to `attackFinishDistance` first; the scripted finishing move is
/// only issued from melee range, so the viewer completes without the walk.
pub(crate) const FINISH_RANGE: f32 = 2.5;

const FINISH_ANIMATIONS_2H: &[&str] = &["T_2HSFINISH", "T_1HSFINISH"];
const FINISH_ANIMATIONS_1H: &[&str] = &["T_1HSFINISH"];

/// Kills the knocked-out target with the finish animation.
#[derive(Component)]
#[require(ExecutingActionMarker)]
pub struct FinishingMoveAction {
    target: Entity,
    /// Resolved finish animation, compared against the animation end.
    animation: Option<Handle<AnimationData>>,
}

impl FinishingMoveAction {
    pub fn new(target: Entity) -> Self {
        Self {
            target,
            animation: None,
        }
    }
}

#[allow(clippy::type_complexity, clippy::cognitive_complexity)]
pub fn start_finishing_move_action(
    mut commands: Commands,
    files: Res<AnimationFiles>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    port: Res<SimPort>,
    mut npcs: Query<
        (
            Entity,
            &mut FinishingMoveAction,
            &GameNpc,
            &NpcModel,
            Option<&NpcOverlay>,
            Option<&NpcEquippedWeapon>,
            &GlobalTransform,
            &mut AnimationController,
        ),
        Added<FinishingMoveAction>,
    >,
    targets: Query<(&GameNpc, &GlobalTransform), Without<FinishingMoveAction>>,
) {
    let _perf = perf_debug!();
    for (entity, mut action, npc, model, overlay, equipped, transform, mut controller) in &mut npcs
    {
        let Ok((target_npc, target_transform)) = targets.get(action.target) else {
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        };
        let distance = (target_transform.translation() - transform.translation())
            .with_y(0.0)
            .length();
        if distance > FINISH_RANGE {
            info!(
                "npc({}) finishing move on npc({}) skipped: too far ({distance:.2}m)",
                npc.instance_id(),
                target_npc.instance_id()
            );
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        }
        let Some(scheme) = model.animation_scheme.as_deref() else {
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        };
        let two_handed =
            equipped.and_then(NpcEquippedWeapon::melee_class) == Some(WeaponClass::TwoHanded);
        let candidates = if two_handed {
            FINISH_ANIMATIONS_2H
        } else {
            FINISH_ANIMATIONS_1H
        };
        let Some(animation) = candidates
            .iter()
            .copied()
            .find(|animation| has_animation(model, overlay, &files, animation))
        else {
            info!(
                "npc({}) scheme({scheme}) has no finish animation, finishing move skipped",
                npc.instance_id()
            );
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        };
        let overlay = overlay.and_then(|overlay| overlay.0.as_deref());
        let scheme = choose_animation_scheme(scheme, overlay, animation, &files.0);
        let path = get_animation_path(scheme, animation);
        let handle = handles.get_animation_handle(&asset_server, &path);
        info!(
            "npc({}) finishing npc({}) with {scheme}-{animation}",
            npc.instance_id(),
            target_npc.instance_id()
        );
        controller.set_root_motion(false);
        controller.queue_next(handle.clone(), true);
        action.animation = Some(handle);
        port.send(SimRequest::FinishKnockout {
            target: target_npc.instance_id(),
            killer: Some(npc.instance_id()),
        });
    }
}

pub fn advance_finishing_move_action(
    mut commands: Commands,
    mut ends: MessageReader<AnimationEnds>,
    npcs: Query<(Entity, &FinishingMoveAction)>,
) {
    let _perf = perf_debug!();
    for end in ends.read() {
        let Ok((entity, action)) = npcs.get(end.who) else {
            continue;
        };
        if action.animation.as_ref() != Some(&end.what_animation) {
            continue;
        }
        // The end message is the finisher's own completion. The controller may
        // have switched to the queued next animation already (the sequencer
        // queues the held attack idle at the same end), so comparing the
        // current animation here would leave the action marker behind forever
        // and lock the player's input.
        commands.entity(entity).remove::<ExecutingActionMarker>();
    }
}

pub fn end_finishing_move_action(
    mut removed: RemovedComponents<FinishingMoveAction>,
    mut npcs: Query<(
        &mut AutoAnimSequencer,
        &mut AnimationController,
        Option<&NpcHitReaction>,
    )>,
) {
    let _perf = perf_debug!();
    for entity in removed.read() {
        let Ok((mut sequencer, mut controller, reaction)) = npcs.get_mut(entity) else {
            continue;
        };
        controller.set_root_motion(false);
        // A hit canceled the finisher: the reaction owns the animation and
        // resumes the standing idle when it ends.
        if reaction.is_some_and(|reaction| reaction.is_playing(&controller)) {
            continue;
        }
        queue_stand_unless_wounded(&mut sequencer, &controller);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::AnimationSample;
    use bevy::ecs::system::RunSystemOnce;

    fn animation(assets: &mut Assets<AnimationData>) -> Handle<AnimationData> {
        assets.add(AnimationData::new(
            vec![AnimationSample::default(); 4],
            vec![0],
            2,
            25.0,
        ))
    }

    /// The end message is the finisher's own completion even when the
    /// controller already switched to the animation queued at the same end.
    #[test]
    fn finisher_completes_after_the_controller_switched() {
        let mut world = World::new();
        let mut assets = Assets::<AnimationData>::default();
        let finisher = animation(&mut assets);
        let queued_next = animation(&mut assets);
        world.insert_resource(assets);
        world.init_resource::<Messages<AnimationEnds>>();

        let entity = world
            .spawn((
                FinishingMoveAction {
                    target: Entity::PLACEHOLDER,
                    animation: Some(finisher.clone()),
                },
                ExecutingActionMarker,
                AnimationController::new(queued_next),
            ))
            .id();
        world
            .resource_mut::<Messages<AnimationEnds>>()
            .write(AnimationEnds {
                who: entity,
                what_animation: finisher,
            });

        world
            .run_system_once(advance_finishing_move_action)
            .expect("advance system runs");

        assert!(
            world.get::<ExecutingActionMarker>(entity).is_none(),
            "the finisher action has to end"
        );
    }
}
