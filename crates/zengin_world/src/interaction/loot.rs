//! Opening chests and corpses: the selected loot source requests the loot UI on
//! `Interact`.

use bevy::log::{info, warn};
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use super::selection::{Selection, SelectionKind};
use crate::AnimationController;
use crate::PlayerCharacter;
use crate::gameplay::objects::NpcModel;
use crate::gui::{LockpickOpened, LootSource, OpenLockpick, OpenLoot};
use crate::npc_actions::{MobUsePose, UseMobAction, enter_animation_name, mob_animation_name};
use crate::npc_routines::{AnimationFiles, NpcOverlay, NpcWeaponMode, queue_named_animation};
use crate::resources::CachedAssetHandles;
use crate::sim_port::{
    ChestAccess, ChestAccessChannel, ChestAccessRequest, ChestAccessResult, SimPort, SimRequest,
};
use crate::{GameChest, GameNpc, MobPose, NpcCorpseMarker, NpcMobUse};
use dev_util::perf_debug;
use dev_util::test_log;
use input_core::{GameplayAction, GameplayInputMarker};
use zengin_protocol::StringCanon;
use zengin_protocol::WeaponMode;

/// The player's chest use is waiting for the script access checks.
#[derive(Component)]
pub(crate) struct ChestAccessPendingMarker;

#[allow(clippy::cognitive_complexity, clippy::too_many_arguments)]
pub fn open_selected_chest(
    mut commands: Commands,
    action_state: Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>,
    selection: Res<Selection>,
    player_npc: Query<(Entity, &GameNpc, Has<ChestAccessPendingMarker>), With<PlayerCharacter>>,
    player_weapon: Query<&NpcWeaponMode, With<PlayerCharacter>>,
    chests: Query<(&GameChest, &crate::MobBase)>,
    port: Res<SimPort>,
    channel: Res<ChestAccessChannel>,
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
    if selection.kind != Some(SelectionKind::Chest) {
        return;
    }
    let Some(target) = selection.target else {
        return;
    };
    let Ok((player_entity, player_npc, pending)) = player_npc.single() else {
        return;
    };
    if pending {
        return;
    }
    let Ok((chest, base)) = chests.get(target) else {
        return;
    };

    commands
        .entity(player_entity)
        .insert(ChestAccessPendingMarker);
    port.send(SimRequest::StartChestAccessFlow {
        request: ChestAccessRequest {
            player_entity,
            player: player_npc.instance_id(),
            chest: target,
            locked: chest.locked,
            cracked: chest.cracked,
            key: chest.key.clone(),
            pick_string: chest.pick_string.clone(),
            vob_name: base.vob_name.clone(),
        },
        channel: channel.clone(),
    });
}

/// Applies a resolved chest access check: denies, starts the lockpick sequence
/// or opens the loot panels with the appropriate player pose.
pub fn apply_chest_access(
    channel: Res<ChestAccessChannel>,
    mut commands: Commands,
    mut chests: Query<(&mut GameChest, &MobPose)>,
    mut requests: MessageWriter<OpenLoot>,
    mut lockpick_requests: MessageWriter<OpenLockpick>,
) {
    let _perf = perf_debug!();
    for result in channel.take() {
        commands
            .entity(result.player_entity)
            .remove::<ChestAccessPendingMarker>();
        let Ok((mut chest, pose)) = chests.get_mut(result.chest) else {
            continue;
        };
        apply_chest_access_result(
            &result,
            &mut chest,
            pose,
            &mut commands,
            &mut requests,
            &mut lockpick_requests,
        );
    }
}

fn apply_chest_access_result(
    result: &ChestAccessResult,
    chest: &mut GameChest,
    pose: &MobPose,
    commands: &mut Commands,
    requests: &mut MessageWriter<OpenLoot>,
    lockpick_requests: &mut MessageWriter<OpenLockpick>,
) {
    match result.access {
        ChestAccess::MissingKey
        | ChestAccess::MissingLockpick
        | ChestAccess::MissingKeyOrLockpick => {
            test_log!(
                "Player({}) cannot open locked chest({}) vob({})",
                result.player,
                result.chest,
                result.vob_name
            );
        }
        ChestAccess::Lockpick => {
            apply_lockpick_access(result, pose, commands, lockpick_requests);
        }
        ChestAccess::Open | ChestAccess::Key => {
            apply_open_access(result, chest, pose, commands, requests);
        }
    }
}

