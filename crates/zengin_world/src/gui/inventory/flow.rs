//! One-shot flows for inventory and trade operations: the flow builds window
//! snapshots and moves items on the worker, the ECS applies the result.

use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;

use crate::gui::GameLog;
use crate::{GameChest, InstanceId, ItemObjectId, ItemSymbolId};

use super::state::{
    InventoryEntry, InventoryMode, InventoryUiState, InventoryWindowState, LootSource,
    PLAYER_WINDOW, TRADER_WINDOW,
};

/// Inventory operations handled by a one-shot flow.
pub enum InventoryRequest {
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
    Use {
        player: InstanceId,
        entry: InventoryEntry,
        player_selected: usize,
    },
}

pub enum InventoryResult {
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
    /// Queues one result for the ECS.
    pub fn send(&self, result: InventoryResult) {
        self.results
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(result);
    }

    /// Drains the queued results.
    pub fn take(&self) -> Vec<InventoryResult> {
        std::mem::take(&mut *self.results.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Equipped melee, ranged and armor instances of the player window.
pub type EquippedInstances = (
    Option<ItemObjectId>,
    Option<ItemObjectId>,
    Option<ItemObjectId>,
);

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
