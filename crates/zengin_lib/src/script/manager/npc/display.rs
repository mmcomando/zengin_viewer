use super::*;
use crate::script::symbol_id::ItemObjectId;

impl crate::script::manager::ScriptManager {
    /// Display name of an npc from its `C_NPC` `name` member, `None` when the
    /// instance has no data or the name string is unset.
    pub fn npc_display_name(&mut self, npc: InstanceId) -> Option<String> {
        let name = self.npc_data(npc.value() as u32)?.name;
        self.string_by_id(name.map(StringId::value))
    }

    /// Display name of an item from its `C_ITEM` `name` member, `None` when
    /// the instance has no data or the name string is unset. Item symbols and
    /// world item objects resolve to the item type object first.
    pub fn item_display_name(&mut self, item: InstanceId) -> Option<String> {
        let item = self
            .item_type_object(item)
            .map_or(item, ItemObjectId::instance);
        let name = self.item_data(item.value() as u32)?.name;
        self.string_by_id(name.map(StringId::value))
    }

    /// Name of an item for the game log: localized `C_ITEM.name`, warn and the
    /// raw instance id when the item has no name data.
    pub fn item_log_name(&mut self, item: InstanceId) -> String {
        if let Some(name) = self.item_display_name(item) {
            return name;
        }
        warn!(
            "Item({}) has no C_ITEM.name, displaying the raw instance id",
            item.value()
        );
        item.value().to_string()
    }

    /// Display stats of an item instance for the inventory info panel. Item
    /// symbols and world item objects resolve to the item type object first.
    pub fn item_display_data(&mut self, item: InstanceId) -> ItemDisplayData {
        let item = self
            .item_type_object(item)
            .map_or(item, ItemObjectId::instance);
        let Some(info) = self.item_data(item.value() as u32) else {
            return ItemDisplayData::default();
        };
        let requirements = info
            .cond_atr
            .into_iter()
            .zip(info.cond_value)
            .filter_map(|(attribute, value)| {
                let name = attribute_display_name(attribute)?;
                Some((name, value))
            })
            .collect();
        let info_lines = info
            .text
            .into_iter()
            .zip(info.count)
            .filter_map(|(text, count)| {
                let text = self.string_by_id(text.map(StringId::value))?;
                Some((text, count))
            })
            .collect();
        ItemDisplayData {
            damage_total: info.damage_total,
            value: info.value,
            description: self.string_by_id(info.description.map(StringId::value)),
            requirements,
            info_lines,
        }
    }

    /// `C_Npc.fight_tactic`, the `FAI_*` fighter tactic table index. `None` when
    /// the instance has no typed `C_Npc` data.
    pub fn npc_fight_tactic(&self, npc: InstanceId) -> Option<i32> {
        Some(self.npc_data(npc.value() as u32)?.fight_tactic)
    }
}
