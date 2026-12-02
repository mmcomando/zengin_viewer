//! One-shot flows for inventory and trade operations: the flow builds window
//! snapshots and moves items on the worker, the ECS applies the result.

use std::sync::{Arc, Mutex, PoisonError};

use bevy::log::warn;
use bevy::prelude::*;

use dev_util::test_log;

use crate::gui::GameLog;
use crate::script::async_runtime::{ScriptFlowRuntime, ScriptRuntimeContext};
use crate::script::worker::ScriptCallError;
use crate::{GameChest, InstanceId, ItemObjectId, ItemSymbolId, WeaponKind};

use super::data::{
    chest_add_item, chest_inventory_window, chest_remove_item, corpse_inventory_window,
    npc_inventory_window, resolve_gold_item,
};
use super::state::{
    InventoryEntry, InventoryMode, InventoryUiState, InventoryWindowState, LootSource,
    PLAYER_WINDOW, TRADER_WINDOW,
};

/// Inventory operations handled by a one-shot flow.
pub(super) enum InventoryRequest {
    OpenPlayer {
        player: InstanceId,
    },
    OpenTrade {
        player: InstanceId,
        trader: InstanceId,
    },
    OpenChestLoot {
        player: InstanceId,
        chest: Entity,
        items: Vec<(ItemSymbolId, i32)>,
        focus_name: String,
    },
    OpenCorpseLoot {
        player: InstanceId,
        corpse_entity: Entity,
        corpse: InstanceId,
    },
    Trade {
        player: InstanceId,
        trader: InstanceId,
        item: InstanceId,
        item_name: String,
        price: i32,
        buying: bool,
        gold_item: Option<InstanceId>,
        player_selected: usize,
        trader_selected: usize,
        trader_title: String,
    },
    ChestLoot {
        player: InstanceId,
        chest: Entity,
        items: Vec<(ItemSymbolId, i32)>,
        item: InstanceId,
        item_name: String,
        taking: bool,
        player_selected: usize,
        chest_selected: usize,
        chest_title: String,
    },
    CorpseLoot {
        player: InstanceId,
        corpse_entity: Entity,
        corpse: InstanceId,
        item: InstanceId,
        item_name: String,
        player_selected: usize,
        corpse_selected: usize,
        corpse_title: String,
    },
    Equip {
        player: InstanceId,
        entry: InventoryEntry,
    },
}

pub(super) enum InventoryResult {
    Opened {
        mode: InventoryMode,
        player: InventoryWindowState,
        other: Option<InventoryWindowState>,
        gold_item: Option<InstanceId>,
        source: Option<LootSource>,
    },
    Updated {
        player: Option<InventoryWindowState>,
        other: Option<InventoryWindowState>,
        chest: Option<(Entity, Vec<(ItemSymbolId, i32)>)>,
        equipped: Option<EquippedInstances>,
        log: Option<String>,
    },
}

/// Results produced by inventory flows, drained by the ECS.
#[derive(Resource, Clone, Default)]
pub struct InventoryFlowChannel {
    results: Arc<Mutex<Vec<InventoryResult>>>,
}

impl InventoryFlowChannel {
    fn send(&self, result: InventoryResult) {
        self.results
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(result);
    }

    fn take(&self) -> Vec<InventoryResult> {
        std::mem::take(&mut *self.results.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Spawns one inventory flow task.
pub(super) fn spawn(
    runtime: &ScriptFlowRuntime,
    channel: &InventoryFlowChannel,
    request: InventoryRequest,
) {
    runtime.spawn_task(inventory_flow(runtime.context(), channel.clone(), request));
}

async fn inventory_flow(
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
                        // Chest contents are keyed by the item source symbol, the
                        // player inventory by the item type object.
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
        InventoryRequest::Equip { player, entry } => {
            let (equipped, log) = context
                .worker()
                .submit(move |script| equip_item(script, player, &entry))
                .await?;
            channel.send(InventoryResult::Updated {
                player: None,
                other: None,
                chest: None,
                equipped: Some(equipped),
                log,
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

/// Applies finished inventory flows to the UI state, chest data and game log.
pub(super) fn apply_inventory_results(
    channel: Res<InventoryFlowChannel>,
    mut state: ResMut<InventoryUiState>,
    mut game_log: ResMut<GameLog>,
    mut chests: Query<&mut GameChest>,
) {
    for result in channel.take() {
        state.pending = state.pending.saturating_sub(1);
        match result {
            InventoryResult::Opened {
                mode,
                player,
                other,
                gold_item,
                source,
            } => {
                state.windows[PLAYER_WINDOW] = Some(player);
                state.windows[TRADER_WINDOW] = other;
                state.mode = mode;
                state.active_window = if mode == InventoryMode::Player {
                    PLAYER_WINDOW
                } else {
                    TRADER_WINDOW
                };
                state.gold_item = gold_item;
                state.loot_source = source;
                state.lockpick = None;
                state.open = true;
            }
            InventoryResult::Updated {
                player,
                other,
                chest,
                equipped,
                log,
            } => {
                if let Some(player) = player {
                    state.windows[PLAYER_WINDOW] = Some(player);
                }
                if let Some(other) = other {
                    state.windows[TRADER_WINDOW] = Some(other);
                }
                if let Some((entity, items)) = chest
                    && let Ok(mut chest) = chests.get_mut(entity)
                {
                    chest.items = items;
                }
                if let Some((melee, ranged, armor)) = equipped
                    && let Some(window) = state.windows[PLAYER_WINDOW].as_mut()
                {
                    window.equipped_melee = melee;
                    window.equipped_ranged = ranged;
                    window.equipped_armor = armor;
                }
                if let Some(log) = log {
                    game_log.add(log);
                }
            }
        }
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

/// Equips or unequips `entry` and returns the equipped instances plus the log
/// line, matching the old inventory confirm behaviour.
fn equip_item(
    script: &mut crate::ScriptManager,
    player: InstanceId,
    entry: &InventoryEntry,
) -> (EquippedInstances, Option<String>) {
    let equipped = |script: &mut crate::ScriptManager| {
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
