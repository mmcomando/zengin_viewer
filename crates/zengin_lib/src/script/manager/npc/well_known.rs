use super::*;

impl crate::script::manager::ScriptManager {
    pub fn set_instance(&mut self, instance_index: InstanceId) {
        let guest = self.instance.mmcomando_zengine_scripts_manage();
        guest
            .call_set_instance(&mut self.store, instance_index.value())
            .unwrap();
    }


    /// Binds the given instance as `self` for subsequent script calls
    pub fn set_self(&mut self, instance_index: InstanceId) {
        self.write_well_known("self", instance_index);
        let guest = self.instance.mmcomando_zengine_scripts_manage();
        guest
            .call_set_self(&mut self.store, instance_index.value())
            .unwrap();
    }


    /// Binds the given instance as `other` for subsequent script calls
    pub fn set_other(&mut self, instance_index: InstanceId) {
        self.write_well_known("other", instance_index);
    }


    /// Clears the `other` global for subsequent script calls.
    pub fn clear_other(&mut self) {
        self.write_well_known_value("other", 0);
    }


    /// Binds the `other` global of a state hook call, clearing it when the state
    /// has no partner.
    pub fn set_state_other(&mut self, other: Option<InstanceId>) {
        match other {
            Some(other) => self.set_other(other),
            None => self.clear_other(),
        }
    }


    /// Binds the given instance as `victim` for subsequent script calls, `None`
    /// clears it.
    pub fn set_victim(&mut self, instance_index: Option<InstanceId>) {
        self.write_well_known_value("victim", instance_index.map_or(0, InstanceId::value));
    }


    /// Writes a well known instance variable into the host symbol store, the
    /// guest export only updates its cached instance id used by
    /// `SetInstance(self)`.
    pub fn write_well_known(&mut self, name: &str, instance_index: InstanceId) {
        self.write_well_known_value(name, instance_index.value());
    }


    fn write_well_known_value(&mut self, name: &str, value: i32) {
        let well_known = self.store.data().well_known_symbols;
        let symbol = match name {
            "self" => well_known.self_symbol,
            "other" => well_known.other_symbol,
            "victim" => well_known.victim_symbol,
            "item" => well_known.item_symbol,
            "hero" => well_known.hero_symbol,
            _ => None,
        };
        let Some(symbol) = symbol else {
            return;
        };
        self.store
            .data_mut()
            .typed
            .write_symbol(symbol as u32, 0, value);
    }

}