fn apply_lockpick_access(
    result: &ChestAccessResult,
    pose: &MobPose,
    commands: &mut Commands,
    lockpick_requests: &mut MessageWriter<OpenLockpick>,
) {
    info!(
        "Player({}) must pick the lock of chest({}) vob({})",
        result.player, result.chest, result.vob_name
    );
    lockpick_requests.write(OpenLockpick {
        player: result.player,
        chest: result.chest,
    });
    if pose.state_num > 0 && !pose.scheme.is_empty() {
        commands
            .entity(result.player_entity)
            .insert(UseMobAction::player_switch(
                result.chest,
                StringCanon::new(&pose.scheme),
                0,
            ));
    }
}

fn apply_open_access(
    result: &ChestAccessResult,
    chest: &mut GameChest,
    pose: &MobPose,
    commands: &mut Commands,
    requests: &mut MessageWriter<OpenLoot>,
) {
    if result.access == ChestAccess::Key {
        chest.cracked = true;
        test_log!(
            "Player({}) unlocked chest({}) vob({}) with key({})",
            result.player,
            result.chest,
            result.vob_name,
            chest.key
        );
    }
    if pose.state_num > 0 && !pose.scheme.is_empty() {
        commands
            .entity(result.player_entity)
            .insert(UseMobAction::player(
                result.chest,
                StringCanon::new(&pose.scheme),
                1,
            ));
    }
    requests.write(OpenLoot {
        player: result.player,
        source: LootSource::Chest(result.chest),
    });
}

/// A corpse has no pose to attach to, so the loot window opens without an npc
/// use action.
pub fn open_selected_corpse(
    action_state: Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>,
    selection: Res<Selection>,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
    player_weapon: Query<&NpcWeaponMode, With<PlayerCharacter>>,
    corpses: Query<&GameNpc, With<NpcCorpseMarker>>,
    mut requests: MessageWriter<OpenLoot>,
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
    if selection.kind != Some(SelectionKind::Corpse) {
        return;
    }
    let Some(target) = selection.target else {
        return;
    };
    let Ok(_corpse) = corpses.get(target) else {
        return;
    };
    let Ok(player_npc) = player_npc.single() else {
        return;
    };

    requests.write(OpenLoot {
        player: player_npc.instance_id(),
        source: LootSource::Corpse(target),
    });
}

/// Opens a chest once its lockpick sequence is completed.
#[allow(clippy::cognitive_complexity, clippy::type_complexity)]
pub fn open_lockpicked_chest(
    mut commands: Commands,
    mut opened: MessageReader<LockpickOpened>,
    files: Option<Res<AnimationFiles>>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    mut chests: Query<(&mut GameChest, &mut MobPose)>,
    mut players: Query<
        (
            Entity,
            &GameNpc,
            Option<&mut NpcMobUse>,
            Option<&NpcModel>,
            Option<&NpcOverlay>,
            Option<&mut AnimationController>,
        ),
        With<PlayerCharacter>,
    >,
    mut requests: MessageWriter<OpenLoot>,
) {
    let _perf = perf_debug!();
    for event in opened.read() {
        let Ok((mut chest, mut pose)) = chests.get_mut(event.chest) else {
            warn!("Lockpick completed for missing chest({})", event.chest);
            continue;
        };
        chest.cracked = true;
        let Ok((entity, npc, mob_use, model, overlay, controller)) = players.single_mut() else {
            continue;
        };
        let player = npc.instance_id();

        if let Some(mut mob_use) = mob_use {
            if mob_use.mob != event.chest {
                warn!(
                    "Player({player}) is attached to mob({}) while chest({}) was picked",
                    mob_use.mob, event.chest
                );
                continue;
            }
            let target_state = 1;
            let scheme = mob_use.scheme.as_str();
            let tag = mob_use.position_tag.as_deref();
            if let (Some(model), Some(files), Some(mut controller)) =
                (model, files.as_deref(), controller)
            {
                let target_pose =
                    mob_animation_name(model, overlay, files, scheme, tag, target_state);
                if let Some(transition) = enter_animation_name(
                    model,
                    overlay,
                    files,
                    scheme,
                    tag,
                    mob_use.state,
                    target_state,
                ) {
                    queue_named_animation(
                        &mut controller,
                        model,
                        overlay,
                        files,
                        &mut handles,
                        &asset_server,
                        &transition,
                    );
                    commands
                        .entity(entity)
                        .insert(MobUsePose::new(transition, target_pose));
                } else {
                    queue_named_animation(
                        &mut controller,
                        model,
                        overlay,
                        files,
                        &mut handles,
                        &asset_server,
                        &target_pose,
                    );
                }
            }
            mob_use.state = target_state;
        } else if pose.state_num > 0 && !pose.scheme.is_empty() {
            commands.entity(entity).insert(UseMobAction::player(
                event.chest,
                StringCanon::new(&pose.scheme),
                1,
            ));
        }

        pose.state = 1;
        requests.write(OpenLoot {
            player,
            source: LootSource::Chest(event.chest),
        });
    }
}
