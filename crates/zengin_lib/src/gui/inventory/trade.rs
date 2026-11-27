use bevy::log::{info, warn};
use bevy::prelude::*;

use crate::PlayerCharacter;
use crate::gui::GameLog;
use crate::{GameChest, GameNpc, InstanceId, ScriptResource, WeaponKind};
use dev_util::test_log;

use super::data::{
    chest_add_item, chest_inventory_window, chest_remove_item, clamp_selection,
    corpse_inventory_window, npc_inventory_window,
};
use super::state::{
    InventoryEntry, InventoryOwner, InventoryUiState, InventoryWindowState, LootSource,
    PLAYER_WINDOW, TRADER_WINDOW,
};

/// Buys one item from the trader window or sells one from the player window,
/// then re-snapshots both windows so counts and gold stay current.
pub(super) fn trade_confirm(
    state: &mut InventoryUiState,
    active: usize,
    game_log: &mut GameLog,
    gothic_script: &ScriptResource,
) {
    let Some(window) = state.windows[active].as_ref() else {
        return;
    };
    let Some(entry) = window.items.get(window.selected) else {
        return;
    };
    let item = entry.instance_id;
    let item_name = entry.name.clone();
    let buying = active == TRADER_WINDOW;
    let price = if buying {
        entry.buy_price()
    } else {
        entry.sell_price()
    };

    let (Some(player), Some(trader)) = (
        state.windows[PLAYER_WINDOW]
            .as_ref()
            .and_then(|window| match window.owner {
                InventoryOwner::Npc(npc) => Some(npc),
                InventoryOwner::Chest => None,
            }),
        state.windows[TRADER_WINDOW]
            .as_ref()
            .and_then(|window| match window.owner {
                InventoryOwner::Npc(npc) => Some(npc),
                InventoryOwner::Chest => None,
            }),
    ) else {
        return;
    };
    if buying {
        let player_gold = state.windows[PLAYER_WINDOW]
            .as_ref()
            .map_or(0, |window| window.gold_count);
        if player_gold < price {
            game_log.add(format!("Not enough gold for {item_name} ({price})"));
            return;
        }
    }
    let gold_item = state.gold_item;
    if price > 0 && gold_item.is_none() {
        warn!("Trade has no gold item, {item_name} was not traded");
        return;
    }

    let mut script = gothic_script.lock();
    let (from, to) = if buying {
        (trader, player)
    } else {
        (player, trader)
    };
    if script.remove_inventory(from, item, 1) == 0 {
        warn!(
            "Trade item({}) is no longer available from npc({})",
            item.value(),
            from.value()
        );
        return;
    }
    script.add_inventory(to, item, 1);
    if price > 0
        && let Some(gold_item) = gold_item
    {
        if buying {
            script.remove_inventory(player, gold_item, price);
            script.add_inventory(trader, gold_item, price);
        } else {
            script.add_inventory(player, gold_item, price);
        }
    }
    if buying {
        game_log.add(format!("Bought {item_name} for {price} gold"));
    } else {
        game_log.add(format!("Sold {item_name} for {price} gold"));
    }

    let player_selected = state.windows[PLAYER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let trader_selected = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let trader_title = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or_default(|window| window.title.clone());
    state.windows[PLAYER_WINDOW] = Some(npc_inventory_window(
        &mut script,
        player,
        "Inventory".to_string(),
        true,
        true,
    ));
    state.windows[TRADER_WINDOW] = Some(npc_inventory_window(
        &mut script,
        trader,
        trader_title,
        true,
        true,
    ));
    clamp_selection(&mut state.windows[PLAYER_WINDOW], player_selected);
    clamp_selection(&mut state.windows[TRADER_WINDOW], trader_selected);
}

/// Applies the focused window's loot action, then re-snapshots both windows so
/// counts stay current.
pub(super) fn loot_confirm(
    state: &mut InventoryUiState,
    active: usize,
    game_log: &mut GameLog,
    gothic_script: &ScriptResource,
    chests: &mut Query<&mut GameChest>,
) {
    let Some(source) = state.loot_source else {
        return;
    };
    match source {
        LootSource::Chest(chest) => {
            chest_loot_confirm(state, active, chest, game_log, gothic_script, chests);
        }
        LootSource::Corpse(corpse) => {
            corpse_loot_confirm(state, active, corpse, game_log, gothic_script);
        }
    }
}

/// Moves one item between the chest window and the player window for free.
#[allow(clippy::cognitive_complexity)]
fn chest_loot_confirm(
    state: &mut InventoryUiState,
    active: usize,
    chest_entity: Entity,
    game_log: &mut GameLog,
    gothic_script: &ScriptResource,
    chests: &mut Query<&mut GameChest>,
) {
    let Some(window) = state.windows[active].as_ref() else {
        return;
    };
    let Some(entry) = window.items.get(window.selected) else {
        return;
    };
    let item = entry.instance_id;
    let item_name = entry.name.clone();

    let Some(player) = window_npc(state.windows[PLAYER_WINDOW].as_ref()) else {
        return;
    };
    let Ok(mut chest) = chests.get_mut(chest_entity) else {
        warn!("Loot chest entity({chest_entity}) is missing");
        return;
    };

    let taking = active == TRADER_WINDOW;
    let mut script = gothic_script.lock();
    if taking {
        if chest_remove_item(&mut chest.items, item, 1) == 0 {
            warn!(
                "Loot item({}) is no longer available in chest({chest_entity})",
                item.value()
            );
            return;
        }
        script.add_inventory(player, item, 1);
        game_log.add(format!("Took {item_name}"));
        info!(
            "Player({}) took item({}) from chest({chest_entity})",
            player.value(),
            item.value()
        );
    } else {
        if script.remove_inventory(player, item, 1) == 0 {
            warn!(
                "Loot item({}) is no longer available from player({})",
                item.value(),
                player.value()
            );
            return;
        }
        chest_add_item(&mut chest.items, item, 1);
        game_log.add(format!("Stored {item_name}"));
        info!(
            "Player({}) stored item({}) in chest({chest_entity})",
            player.value(),
            item.value()
        );
    }

    let player_selected = state.windows[PLAYER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let chest_selected = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let chest_title = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or_default(|window| window.title.clone());
    state.windows[PLAYER_WINDOW] = Some(npc_inventory_window(
        &mut script,
        player,
        "Inventory".to_string(),
        false,
        true,
    ));
    state.windows[TRADER_WINDOW] = Some(chest_inventory_window(
        &mut script,
        chest_title,
        &chest.items,
    ));
    clamp_selection(&mut state.windows[PLAYER_WINDOW], player_selected);
    clamp_selection(&mut state.windows[TRADER_WINDOW], chest_selected);
}

/// Takes one item from the corpse; storing back into a corpse is not offered.
fn corpse_loot_confirm(
    state: &mut InventoryUiState,
    active: usize,
    corpse_entity: Entity,
    game_log: &mut GameLog,
    gothic_script: &ScriptResource,
) {
    if active != TRADER_WINDOW {
        return;
    }
    let Some(window) = state.windows[TRADER_WINDOW].as_ref() else {
        return;
    };
    let Some(entry) = window.items.get(window.selected) else {
        return;
    };
    let item = entry.instance_id;
    let item_name = entry.name.clone();

    let Some(corpse) = window_npc(state.windows[TRADER_WINDOW].as_ref()) else {
        return;
    };
    let Some(player) = window_npc(state.windows[PLAYER_WINDOW].as_ref()) else {
        return;
    };

    let mut script = gothic_script.lock();
    if script.remove_inventory(corpse, item, 1) == 0 {
        warn!(
            "Loot item({}) is no longer available on corpse({corpse_entity})",
            item.value()
        );
        return;
    }
    script.add_inventory(player, item, 1);
    game_log.add(format!("Took {item_name}"));
    test_log!(
        "Player({}) took item({}) from corpse({corpse_entity}) npc({})",
        player.value(),
        item.value(),
        corpse.value()
    );

    let player_selected = state.windows[PLAYER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let corpse_selected = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let corpse_title = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or_default(|window| window.title.clone());
    state.windows[PLAYER_WINDOW] = Some(npc_inventory_window(
        &mut script,
        player,
        "Inventory".to_string(),
        false,
        true,
    ));
    state.windows[TRADER_WINDOW] = Some(corpse_inventory_window(&mut script, corpse, corpse_title));
    clamp_selection(&mut state.windows[PLAYER_WINDOW], player_selected);
    clamp_selection(&mut state.windows[TRADER_WINDOW], corpse_selected);
}

fn window_npc(window: Option<&InventoryWindowState>) -> Option<InstanceId> {
    match window?.owner {
        InventoryOwner::Npc(npc) => Some(npc),
        InventoryOwner::Chest => None,
    }
}

/// Equips the selected item as the player's weapon of its kind on confirm, a
/// second confirm unequips it again. A melee and a ranged weapon can be
/// equipped at the same time, equipping again replaces the same slot. Returns
/// the items equipped afterwards.
#[allow(clippy::cognitive_complexity)]
pub(super) fn equip_selected_item(
    entry: &InventoryEntry,
    game_log: &mut GameLog,
    gothic_script: &ScriptResource,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
) -> (Option<InstanceId>, Option<InstanceId>, Option<InstanceId>) {
    let Ok(player_npc) = player_npc.single() else {
        return (None, None, None);
    };
    let player_id = player_npc.instance_id();

    let mut script = gothic_script.lock();
    let (equipped_melee, equipped_ranged, equipped_armor) =
        script.npc_state(player_id).map_or_default(|npc| {
            (
                npc.equipment.melee,
                npc.equipment.ranged,
                npc.equipment.armor,
            )
        });

    let symbol = script
        .get_name_by_id(entry.instance_id.value())
        .unwrap_or_default()
        .to_lowercase();
    if script.item_is_armor(entry.instance_id) {
        if equipped_armor == Some(entry.instance_id) {
            script.unequip_armor(player_id);
            game_log.add(format!("Removed {}", entry.name));
            info!(
                "Player({}) removed armor({})",
                player_id.value(),
                entry.instance_id.value()
            );
        } else {
            script.equip_item(player_id, entry.instance_id);
            game_log.add(format!("Equipped {}", entry.name));
            info!(
                "Player({}) equipped armor({})",
                player_id.value(),
                entry.instance_id.value()
            );
        }
        return script.npc_state(player_id).map_or_default(|npc| {
            (
                npc.equipment.melee,
                npc.equipment.ranged,
                npc.equipment.armor,
            )
        });
    }
    let Some(kind) = WeaponKind::from_symbol_name(&symbol) else {
        game_log.add(format!("{} is not a weapon or armor", entry.name));
        return (equipped_melee, equipped_ranged, equipped_armor);
    };

    let currently = match kind {
        WeaponKind::Melee => equipped_melee,
        WeaponKind::Bow | WeaponKind::Crossbow => equipped_ranged,
    };
    if currently == Some(entry.instance_id) {
        script.unequip_weapon_kind(player_id, kind);
        game_log.add(format!("Unequipped {}", entry.name));
        info!(
            "Player({}) unequipped item({})",
            player_id.value(),
            entry.instance_id.value()
        );
    } else {
        script.equip_item(player_id, entry.instance_id);
        game_log.add(format!("Equipped {}", entry.name));
        info!(
            "Player({}) equipped item({}) sheathed",
            player_id.value(),
            entry.instance_id.value()
        );
    }

    script.npc_state(player_id).map_or_default(|npc| {
        (
            npc.equipment.melee,
            npc.equipment.ranged,
            npc.equipment.armor,
        )
    })
}
