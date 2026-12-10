use super::*;
use crate::{ItemObjectId, NpcObjectId};

impl crate::manager::ScriptManager {
    pub fn npc_data(&self, instance: u32) -> Option<Npc> {
        self.store.data().typed.npc(instance)
    }

    pub fn item_data(&self, instance: u32) -> Option<Item> {
        self.store.data().typed.item(instance)
    }

    /// Shared handle of an npc instance, created on demand. The typed `C_Npc`
    /// record comes from the registry, the runtime state from the loaded state.
    pub fn npc_handle(&mut self, instance: InstanceId) -> Option<NpcHandle> {
        let object_id = NpcObjectId::from_instance(instance)?;
        let Some(typed) = self
            .store
            .data()
            .typed
            .instance(instance.value() as u32)
            .and_then(daedalus_typed::TypedInstance::npc)
            .cloned()
        else {
            warn!("No typed C_Npc data for instance({})", instance.value());
            return None;
        };
        let runtime = self
            .store
            .data_mut()
            .loaded_state
            .npc_instances
            .entry(object_id)
            .or_default()
            .clone();
        Some(NpcHandle::new(object_id, typed, runtime))
    }

    /// Handles of every npc instance currently known to the script.
    pub fn npc_handles(&mut self) -> Vec<NpcHandle> {
        let ids: Vec<NpcObjectId> = self
            .store
            .data()
            .loaded_state
            .npc_instances
            .keys()
            .copied()
            .collect();
        ids.into_iter()
            .filter_map(|id| self.npc_handle(id.instance()))
            .collect()
    }

    /// Shared handle of an item instance, created on demand.
    pub fn item_handle(&mut self, instance: InstanceId) -> Option<ItemHandle> {
        let object_id = ItemObjectId::from_instance(instance)?;
        let Some(typed) = self
            .store
            .data()
            .typed
            .instance(instance.value() as u32)
            .and_then(daedalus_typed::TypedInstance::item)
            .cloned()
        else {
            warn!("No typed C_Item data for instance({})", instance.value());
            return None;
        };
        let runtime = self
            .store
            .data_mut()
            .loaded_state
            .items_instances
            .entry(instance)
            .or_default()
            .clone();
        Some(ItemHandle::new(object_id, typed, runtime))
    }

    /// Handles of every item instance currently known to the script.
    pub fn item_handles(&mut self) -> Vec<ItemHandle> {
        let ids: Vec<InstanceId> = self
            .store
            .data()
            .loaded_state
            .items_instances
            .keys()
            .copied()
            .collect();
        ids.into_iter()
            .filter_map(|instance| self.item_handle(instance))
            .collect()
    }

    /// Re-resolves the runtime visual strings of an item from its typed
    /// `C_Item` record. Used after a script edit; does not mark the item again.
    pub fn refresh_item_runtime(&mut self, item: InstanceId) {
        let Some(data) = self.item_data(item.value() as u32) else {
            return;
        };
        let visual = data
            .visual
            .and_then(|id| self.string_by_id(Some(id.value())))
            .unwrap_or_default();
        let visual_change = data
            .visual_change
            .and_then(|id| self.string_by_id(Some(id.value())));
        let display_name = data.name.and_then(|id| self.string_by_id(Some(id.value())));
        let state = self
            .store
            .data_mut()
            .loaded_state
            .items_instances
            .entry(item)
            .or_default()
            .clone();
        let mut state = state.write().unwrap_or_else(PoisonError::into_inner);
        state.visual = visual;
        state.visual_change = visual_change;
        state.display_name = display_name.unwrap_or_else(|| state.name.clone());
    }

    /// Hitpoints and hitpoints max of an npc, read from the typed `C_Npc` model
    /// (`ATR_HITPOINTS` and `ATR_HITPOINTS_MAX`), `None` when the id is not an
    /// npc instance.
    #[cfg(test)]
    pub fn hitpoints(&mut self, npc: InstanceId) -> Option<(i32, i32)> {
        let npc = self.npc_data(npc.value() as u32)?;
        Some((npc.hitpoints, npc.hitpoints_max))
    }

    /// Changes the hitpoints of an npc by `delta` (damage is negative),
    /// clamped to `0..=hitpoints_max`. Leaves the change queued for the ECS
    /// bridge. Returns the new hitpoints, `None` when the npc has no typed
    /// instance data.
    pub fn change_hitpoints(&mut self, npc: InstanceId, delta: i32) -> Option<i32> {
        let handle = self.npc_handle(npc)?.typed().clone();
        let changed = {
            let mut data = handle.write().unwrap_or_else(PoisonError::into_inner);
            let changed = (data.hitpoints + delta).clamp(0, data.hitpoints_max);
            data.hitpoints = changed;
            changed
        };
        self.mark_npc_runtime_changed(npc);
        Some(changed)
    }

    /// Sets or clears the knocked out flag of an npc and queues an npc change
    /// for the ECS bridge.
    pub fn set_knocked_out(&mut self, npc: InstanceId, knocked_out: bool) {
        if self.npc_state(npc).is_none() {
            return;
        }
        self.npc_state_mut(npc).live.knocked_out = knocked_out;
    }

    fn mark_npc_runtime_changed(&mut self, npc: InstanceId) {
        if self.pending_changes().npc_changed.insert(npc) {
            self.output().signals().mark_npc_changed();
        }
    }

    pub fn get_item_visual(&mut self, symbol_id: SymbolId) -> Option<String> {
        let visual = self.item_data(symbol_id.value() as u32)?.visual;
        self.string_by_id(visual.map(StringId::value))
    }

    pub fn get_item_visual_change(&mut self, symbol_id: SymbolId) -> Option<String> {
        let visual = self.item_data(symbol_id.value() as u32)?.visual_change;
        self.string_by_id(visual.map(StringId::value))
    }
}
