use super::*;

impl ImportCallState {
    /// Sets the weapon mode of an npc, ignored when the id is not an npc.
    pub fn set_weapon_mode(&mut self, npc: i32, mode: WeaponMode) {
        let Some(npc) = self.symbol_table.instance(npc) else {
            return;
        };
        self.npc_state_mut(npc).equipment.set_weapon_mode(mode);
    }

    /// Clears the drawn weapon mode of an npc (`AI_RemoveWeapon`), ignored when
    /// the id is not an npc.
    pub fn sheathe_weapon(&mut self, npc: i32) {
        let Some(npc) = self.symbol_table.instance(npc) else {
            return;
        };
        self.npc_state_mut(npc).equipment.sheathe_weapon();
    }

    /// Queues an overlay apply or remove for an npc.
    pub fn set_overlay_request(&mut self, npc: i32, request: OverlayRequest) {
        let Some(npc) = self.symbol_table.instance(npc) else {
            return;
        };
        self.output.send(ScriptOutput::Overlay {
            instance_id: npc,
            request,
        });
    }

    /// Queues a `AI_GoToWP` request (waypoint name string symbol id) for an npc.
    pub fn set_goto_request(&mut self, npc: i32, waypoint: i32) {
        let Some(npc) = self.symbol_table.instance(npc) else {
            return;
        };
        self.output.send(ScriptOutput::Goto {
            instance_id: npc,
            waypoint,
        });
    }

    /// Whether the npc's recorded (current/previous) routine state function
    /// equals `state`; `false` when either id is not valid.
    pub fn is_in_state(&self, npc: i32, state: i32, previous: bool) -> i32 {
        let Some(npc) = self.symbol_table.instance(npc) else {
            return 0;
        };
        let Some(state) = self.symbol_table.function(state) else {
            return 0;
        };
        let recorded = self.npc_state(npc).and_then(|instance| {
            if previous {
                instance.routine.previous_state
            } else {
                instance.routine.current_state
            }
        });
        i32::from(recorded == Some(state))
    }

    /// Instance bound to the `other` script global, `None` when it is unset or
    /// not a valid instance id.
    pub fn other_instance(&self) -> Option<InstanceId> {
        let symbol = self.well_known_symbols.other_symbol?;
        InstanceId::new(self.typed.read_symbol(symbol as u32, 0))
    }

    /// Instance bound to the `self` script global.
    pub fn self_instance(&self) -> Option<InstanceId> {
        let symbol = self.well_known_symbols.self_symbol?;
        InstanceId::new(self.typed.read_symbol(symbol as u32, 0))
    }

    /// Binds an instance to the `other` script global.
    pub fn set_other(&mut self, instance: InstanceId) {
        let Some(symbol) = self.well_known_symbols.other_symbol else {
            return;
        };
        self.typed.write_symbol(symbol as u32, 0, instance.value());
    }

    /// Clears the `other` script global.
    pub fn clear_other(&mut self) {
        let Some(symbol) = self.well_known_symbols.other_symbol else {
            return;
        };
        self.typed.write_symbol(symbol as u32, 0, 0);
    }
}
