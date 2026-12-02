//! Player interaction actions: weapon toggle, item transfer between
//! inventories and picking up the selected item.

use bevy::log::{info, warn};
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use super::selection::{Selection, SelectionKind};
use crate::PlayerCharacter;
use crate::gui::GameLog;
use crate::script::async_runtime::{
    ScriptFlowRuntime, ScriptInputAction, ScriptRuntimeContext, send_log_line,
};
use crate::script::manager::ScriptManager;
use crate::script::state::WeaponMode;
use crate::script::symbol_id::InstanceId;
use crate::script::worker::{ScriptCallError, ScriptCallWorker};
use crate::{DisplayName, GameItem, GameNpc};
use dev_util::perf_debug;
use input_core::{GameplayAction, GameplayInputMarker};

const EQUIP_MELEE: u32 = GameplayAction::EquipMelee as u32;
const EQUIP_RANGED: u32 = GameplayAction::EquipRanged as u32;
const DRAW_WEAPON: u32 = GameplayAction::DrawWeapon as u32;

const WEAPON_ACTIONS: &[ScriptInputAction] = &[
    ScriptInputAction::Gameplay(EQUIP_MELEE),
    ScriptInputAction::Gameplay(EQUIP_RANGED),
    ScriptInputAction::Gameplay(DRAW_WEAPON),
];

/// Starts the player weapon flow once the player exists.
pub fn seed_player_weapon_flow(
    player: Query<&GameNpc, With<PlayerCharacter>>,
    worker: Option<Res<ScriptFlowRuntime>>,
    mut started: Local<bool>,
) {
    if *started || player.is_empty() {
        return;
    }
    let Some(worker) = worker else {
        return;
    };
    worker.spawn_task(weapon_flow(worker.context()));
    *started = true;
}

/// Draws or sheathes the player's weapon on `EquipMelee`/`EquipRanged` and
/// toggles the last used weapon on `DrawWeapon`.
#[allow(clippy::infinite_loop)]
async fn weapon_flow(context: ScriptRuntimeContext) -> Result<(), ScriptCallError> {
    loop {
        let action = context.next_input(WEAPON_ACTIONS).await;
        let Some(player) = context.player_instance() else {
            continue;
        };
        let ScriptInputAction::Gameplay(action) = action else {
            continue;
        };
        if action == EQUIP_MELEE {
            toggle_weapon(&context, player, false).await?;
        } else if action == EQUIP_RANGED {
            toggle_weapon(&context, player, true).await?;
        } else if action == DRAW_WEAPON {
            toggle_last_weapon(&context, player).await?;
        }
    }
}

/// Draws the last used weapon when it is sheathed, sheathes it when it is
/// already drawn. Falls back to the melee weapon or fists.
async fn toggle_last_weapon(
    context: &ScriptRuntimeContext,
    player: InstanceId,
) -> Result<(), ScriptCallError> {
    context
        .worker()
        .submit(move |script| apply_toggle_last_weapon(script, player))
        .await
}

fn apply_toggle_last_weapon(script: &mut ScriptManager, player: InstanceId) {
    let Some(target) = script
        .npc_state(player)
        .map(|npc| npc.equipment.last_used_weapon())
    else {
        warn!(
            "No script instance for player({}) on draw weapon",
            player.value()
        );
        return;
    };
    let drawn = script
        .npc_state(player)
        .and_then(|npc| npc.equipment.weapon_mode)
        == Some(target);
    if target == WeaponMode::Fists {
        info!(
            "Player({}) has no weapon to draw, fighting with fists",
            player.value()
        );
        script.sheathe_weapon(player);
        return;
    }
    if drawn {
        script.sheathe_weapon(player);
        return;
    }
    script.draw_weapon(player, target == WeaponMode::Ranged);
}

/// Applies one weapon toggle press for the player.
async fn toggle_weapon(
    context: &ScriptRuntimeContext,
    player: InstanceId,
    ranged: bool,
) -> Result<(), ScriptCallError> {
    let notice = context
        .worker()
        .submit(move |script| apply_toggle_weapon(script, player, ranged))
        .await?;
    if let Some(text) = notice {
        send_log_line(context, text);
    }
    Ok(())
}

fn apply_toggle_weapon(
    script: &mut ScriptManager,
    player: InstanceId,
    ranged: bool,
) -> Option<String> {
    let (equipped, drawn) = {
        let Some(instance) = script.npc_state(player) else {
            warn!(
                "No script instance for player({}) on weapon toggle",
                player.value()
            );
            return None;
        };
        let equipped = if ranged {
            instance.equipment.ranged.is_some()
        } else {
            instance.equipment.melee.is_some()
        };
        let drawn = match instance.equipment.weapon_mode {
            Some(WeaponMode::Melee) => !ranged,
            Some(WeaponMode::Ranged) => ranged,
            _ => false,
        };
        (equipped, drawn)
    };
    let name = if ranged { "ranged" } else { "melee" };
    if !equipped {
        info!(
            "Weapon toggle for player({}) ignored: no {name} weapon equipped",
            player.value()
        );
        return Some(format!("No {name} weapon equipped"));
    }
    if drawn {
        script.sheathe_weapon(player);
    } else {
        script.draw_weapon(player, ranged);
    }
    None
}

/// Picks up the selected item on `E`: it is added to the player's inventory
/// (logged bottom-left) and its world entity is despawned.
pub fn pickup_selected_item(
    action_state: Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>,
    mut selection: ResMut<Selection>,
    mut game_log: ResMut<GameLog>,
    worker: Res<ScriptCallWorker>,
    mut commands: Commands,
    items: Query<(&GameItem, Option<&DisplayName>)>,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    if !action_state.just_pressed(&GameplayAction::Interact) {
        return;
    }
    if selection.kind != Some(SelectionKind::Item) {
        return;
    }
    let Some(target) = selection.target else {
        return;
    };
    let Ok((item, display)) = items.get(target) else {
        return;
    };
    let Ok(player_npc) = player_npc.single() else {
        return;
    };

    let item_id = item.instance_id();
    let player = player_npc.instance_id();
    let name = display.map_or_else(|| item_id.value().to_string(), |name| name.0.clone());
    worker.run(move |script| script.add_inventory(player, item_id, 1));
    game_log.add(format!("{name} x1"));

    info!("Picked up item({item_id}) by player({})", player);
    commands.entity(target).despawn();
    selection.target = None;
    selection.kind = None;
    selection.name.clear();
}
