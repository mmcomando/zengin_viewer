//! Inventory of one npc: item type object id to count, with the modification
//! operations the script host imports and the ECS-side managers need.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::symbol_id::ItemObjectId;

/// Items owned by one npc, keyed by the item type object.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Inventory {
    items: HashMap<ItemObjectId, i32>,
}

impl Inventory {
    /// Count of `item` in the inventory, `0` when absent.
    pub fn count(&self, item: ItemObjectId) -> i32 {
        self.items.get(&item).copied().unwrap_or(0)
    }

    /// Contents as `(item, count)` pairs.
    pub fn items(&self) -> Vec<(ItemObjectId, i32)> {
        self.items
            .iter()
            .map(|(item, count)| (*item, *count))
            .collect()
    }

    /// Adds `count` of `item`.
    pub fn create(&mut self, item: ItemObjectId, count: i32) {
        if count <= 0 {
            return;
        }
        *self.items.entry(item).or_insert(0) += count;
    }

    /// Removes the whole stack of `item`.
    pub fn take(&mut self, item: ItemObjectId) -> i32 {
        self.items.remove(&item).unwrap_or(0)
    }

    /// Removes up to `amount` of `item`.
    pub fn remove(&mut self, item: ItemObjectId, amount: i32) -> i32 {
        if amount < 1 {
            return 0;
        }
        let Some(count) = self.items.get_mut(&item) else {
            return 0;
        };
        let removed = (*count).min(amount);
        *count -= removed;
        if *count <= 0 {
            self.items.remove(&item);
        }
        removed
    }
}
