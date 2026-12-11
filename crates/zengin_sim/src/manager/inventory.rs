use tracing::{debug, info, warn};

use daedalus_typed::{ITEM_KAT_FOOD, ITEM_KAT_POTIONS};

use crate::state::{ITEM_MAINFLAG_ARMOR, WeaponKind, WeaponMode};
use crate::{InstanceId, ItemObjectId};

impl super::ScriptManager {
    pub fn add_inventory(&mut self, npc: InstanceId, item: InstanceId, count: i32) {
        let Some(item) = self.item_type_object(item) else {
            return;
        };
        self.npc_state_mut(npc).inventory.create(item, count);
    }

    /// Removes up to `count` of `item` from an npc's inventory, returns how
    /// many were actually removed.
    pub fn remove_inventory(&mut self, npc: InstanceId, item: InstanceId, count: i32) -> i32 {
        let Some(item) = self.item_type_object(item) else {
            return 0;
        };
        self.npc_state_mut(npc).inventory.remove(item, count)
    }

    /// Equips an item as the npc's armor or melee/ranged weapon depending on
    /// the item data (`EquipItem` semantics). Equipping the same slot again
    /// replaces the item.
    pub fn equip_item(&mut self, npc: InstanceId, item: InstanceId) {
        let Some(item) = self.item_type_object(item) else {
            return;
        };
        let mainflag = self
            .item_data(item.value() as u32)
            .map_or(0, |data| data.mainflag);
        if mainflag & ITEM_MAINFLAG_ARMOR != 0 {
            self.store.data_mut().set_npc_armor(npc, Some(item));
            return;
        }
        let kind = self
            .instance_symbol_name(item.instance())
            .as_deref()
            .and_then(WeaponKind::from_symbol_name);
        let Some(kind) = kind else {
            warn!(
                "Cannot equip item({}) on npc({}): not a known weapon or armor item",
                item.value(),
                npc.value()
            );
            return;
        };
        {
            let mut instance = self.npc_state_mut(npc);
            match kind {
                WeaponKind::Melee => instance.equipment.melee = Some(item),
                WeaponKind::Bow | WeaponKind::Crossbow => instance.equipment.ranged = Some(item),
            }
        }
    }

    /// Runs the item's `on_state[0]` use function with `npc` bound as `self` and
    /// consumes one item when it is food or a potion. Returns the item's
    /// `scemename` on success (`None` when the item has no use function or the
    /// call fails); the scheme is empty when the item has no pose.
    pub fn use_inventory_item(&mut self, npc: InstanceId, item: InstanceId) -> Option<String> {
        let Some(item) = self.item_type_object(item) else {
            return None;
        };
        let Some(data) = self.item_data(item.value() as u32) else {
            return None;
        };
        let Some(function) = data.on_state[0] else {
            return None;
        };
        let consumable = data.mainflag & (ITEM_KAT_FOOD | ITEM_KAT_POTIONS) != 0;
        let scheme = data
            .scemename
            .and_then(|id| self.string_by_id(Some(id.value())))
            .unwrap_or_default();
        self.set_self(npc);
        self.set_instance(npc);
        if let Err(err) = self.try_call_function(function) {
            warn!(
                "item({}) use function({}) failed: {err:?}",
                item.value(),
                function.value()
            );
            return None;
        }
        if consumable {
            self.remove_inventory(npc, item.instance(), 1);
        }
        Some(scheme)
    }

    /// Whether the item is armor (`C_Item.mainflag` armor category).
    pub fn item_is_armor(&self, item: InstanceId) -> bool {
        let Some(item) = self.item_type_handle(item) else {
            return false;
        };
        self.item_data(item.value() as u32)
            .is_some_and(|data| data.mainflag & ITEM_MAINFLAG_ARMOR != 0)
    }

    /// Removes the npc's armor and its protection.
    pub fn unequip_armor(&mut self, npc: InstanceId) {
        self.store.data_mut().set_npc_armor(npc, None);
    }

    /// Draws the npc's weapon into the hand (`Npc_SetToFightMode` semantics).
    /// `ranged` selects the ranged weapon, otherwise the melee one is drawn.
    pub fn draw_weapon(&mut self, npc: InstanceId, ranged: bool) {
        let mode = if ranged {
            WeaponMode::Ranged
        } else {
            WeaponMode::Melee
        };
        let equipped = self.npc_state(npc).map(|npc| {
            if ranged {
                npc.equipment.ranged.is_some()
            } else {
                npc.equipment.melee.is_some()
            }
        });
        if equipped != Some(true) {
            warn!(
                "Cannot draw {} weapon of npc({}): nothing equipped",
                if ranged { "ranged" } else { "melee" },
                npc.value()
            );
            return;
        }
        self.npc_state_mut(npc).equipment.set_weapon_mode(mode);
    }

    /// Draws the melee weapon when the npc has one and it is not drawn yet.
    pub fn draw_melee_weapon_if_armed(&mut self, npc: InstanceId) {
        let (has_melee, mode) = self.npc_state(npc).map_or((false, None), |npc| {
            (npc.equipment.melee.is_some(), npc.equipment.weapon_mode)
        });
        if !has_melee {
            debug!(
                "npc({}) has no melee weapon, attacking unarmed",
                npc.value()
            );
            return;
        }
        if mode == Some(WeaponMode::Melee) {
            return;
        }
        info!(
            "npc({}) drawing its melee weapon for the attack",
            npc.value()
        );
        self.draw_weapon(npc, false);
    }

    /// Sheathes the drawn weapon (`AI_RemoveWeapon` semantics), leaving no
    /// active fight mode. The weapon stays equipped.
    #[allow(dead_code)] // used by the draw/sheathe weapon inputs
    pub fn sheathe_weapon(&mut self, npc: InstanceId) {
        self.npc_state_mut(npc).equipment.sheathe_weapon();
    }

    /// Unequips the npc's weapon of the given kind, sheathing it when it was
    /// drawn.
    pub fn unequip_weapon_kind(&mut self, npc: InstanceId, kind: WeaponKind) {
        let drawn_kind_matches = {
            let mut instance = self.npc_state_mut(npc);
            match kind {
                WeaponKind::Melee => instance.equipment.melee = None,
                WeaponKind::Bow | WeaponKind::Crossbow => instance.equipment.ranged = None,
            }
            match instance.equipment.weapon_mode {
                Some(WeaponMode::Melee) => kind == WeaponKind::Melee,
                Some(WeaponMode::Ranged) => kind.is_ranged(),
                _ => false,
            }
        };
        if drawn_kind_matches {
            self.sheathe_weapon(npc);
        }
    }

    /// Unequips all of the npc's weapons and sheathes them (`AI_UnEquipWeapons`
    /// semantics).
    #[allow(dead_code)] // no ECS caller yet, the host import uses the same helper
    pub fn unequip_item(&mut self, npc: InstanceId) {
        self.npc_state_mut(npc).equipment.unequip_weapons();
    }

    /// Contents of an npc's inventory as `(item, count)` pairs, empty when the
    /// npc has no inventory.
    pub fn inventory(&self, npc: InstanceId) -> Vec<(ItemObjectId, i32)> {
        self.npc_state(npc)
            .map_or_default(|npc| npc.inventory.items())
    }
}
