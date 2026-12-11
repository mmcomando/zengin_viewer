//! Inventory, trade and loot flows; the script snapshot of each window.

use bevy::log::warn;
use dev_util::test_log;
use zengin_protocol::{InstanceId, ItemObjectId, ItemSymbolId, SimEffect, StringCanon, WeaponKind};
use zengin_sim::ScriptCallError;
use zengin_world::{
    InventoryEntry, InventoryFlowChannel, InventoryMode, InventoryRequest, InventoryResult,
    InventoryWindowState, LootSource,
};

use crate::inventory_data::{
    chest_add_item, chest_inventory_window, chest_remove_item, corpse_inventory_window,
    npc_inventory_window, resolve_gold_item,
};
use crate::script::async_runtime::ScriptRuntimeContext;

/// Runs one inventory operation flow and reports its result.
pub(crate) async fn inventory_flow(
    context: ScriptRuntimeContext,
    channel: InventoryFlowChannel,
    request: InventoryRequest,
) -> Result<(), ScriptCallError> {
    match request {
        InventoryRequest::OpenPlayer { player } => {
            let window = context
                .worker()
                .submit(move |script| {
                    npc_inventory_window(script, player, "Inventory".to_string(), false, false)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Player,
                player: window,
                other: None,
                gold_item: None,
                source: None,
            });
        }
        InventoryRequest::OpenTrade { player, trader } => {
            let (player_window, trader_window, gold_item) = context
                .worker()
                .submit(move |script| {
                    let trader_title = script
                        .npc_display_name(trader)
                        .unwrap_or_else(|| script.call_get_name_instance(trader));
                    let player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), true, true);
                    let trader_window =
                        npc_inventory_window(script, trader, trader_title, true, true);
                    let gold_item = resolve_gold_item(script, player, trader);
                    (player_window, trader_window, gold_item)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Trade,
                player: player_window,
                other: Some(trader_window),
                gold_item,
                source: None,
            });
        }
        InventoryRequest::OpenChestLoot {
            player,
            chest,
            items,
            focus_name,
        } => {
            let (player_window, chest_window) = context
                .worker()
                .submit(move |script| {
                    let title = script.mob_focus_name(&focus_name);
                    let player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let chest_window = chest_inventory_window(script, title, &items);
                    (player_window, chest_window)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Loot,
                player: player_window,
                other: Some(chest_window),
                gold_item: None,
                source: Some(LootSource::Chest(chest)),
            });
        }
        InventoryRequest::OpenCorpseLoot {
            player,
            corpse_entity,
            corpse,
        } => {
            let (player_window, corpse_window) = context
                .worker()
                .submit(move |script| {
                    let title = script
                        .npc_display_name(corpse)
                        .unwrap_or_else(|| script.call_get_name_instance(corpse));
                    let player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let corpse_window = corpse_inventory_window(script, corpse, title);
                    (player_window, corpse_window)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Loot,
                player: player_window,
                other: Some(corpse_window),
                gold_item: None,
                source: Some(LootSource::Corpse(corpse_entity)),
            });
        }
        InventoryRequest::Trade {
            player,
            trader,
            item,
            item_name,
            price,
            buying,
            gold_item,
            player_selected,
            trader_selected,
            trader_title,
        } => {
            let result = context
                .worker()
                .submit(move |script| {
                    let (from, to) = if buying {
                        (trader, player)
                    } else {
                        (player, trader)
                    };
                    if script.remove_inventory(from, item, 1) == 0 {
                        return None;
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
                    let mut player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), true, true);
                    let mut trader_window =
                        npc_inventory_window(script, trader, trader_title, true, true);
                    clamp_window(&mut player_window, player_selected);
                    clamp_window(&mut trader_window, trader_selected);
                    let log = if buying {
                        format!("Bought {item_name} for {price} gold")
                    } else {
                        format!("Sold {item_name} for {price} gold")
                    };
                    Some((player_window, trader_window, log))
                })
                .await?;
            let Some((player_window, trader_window, log)) = result else {
                warn!("Trade item({}) is no longer available", item.value());
                channel.send(no_change());
                return Ok(());
            };
            channel.send(InventoryResult::Updated {
                player: Some(player_window),
                other: Some(trader_window),
                chest: None,
                equipped: None,
                log: Some(log),
            });
        }
        InventoryRequest::ChestLoot {
            player,
            chest,
            mut items,
            item,
            item_name,
            taking,
            player_selected,
            chest_selected,
            chest_title,
        } => {
            let result = context
                .worker()
                .submit(move |script| {
                    let log = if taking {
                        let chest_item = ItemSymbolId::new(item.value())?;
                        if chest_remove_item(&mut items, chest_item, 1) == 0 {
                            return None;
                        }
                        script.add_inventory(player, item, 1);
                        format!("Took {item_name}")
                    } else {
                        if script.remove_inventory(player, item, 1) == 0 {
                            return None;
                        }
                        let chest_item = script.item_source_symbol(item)?;
                        chest_add_item(&mut items, chest_item, 1);
                        format!("Stored {item_name}")
                    };
                    let mut player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let mut chest_window = chest_inventory_window(script, chest_title, &items);
                    clamp_window(&mut player_window, player_selected);
                    clamp_window(&mut chest_window, chest_selected);
                    Some((player_window, chest_window, items, log))
                })
                .await?;
            let Some((player_window, chest_window, items, log)) = result else {
                warn!(
                    "Loot item({}) is no longer available in chest({chest})",
                    item.value()
                );
                channel.send(no_change());
                return Ok(());
            };
            channel.send(InventoryResult::Updated {
                player: Some(player_window),
                other: Some(chest_window),
                chest: Some((chest, items)),
                equipped: None,
                log: Some(log),
            });
        }
        InventoryRequest::CorpseLoot {
            player,
            corpse_entity,
            corpse,
            item,
            item_name,
            player_selected,
            corpse_selected,
            corpse_title,
        } => {
            let result = context
                .worker()
                .submit(move |script| {
                    if script.remove_inventory(corpse, item, 1) == 0 {
                        return None;
                    }
                    script.add_inventory(player, item, 1);
                    test_log!(
                        "Player({}) took item({}) from corpse({corpse_entity}) npc({})",
                        player.value(),
                        item.value(),
                        corpse.value()
                    );
                    let mut player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let mut corpse_window = corpse_inventory_window(script, corpse, corpse_title);
                    clamp_window(&mut player_window, player_selected);
                    clamp_window(&mut corpse_window, corpse_selected);
                    Some((player_window, corpse_window, format!("Took {item_name}")))
                })
                .await?;
            let Some((player_window, corpse_window, log)) = result else {
                warn!(
                    "Loot item({}) is no longer available on corpse",
                    item.value()
                );
                channel.send(no_change());
                return Ok(());
            };
            channel.send(InventoryResult::Updated {
                player: Some(player_window),
                other: Some(corpse_window),
                chest: None,
                equipped: None,
                log: Some(log),
            });
        }
        InventoryRequest::Use {
            player,
            entry,
            player_selected,
        } => {
            let result = context
                .worker()
                .submit(move |script| use_inventory_item(script, player, &entry, player_selected))
                .await?;
            if let Some((item, scheme)) = result.animation
                && !scheme.is_empty()
            {
                context.send_effect(SimEffect::ItemUse {
                    player,
                    item,
                    scheme: StringCanon::new(&scheme),
                });
            }
            channel.send(InventoryResult::Updated {
                player: result.player_window,
                other: None,
                chest: None,
                equipped: result.equipped,
                log: result.log,
            });
        }
    }
    Ok(())
}

