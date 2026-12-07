//! `AI_Dodge`: one backward step, a single jump-back animation played once.

use bevy::prelude::*;

use crate::common::{choose_animation_scheme, get_animation_path};
use crate::gameplay::objects::NpcModel;
use crate::npc_actions::action::ExecutingActionMarker;
use crate::npc_routines::{
    AnimationFiles, NpcEquippedWeapon, NpcOverlay, NpcWalkMode, NpcWeaponMode, has_animation,
    queue_stand_animation,
};
use crate::resources::CachedAssetHandles;
use crate::{AnimationController, AnimationData, AnimationEnds, AutoAnimSequencer};
use dev_util::perf_debug;
use zengin_protocol::{WeaponClass, WeaponKind, WeaponMode};

/// Takes one step backwards.
#[derive(Component, Default)]
#[require(ExecutingActionMarker)]
pub struct DodgeAction {
    /// Resolved jump-back animation, compared against the animation end.
    animation: Option<Handle<AnimationData>>,
}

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
        let candidates = dodge_candidates(
            weapon_mode.map_or(WeaponMode::Fists, |mode| mode.0),
            equipped.and_then(NpcEquippedWeapon::melee_class),
            equipped.and_then(|equipped| equipped.ranged_kind),
            walk_mode.map_or(0, |mode| mode.0) == 2,
        );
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
    npcs: Query<(Entity, &DodgeAction, &AnimationController)>,
) {
    let _perf = perf_debug!();
    for end in ends.read() {
        let Ok((entity, action, controller)) = npcs.get(end.who) else {
            continue;
        };
        if action.animation.as_ref() != Some(&end.what_animation) {
            continue;
        }
        if controller.current() != &end.what_animation {
            continue;
        }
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
        queue_stand_animation(&mut sequencer);
    }
}

/// Jump-back animation candidates, best match first. Mirrors the engine's
/// move-back resolution: the drawn weapon variant, then the generic and fist
/// fallbacks; sneak uses the upper-body backwards step.
fn dodge_candidates(
    weapon_mode: WeaponMode,
    melee_class: Option<WeaponClass>,
    ranged_kind: Option<WeaponKind>,
    sneak: bool,
) -> &'static [&'static str] {
    if sneak {
        return match weapon_mode {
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
        };
    }
    match weapon_mode {
        WeaponMode::Melee if melee_class == Some(WeaponClass::TwoHanded) => {
            &["T_2HJUMPB", "T_JUMPB", "T_FISTJUMPB"]
        }
        WeaponMode::Melee => &["T_1HJUMPB", "T_JUMPB", "T_FISTJUMPB"],
        WeaponMode::Ranged if ranged_kind == Some(WeaponKind::Crossbow) => {
            &["T_CBOWJUMPB", "T_BOWJUMPB", "T_JUMPB", "T_FISTJUMPB"]
        }
        WeaponMode::Ranged => &["T_BOWJUMPB", "T_CBOWJUMPB", "T_JUMPB", "T_FISTJUMPB"],
        WeaponMode::Fists => &["T_JUMPB", "T_FISTJUMPB", "T_FISTPARADEJUMPB"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_handed_melee_prefers_the_2h_jump_back() {
        let candidates =
            dodge_candidates(WeaponMode::Melee, Some(WeaponClass::TwoHanded), None, false);

        assert_eq!(candidates[0], "T_2HJUMPB");
    }

    #[test]
    fn crossbow_uses_the_crossbow_jump_back() {
        let candidates =
            dodge_candidates(WeaponMode::Ranged, None, Some(WeaponKind::Crossbow), false);

        assert_eq!(candidates[0], "T_CBOWJUMPB");
    }

    #[test]
    fn sneak_uses_the_sneak_backwards_step() {
        let candidates =
            dodge_candidates(WeaponMode::Melee, Some(WeaponClass::OneHanded), None, true);

        assert_eq!(candidates[0], "S_1HSNEAKBL");
    }
}
