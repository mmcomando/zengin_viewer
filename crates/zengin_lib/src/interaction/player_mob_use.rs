//! Using the selected interactive mob.
//!
//! The script checks and the toggle hook run in a one-shot flow. The ECS applies
//! the result: pose mobs attach the player through the shared npc
//! `UseMobAction`, other mobs toggle their state and fire `triggerTarget`.

use bevy::log::{info, warn};
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use super::selection::{Selection, SelectionKind};
use crate::PlayerCharacter;
use crate::gameplay::objects::NpcModel;
use crate::npc_actions::{UseMobAction, mob_scheme_has_player_pose};
use crate::npc_routines::{AnimationFiles, NpcOverlay, NpcWeaponMode};
use crate::script::async_runtime::{ScriptFlowRuntime, ScriptRuntimeContext};
use crate::script::state::{MobUseResult, WeaponMode};
use crate::script::string_value::StringCanon;
use crate::script::symbol_id::InstanceId;
use crate::script::worker::ScriptCallError;
use crate::{GameMob, GameNpc, MobBase, MobPose, NpcMobUse, VobTrigger};
use dev_util::perf_debug;
use input_core::{GameplayAction, GameplayInputMarker};

/// A mob use is waiting for its script checks; further interactions are ignored.
#[derive(Component)]
pub(crate) struct MobUsePendingMarker;

/// Everything the mob-use flow needs; the ECS data is copied because the flow
/// cannot query it.
struct MobUseRequest {
    player_entity: Entity,
    player: InstanceId,
    mob_entity: Entity,
    condition_func: String,
    use_with_item: String,
    on_state_func: String,
    scheme: StringCanon,
    state: i32,
    auto_end: bool,
    has_pose: bool,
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
            Option<&MobUsePendingMarker>,
        ),
        With<PlayerCharacter>,
    >,
    player_weapon: Query<&NpcWeaponMode, With<PlayerCharacter>>,
    mobs: Query<(&GameMob, &MobPose, &MobBase)>,
    animation_files: Option<Res<AnimationFiles>>,
    runtime: Option<Res<ScriptFlowRuntime>>,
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
    let Some(runtime) = runtime else {
        return;
    };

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
        player_entity,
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
    commands.entity(player_entity).insert(MobUsePendingMarker);
    runtime.spawn_task(mob_use_flow(runtime.context(), request));
}

async fn mob_use_flow(
    context: ScriptRuntimeContext,
    request: MobUseRequest,
) -> Result<(), ScriptCallError> {
    let player = request.player;
    let target = request.mob_entity;
    let condition_func = request.condition_func.clone();
    let use_with_item = request.use_with_item.clone();
    let denied = context
        .worker()
        .submit(move |script| {
            if !script.mob_condition_allows(player, &condition_func) {
                return Some(true);
            }
            script
                .refuse_missing_mob_item(player, &use_with_item)
                .then_some(false)
        })
        .await?;
    if let Some(by_condition) = denied {
        if by_condition {
            info!(
                "Player({player}) mob({target}) use denied by condition_func({})",
                request.condition_func
            );
        } else {
            info!(
                "Player({player}) mob({target}) use denied: missing item({})",
                request.use_with_item
            );
        }
        context.messages().mob_use.send(MobUseResult::Denied {
            player: request.player_entity,
        });
        return Ok(());
    }

    if request.has_pose {
        context.messages().mob_use.send(MobUseResult::Attach {
            player: request.player_entity,
            mob: target,
            scheme: request.scheme,
            state: request.state,
            auto_end: request.auto_end,
        });
        return Ok(());
    }

    context.messages().mob_use.send(MobUseResult::Toggle {
        player: request.player_entity,
        mob: target,
        state: request.state,
    });
    let on_state_func = request.on_state_func;
    let state = request.state;
    context
        .worker()
        .submit(move |script| script.call_mob_state_hook(player, &on_state_func, state))
        .await?;
    Ok(())
}

/// Applies a resolved mob use: attaches, toggles the state, or just clears the
/// pending marker.
pub fn apply_mob_use_result(
    mut results: MessageReader<MobUseResult>,
    mut commands: Commands,
    mut mobs: Query<(&mut GameMob, &mut MobPose)>,
    players: Query<(), (With<PlayerCharacter>, Without<NpcMobUse>)>,
    mut vob_trigger: MessageWriter<VobTrigger>,
) {
    let _perf = perf_debug!();
    for result in results.read() {
        match result {
            MobUseResult::Attach {
                player,
                mob,
                scheme,
                state,
                auto_end,
            } => {
                commands.entity(*player).remove::<MobUsePendingMarker>();
                if players.get(*player).is_err() {
                    continue;
                }
                let Ok((mut game_mob, _pose)) = mobs.get_mut(*mob) else {
                    continue;
                };
                fire_trigger(&mut game_mob, &mut vob_trigger);
                let action = if *auto_end {
                    UseMobAction::player_switch(*mob, scheme.clone(), *state)
                } else {
                    UseMobAction::player(*mob, scheme.clone(), *state)
                };
                commands.entity(*player).insert(action);
            }
            MobUseResult::Toggle { player, mob, state } => {
                commands.entity(*player).remove::<MobUsePendingMarker>();
                if players.get(*player).is_err() {
                    continue;
                }
                let Ok((mut game_mob, mut pose)) = mobs.get_mut(*mob) else {
                    continue;
                };
                pose.state = *state;
                fire_trigger(&mut game_mob, &mut vob_trigger);
            }
            MobUseResult::Denied { player } => {
                commands.entity(*player).remove::<MobUsePendingMarker>();
            }
        }
    }
}

/// Notifies the mob's `triggerTarget` (mover, gate, ...) on use, unless it was
/// already fired and does not rewind.
fn fire_trigger(mob: &mut GameMob, vob_trigger: &mut MessageWriter<VobTrigger>) {
    if mob.trigger_target.is_empty() || (!mob.rewind && mob.trigger_fired) {
        return;
    }
    mob.trigger_fired = true;
    vob_trigger.write(VobTrigger {
        target: mob.trigger_target.clone(),
    });
}
