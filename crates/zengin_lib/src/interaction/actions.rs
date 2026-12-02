//! Player interaction actions: the weapon flow seed and item pickup.

use bevy::log::info;
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use super::selection::{Selection, SelectionKind};
use crate::PlayerCharacter;
use crate::gui::GameLog;
use crate::script::async_runtime::ScriptFlowRuntime;
use crate::script::worker::ScriptCallWorker;
use crate::{DisplayName, GameItem, GameNpc};
use dev_util::perf_debug;
use input_core::{GameplayAction, GameplayInputMarker};
use zengin_sim::flows::{WeaponFlowKeys, weapon_flow};

const EQUIP_MELEE: u32 = GameplayAction::EquipMelee as u32;
const EQUIP_RANGED: u32 = GameplayAction::EquipRanged as u32;
const DRAW_WEAPON: u32 = GameplayAction::DrawWeapon as u32;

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
    worker.spawn_task(weapon_flow(
        worker.context(),
        WeaponFlowKeys {
            melee: EQUIP_MELEE,
            ranged: EQUIP_RANGED,
            draw: DRAW_WEAPON,
        },
    ));
    *started = true;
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
