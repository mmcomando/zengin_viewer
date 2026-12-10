//! `AI_Dodge`: one backward step, a single jump-back animation played once.

use bevy::prelude::*;

use crate::common::{choose_animation_scheme, get_animation_path};
use crate::gameplay::objects::NpcModel;
use crate::move_back_candidates;
use crate::npc_actions::action::ExecutingActionMarker;
use crate::npc_routines::{
    AnimationFiles, NpcEquippedWeapon, NpcOverlay, NpcWalkMode, NpcWeaponMode, has_animation,
    queue_stand_unless_wounded,
};
use crate::resources::CachedAssetHandles;
use crate::{AnimationController, AnimationData, AnimationEnds, AutoAnimSequencer};
use dev_util::perf_debug;
use zengin_protocol::{WeaponClass, WeaponMode};

/// Takes one step backwards.
#[derive(Component, Default)]
#[require(ExecutingActionMarker)]
pub struct DodgeAction {
    /// Resolved jump-back animation, compared against the animation end.
    animation: Option<Handle<AnimationData>>,
}

#[allow(clippy::type_complexity)]
pub fn start_dodge_action(
    mut commands: Commands,
    files: Res<AnimationFiles>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    mut npcs: Query<
        (
            Entity,
            &mut DodgeAction,
            &NpcModel,
            Option<&NpcOverlay>,
            Option<&NpcWeaponMode>,
            Option<&NpcEquippedWeapon>,
            Option<&NpcWalkMode>,
            &mut AnimationController,
        ),
        Added<DodgeAction>,
    >,
) {
    let _perf = perf_debug!();
    for (entity, mut action, model, overlay, weapon_mode, equipped, walk_mode, mut controller) in
        &mut npcs
    {
        let Some(scheme) = model.animation_scheme.as_deref() else {
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        };
        let weapon_mode = weapon_mode.map_or(WeaponMode::Fists, |mode| mode.0);
        let melee_class = equipped.and_then(NpcEquippedWeapon::melee_class);
        let candidates = if walk_mode.map_or(0, |mode| mode.0) == 2 {
            sneak_candidates(weapon_mode, melee_class)
        } else {
            move_back_candidates(
                weapon_mode,
                melee_class,
                equipped.and_then(|equipped| equipped.ranged_kind),
            )
        };
        let Some(animation) = candidates
            .iter()
            .copied()
            .find(|animation| has_animation(model, overlay, &files, animation))
        else {
            info!(
                "npc entity({entity}) scheme({scheme}) has no jump-back animation, dodge skipped"
            );
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        };
        let overlay = overlay.and_then(|overlay| overlay.0.as_deref());
        let scheme = choose_animation_scheme(scheme, overlay, animation, &files.0);
        let path = get_animation_path(scheme, animation);
        let handle = handles.get_animation_handle(&asset_server, &path);
        info!("npc entity({entity}) dodges with {scheme}-{animation}");
        controller.set_root_motion(true);
        controller.queue_next(handle.clone(), true);
        action.animation = Some(handle);
    }
}

/// Removes the action once the jump-back animation ends; the sequencer then
/// walks the model back to its desired animation.
pub fn advance_dodge_action(
    mut commands: Commands,
    mut ends: MessageReader<AnimationEnds>,
    npcs: Query<(Entity, &DodgeAction)>,
) {
    let _perf = perf_debug!();
    for end in ends.read() {
        let Ok((entity, action)) = npcs.get(end.who) else {
            continue;
        };
        if action.animation.as_ref() != Some(&end.what_animation) {
            continue;
        }
        // The end is the jump-back's own completion; the sequencer may have
        // switched the controller to the follow-up animation already, so the
        // current animation is deliberately not compared here.
        commands.entity(entity).remove::<ExecutingActionMarker>();
    }
}

pub fn end_dodge_action(
    mut removed: RemovedComponents<DodgeAction>,
    mut npcs: Query<(&mut AutoAnimSequencer, &mut AnimationController)>,
) {
    let _perf = perf_debug!();
    for entity in removed.read() {
        let Ok((mut sequencer, mut controller)) = npcs.get_mut(entity) else {
            continue;
        };
        controller.set_root_motion(false);
        queue_stand_unless_wounded(&mut sequencer, &controller);
    }
}

/// Sneak backwards-step candidates, best match first. The upper-body sneak
/// variant has no plain `JUMPB` fallback.
fn sneak_candidates(
    weapon_mode: WeaponMode,
    melee_class: Option<WeaponClass>,
) -> &'static [&'static str] {
    match weapon_mode {
        WeaponMode::Melee if melee_class == Some(WeaponClass::TwoHanded) => {
            &["S_2HSNEAKBL", "S_SNEAKBL", "S_FISTSNEAKBL"]
        }
        WeaponMode::Melee => &["S_1HSNEAKBL", "S_SNEAKBL", "S_FISTSNEAKBL"],
        WeaponMode::Ranged => &[
            "S_BOWSNEAKBL",
            "S_CBOWSNEAKBL",
            "S_SNEAKBL",
            "S_FISTSNEAKBL",
        ],
        WeaponMode::Fists => &["S_SNEAKBL", "S_FISTSNEAKBL"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::AnimationSample;
    use bevy::ecs::system::RunSystemOnce;
    use zengin_protocol::WeaponKind;

    fn animation(assets: &mut Assets<AnimationData>) -> Handle<AnimationData> {
        assets.add(AnimationData::new(
            vec![AnimationSample::default(); 4],
            vec![0],
            2,
            25.0,
        ))
    }

    #[test]
    fn dodge_completes_after_the_controller_switched() {
        let mut world = World::new();
        let mut assets = Assets::<AnimationData>::default();
        let jump_back = animation(&mut assets);
        let queued_next = animation(&mut assets);
        world.insert_resource(assets);
        world.init_resource::<Messages<AnimationEnds>>();

        let entity = world
            .spawn((
                DodgeAction {
                    animation: Some(jump_back.clone()),
                },
                ExecutingActionMarker,
                AnimationController::new(queued_next),
            ))
            .id();
        world
            .resource_mut::<Messages<AnimationEnds>>()
            .write(AnimationEnds {
                who: entity,
                what_animation: jump_back,
            });

        world
            .run_system_once(advance_dodge_action)
            .expect("advance system runs");

        assert!(
            world.get::<ExecutingActionMarker>(entity).is_none(),
            "the dodge action has to end"
        );
    }

    #[test]
    fn two_handed_melee_prefers_the_2h_jump_back() {
        let candidates =
            move_back_candidates(WeaponMode::Melee, Some(WeaponClass::TwoHanded), None);

        assert_eq!(candidates[0], "T_2HJUMPB");
    }

    #[test]
    fn crossbow_uses_the_crossbow_jump_back() {
        let candidates = move_back_candidates(WeaponMode::Ranged, None, Some(WeaponKind::Crossbow));

        assert_eq!(candidates[0], "T_CBOWJUMPB");
    }

    #[test]
    fn sneak_uses_the_sneak_backwards_step() {
        let candidates = sneak_candidates(WeaponMode::Melee, Some(WeaponClass::OneHanded));

        assert_eq!(candidates[0], "S_1HSNEAKBL");
    }
}
