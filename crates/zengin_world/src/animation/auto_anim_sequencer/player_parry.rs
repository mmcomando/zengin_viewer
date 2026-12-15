//! Player initiated parry pose with a melee block window.

use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use crate::AnimationGraph;
use crate::PlayerCharacter;
use crate::gameplay::objects::NpcModel;
use crate::gui::WorldInputViews;
use crate::npc_actions::ExecutingActionMarker;
use crate::{
    CachedAssetHandles, NpcEquippedWeapon, NpcMobUse, NpcTalentOverlay, NpcWeaponMode, Selection,
    WeaponMode,
};
use dev_util::perf_debug;
use input_core::{GameplayAction, GameplayInputMarker};

use super::is_parade_animation;
use super::{
    AutoAnimSequencer, DesiredAnimation, is_hit_reaction, is_melee_attack_animation,
    queue_desired_now,
};
use crate::AnimationController;

/// Starts a one-shot parry pose on a `Parry` press. The pose's block window is
/// what stops an incoming melee hit; movement and attacks resume when the pose
/// ends.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn player_parry(
    action_state: Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>,
    views: WorldInputViews,
    graph: Option<Res<AnimationGraph>>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    selection: Res<Selection>,
    transforms: Query<&GlobalTransform>,
    mut players: Query<
        (
            &mut AnimationController,
            &mut AutoAnimSequencer,
            &NpcModel,
            &GlobalTransform,
            Option<&NpcWeaponMode>,
            Option<&NpcTalentOverlay>,
            Option<&NpcEquippedWeapon>,
            Option<&ExecutingActionMarker>,
            Option<&NpcMobUse>,
        ),
        With<PlayerCharacter>,
    >,
) {
    let _perf = perf_debug!();
    if !views.enabled() || !action_state.just_pressed(&GameplayAction::Parry) {
        return;
    }
    let Some(graph) = graph else {
        return;
    };
    let Ok((
        mut controller,
        mut sequencer,
        model,
        player_tr,
        weapon_mode,
        talent_overlay,
        equipped,
        executing_action,
        mob_use,
    )) = players.single_mut()
    else {
        return;
    };
    // A script action or mob pose owns the animation; a suspended sequencer
    // means a scripted pose has no desired locomotion to resume.
    if executing_action.is_some() || mob_use.is_some() || sequencer.desired.is_none() {
        return;
    }
    let mode = weapon_mode.map_or(WeaponMode::Fists, |mode| mode.0);
    if !matches!(mode, WeaponMode::Melee | WeaponMode::Fists) {
        return;
    }
    // A started swing or flinch plays out; a second press during the parry is
    // ignored.
    if is_melee_attack_animation(controller.current())
        || controller.next().is_some_and(is_melee_attack_animation)
        || is_hit_reaction(controller.current())
        || controller.next().is_some_and(is_hit_reaction)
        || parry_is_active(&controller)
    {
        return;
    }
    let melee_class = equipped.and_then(NpcEquippedWeapon::melee_class);
    if !queue_desired_now(
        &graph,
        &mut handles,
        &asset_server,
        &mut controller,
        model,
        weapon_mode,
        melee_class,
        talent_overlay,
        DesiredAnimation::Parade,
    ) {
        return;
    }
    face_selected_target(&mut sequencer, player_tr, &selection, &transforms);
}

/// Whether a parry pose is playing or queued on the controller.
pub(crate) fn parry_is_active(controller: &AnimationController) -> bool {
    is_parade_animation(controller.current()) || controller.next().is_some_and(is_parade_animation)
}

fn face_selected_target(
    sequencer: &mut AutoAnimSequencer,
    player_tr: &GlobalTransform,
    selection: &Selection,
    transforms: &Query<&GlobalTransform>,
) {
    let Some(target) = selection
        .target
        .and_then(|target| transforms.get(target).ok())
    else {
        return;
    };
    let delta = target.translation() - player_tr.translation();
    let direction = Vec3::new(delta.x, 0.0, delta.z);
    if direction.length_squared() > 0.0001 {
        sequencer.direction = Some(direction.normalize());
    }
}
