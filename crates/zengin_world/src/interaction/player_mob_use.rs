//! Using the selected interactive mob.
//!
//! The script checks and the toggle hook run in a one-shot flow. The ECS applies
//! the result: pose mobs attach the player through the shared npc
//! `UseMobAction`, other mobs toggle their state and fire `triggerTarget`.

use bevy::log::warn;
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use super::selection::{Selection, SelectionKind};
use crate::PlayerCharacter;
use crate::gameplay::objects::NpcModel;
use crate::instance_index::InstanceIndex;
use crate::npc_actions::{UseMobAction, mob_scheme_has_player_pose};
use crate::npc_routines::{AnimationFiles, NpcOverlay, NpcWeaponMode};
use crate::sim_bridge::SimEffects;
use crate::sim_port::{MobUseRequest, SimPort, SimRequest};
use crate::{GameMob, GameNpc, MobBase, MobPose, NpcMobUse, VobTrigger};
use dev_util::perf_debug;
use input_core::{GameplayAction, GameplayInputMarker};
use zengin_protocol::StringCanon;
use zengin_protocol::WeaponMode;
use zengin_protocol::{MobUseOutcome, SimEffect};

/// A mob use is waiting for its script checks; further interactions are ignored.
#[derive(Component)]
pub(crate) struct MobUsePending {
    pub(crate) mob: Entity,
}

/// Starts the player's use of the selected mob: attaches through the shared
/// `UseMobAction` when the mob has a player pose, toggles its state otherwise.
#[allow(
    clippy::cognitive_complexity,
    clippy::too_many_arguments,
    clippy::type_complexity
)]
pub fn use_selected_mob(
    mut commands: Commands,
    action_state: Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>,
    selection: Res<Selection>,
    players: Query<
        (
            Entity,
            &GameNpc,
            Option<&NpcModel>,
            Option<&NpcOverlay>,
            Option<&NpcMobUse>,
            Option<&MobUsePending>,
        ),
        With<PlayerCharacter>,
    >,
    player_weapon: Query<&NpcWeaponMode, With<PlayerCharacter>>,
    mobs: Query<(&GameMob, &MobPose, &MobBase)>,
    animation_files: Option<Res<AnimationFiles>>,
    port: Res<SimPort>,
) {
    let _perf = perf_debug!();
    if !action_state.just_pressed(&GameplayAction::Interact) {
        return;
    }
    let weapon_mode = player_weapon
        .single()
        .map_or(WeaponMode::Fists, |mode| mode.0);
    if weapon_mode != WeaponMode::Fists {
        return;
    }
    if selection.kind != Some(SelectionKind::Mob) {
        return;
    }
    let Some(target) = selection.target else {
        return;
    };
    let Ok((player_entity, player_npc, player_model, player_overlay, player_mob_use, pending)) =
        players.single()
    else {
        return;
    };
    // An attached player stands up through `stand_up_player_from_mob`.
    if player_mob_use.is_some() || pending.is_some() {
        return;
    }
    let Ok((mob, pose, base)) = mobs.get(target) else {
        return;
    };
    if pose.state_num <= 0 {
        warn!(
            "Mob({target}) vob({}) has no interaction states",
            base.vob_name
        );
        return;
    }

    // Regular pose mobs (benches, beds, anvils) stay attached in state 1 until
    // the player stands up. Switch-like vobs (levers, buttons, wheels, doors)
    // toggle their state and end automatically, like the engine's
    // `canQuitAtState`.
    let pose_state = if mob.auto_end {
        i32::from(pose.state <= 0)
    } else {
        1
    };
    let has_pose = match (player_model, animation_files.as_deref()) {
        (Some(model), Some(files)) => {
            mob_scheme_has_player_pose(model, player_overlay, files, &pose.scheme, pose_state)
        }
        _ => false,
    };
    let request = MobUseRequest {
        player: player_npc.instance_id(),
        mob_entity: target,
        condition_func: mob.condition_func.clone(),
        use_with_item: mob.use_with_item.clone(),
        on_state_func: mob.on_state_func.clone(),
        scheme: StringCanon::new(&pose.scheme),
        state: if has_pose {
            pose_state
        } else {
            i32::from(pose.state <= 0)
        },
        auto_end: mob.auto_end,
        has_pose,
    };
    commands
        .entity(player_entity)
        .insert(MobUsePending { mob: target });
    port.send(SimRequest::StartMobUseFlow { request });
}

/// Applies a resolved mob use: attaches, toggles the state, or just clears the
/// pending marker.
pub fn apply_mob_use_outcome(
    mut effects: MessageReader<SimEffects>,
    index: Res<InstanceIndex>,
    mut commands: Commands,
    mut mobs: Query<(&mut GameMob, &mut MobPose, &MobBase)>,
    players: Query<(), (With<PlayerCharacter>, Without<NpcMobUse>)>,
    pending: Query<&MobUsePending>,
    mut vob_trigger: MessageWriter<VobTrigger>,
) {
    let _perf = perf_debug!();
    for effect in effects.read().flat_map(|batch| batch.0.iter()) {
        let SimEffect::MobUse(result) = effect else {
            continue;
        };
        let Some(player_entity) = index
            .npcs(result.player())
            .iter()
            .copied()
            .find(|entity| pending.get(*entity).is_ok())
        else {
            continue;
        };
        let Ok(pending) = pending.get(player_entity) else {
            continue;
        };
        let mob = pending.mob;
        commands.entity(player_entity).remove::<MobUsePending>();
        if players.get(player_entity).is_err() {
            continue;
        }
        match result {
            MobUseOutcome::Attach {
                scheme,
                state,
                auto_end,
                ..
            } => {
                let Ok((mut game_mob, _pose, base)) = mobs.get_mut(mob) else {
                    continue;
                };
                fire_trigger(&mut game_mob, &base.vob_name, &mut vob_trigger);
                let action = if *auto_end {
                    UseMobAction::player_switch(mob, scheme.clone(), *state)
                } else {
                    UseMobAction::player(mob, scheme.clone(), *state)
                };
                commands.entity(player_entity).insert(action);
            }
            MobUseOutcome::Toggle { state, .. } => {
                let Ok((mut game_mob, mut pose, base)) = mobs.get_mut(mob) else {
                    continue;
                };
                pose.state = *state;
                fire_trigger(&mut game_mob, &base.vob_name, &mut vob_trigger);
            }
            MobUseOutcome::Denied { .. } => {}
        }
    }
}

/// Notifies the mob's `triggerTarget` (mover, gate, ...) on use, unless it was
/// already fired and does not rewind.
fn fire_trigger(mob: &mut GameMob, emitter: &str, vob_trigger: &mut MessageWriter<VobTrigger>) {
    if mob.trigger_target.is_empty() || (!mob.rewind && mob.trigger_fired) {
        return;
    }
    mob.trigger_fired = true;
    vob_trigger.write(VobTrigger {
        target: mob.trigger_target.clone(),
        emitter: emitter.to_string(),
    });
}