fn no_change() -> InventoryResult {
    InventoryResult::Updated {
        player: None,
        other: None,
        chest: None,
        equipped: None,
        log: None,
    }
}

fn clamp_window(window: &mut InventoryWindowState, selected: usize) {
    window.selected = selected.min(window.items.len().saturating_sub(1));
}

type EquippedInstances = (
    Option<ItemObjectId>,
    Option<ItemObjectId>,
    Option<ItemObjectId>,
);

struct ItemUseResult {
    player_window: Option<InventoryWindowState>,
    equipped: Option<EquippedInstances>,
    log: Option<String>,
    animation: Option<(InstanceId, String)>,
}

fn use_inventory_item(
    script: &mut zengin_sim::manager::ScriptManager,
    player: InstanceId,
    entry: &InventoryEntry,
    player_selected: usize,
) -> ItemUseResult {
    let symbol = script
        .get_name_by_id(entry.instance_id.value())
        .unwrap_or_default()
        .to_lowercase();
    let equipable =
        script.item_is_armor(entry.instance_id) || WeaponKind::from_symbol_name(&symbol).is_some();
    if equipable {
        let (equipped, log) = equip_item(script, player, entry);
        return ItemUseResult {
            player_window: None,
            equipped: Some(equipped),
            log,
            animation: None,
        };
    }
    let Some(scheme) = script.use_inventory_item(player, entry.instance_id) else {
        return ItemUseResult {
            player_window: None,
            equipped: None,
            log: Some(format!("{} cannot be used", entry.name)),
            animation: None,
        };
    };
    let mut window = npc_inventory_window(script, player, "Inventory".to_string(), false, false);
    clamp_window(&mut window, player_selected);
    let remaining = window
        .items
        .iter()
        .find(|item| item.instance_id == entry.instance_id)
        .map_or(0, |item| item.count);
    test_log!(
        "Player({}) used item({}) {} remaining({remaining})",
        player.value(),
        entry.instance_id.value(),
        entry.name
    );
    ItemUseResult {
        player_window: Some(window),
        equipped: None,
        log: Some(format!("Used {}", entry.name)),
        animation: Some((entry.instance_id, scheme)),
    }
}

fn equip_item(
    script: &mut zengin_sim::manager::ScriptManager,
    player: InstanceId,
    entry: &InventoryEntry,
) -> (EquippedInstances, Option<String>) {
    let equipped = |script: &mut zengin_sim::manager::ScriptManager| {
        script.npc_state(player).map_or_default(|npc| {
            (
                npc.equipment.melee,
                npc.equipment.ranged,
                npc.equipment.armor,
            )
        })
    };
    let (melee, ranged, armor) = equipped(script);
    let symbol = script
        .get_name_by_id(entry.instance_id.value())
        .unwrap_or_default()
        .to_lowercase();
    if script.item_is_armor(entry.instance_id) {
        if armor == ItemObjectId::from_instance(entry.instance_id) {
            script.unequip_armor(player);
            return (equipped(script), Some(format!("Removed {}", entry.name)));
        }
        script.equip_item(player, entry.instance_id);
        return (equipped(script), Some(format!("Equipped {}", entry.name)));
    }
    let Some(kind) = WeaponKind::from_symbol_name(&symbol) else {
        return (
            (melee, ranged, armor),
            Some(format!("{} is not a weapon or armor", entry.name)),
        );
    };
    let currently = match kind {
        WeaponKind::Melee => melee,
        WeaponKind::Bow | WeaponKind::Crossbow => ranged,
    };
    if currently == ItemObjectId::from_instance(entry.instance_id) {
        script.unequip_weapon_kind(player, kind);
        return (equipped(script), Some(format!("Unequipped {}", entry.name)));
    }
    script.equip_item(player, entry.instance_id);
    (equipped(script), Some(format!("Equipped {}", entry.name)))
}
