use super::*;

impl crate::manager::ScriptManager {
    /// Clears the npc's routine entries, points `C_Npc.daily_routine` at the
    /// `Rtn_{name}_{npcId}` function and runs it, which re-fills the entries via
    /// `TA_Min` (`Npc_ExchangeRoutine`).
    /// The suffix is the `C_Npc.id` member, not the instance symbol id, and
    /// script symbol names are stored lowercased.
    #[allow(clippy::cognitive_complexity)]
    pub fn exchange_routine(&mut self, npc: InstanceId, routine_name: &str) {
        let Some(npc_id) = self.npc_data(npc.value() as u32).map(|npc| npc.id) else {
            warn!(
                "No C_Npc data for npc({}), cannot exchange routine({routine_name})",
                npc.value()
            );
            return;
        };
        let symbol_name = format!("rtn_{}_{npc_id}", routine_name.to_lowercase());
        let Some(symbol) = self.try_get_symbol_id(&symbol_name) else {
            warn!(
                "No routine symbol({symbol_name}) for npc({}, C_Npc.id {npc_id})",
                npc.value()
            );
            return;
        };
        let Some(function) = self.symbol_table().function(symbol.value()) else {
            warn!(
                "Routine symbol({symbol_name}) is not callable for npc({})",
                npc.value()
            );
            return;
        };
        {
            // The exchanged function becomes the npc's daily routine, so a save
            // that persists the instance record keeps it across a load.
            self.store
                .data_mut()
                .typed
                .set_npc_daily_routine(npc.value() as u32, Some(FunctionId::from_symbol(symbol)));
            self.npc_state_mut(npc).routine.entries.clear();
        }
        self.set_self(npc);
        self.set_state_other(None);
        if let Err(error) = self.try_call_function(function) {
            warn!("Routine function({symbol_name}) failed: {error:?}");
        }
    }

    /// Writes `C_Npc.wp` from a raw script string id.
    pub fn set_npc_waypoint(&mut self, npc: InstanceId, waypoint_id: i32) {
        let Some(waypoint) = self.store.data().symbol_table.string(waypoint_id) else {
            return;
        };
        let is_empty = self
            .store
            .data()
            .symbol_table
            .string_content(waypoint_id)
            .is_none_or(|content| content.is_empty());
        if is_empty {
            return;
        }
        self.store
            .data_mut()
            .typed
            .set_npc_waypoint(npc.value() as u32, Some(waypoint));
    }

    /// Kills an npc through the `Npc_ChangeAttribute` host import, so the script
    /// driven death path runs instead of the damage path.
    pub fn kill_npc_via_change_attribute(&mut self, npc: InstanceId) {
        self.store.data_mut().npc_changeattribute(
            npc.value(),
            daedalus_typed::ATR_HITPOINTS,
            -1_000_000,
        );
    }

    pub fn call_npc_routine(&mut self, instance_index: InstanceId) {
        let Some(routine) = self
            .npc_data(instance_index.value() as u32)
            .and_then(|npc| npc.daily_routine)
        else {
            return;
        };
        let Some(function) = self.symbol_table().function(routine.value()) else {
            return;
        };
        if let Err(err) = self.try_call_function(function) {
            println!("call_npc_routine({instance_index}) error: {err:?}");
        }
    }

    /// Runs the npc's `daily_routine` when its `TA_Min` entries are still empty.
    /// Npcs inserted at world load already have them.
    pub fn ensure_npc_routine(&mut self, instance_index: InstanceId) {
        let has_entries = self
            .store
            .data()
            .npc_state(instance_index)
            .is_some_and(|state| !state.routine.entries.is_empty());
        if has_entries {
            return;
        }
        self.set_self(instance_index);
        self.set_instance(instance_index);
        self.call_npc_routine(instance_index);
    }

    /// Resolves the `_loop`/`_end` hooks of a routine state function, cached per
    /// start function. Hook symbols are the state symbol name with the suffix.
    pub fn resolve_routine_functions(&mut self, start: FunctionId) -> RoutineFunctions {
        if let Some(functions) = self.routine_functions.get(&start) {
            return *functions;
        }
        let start_name = self.call_get_name(start.symbol());
        let loop_fn = self.resolve_routine_hook(&start_name, "_loop");
        let end_fn = self.resolve_routine_hook(&start_name, "_end");
        let functions = RoutineFunctions {
            start,
            loop_fn,
            end_fn,
        };
        self.routine_functions.insert(start, functions);
        functions
    }

    fn resolve_routine_hook(&mut self, start_name: &str, suffix: &str) -> Option<FunctionId> {
        let name = format!("{start_name}{suffix}");
        let symbol = self.try_get_symbol_id(&name)?;
        self.store.data().symbol_table.function(symbol.value())
    }

    /// Runs the start hook of a routine state.
    pub fn call_routine_start(&mut self, npc: InstanceId, functions: RoutineFunctions) {
        {
            let mut instance = self.npc_state_mut(npc);
            instance.routine.state_time = 0;
            // The engine disables every perception on a state change; the
            // state start hook enables the ones it reacts to.
            instance.perception.callbacks.clear();
            if let Some(previous) = instance.routine.current_state.replace(functions.start)
                && previous != functions.start
            {
                instance.routine.previous_state = Some(previous);
            }
        }
        self.set_self(npc);
        self.set_instance(npc);
        if let Err(err) = self.try_call_function(functions.start) {
            warn!(
                "Routine start instance({npc}) function({}) failed: {err:?}",
                functions.start.value()
            );
        }
    }

    /// Runs the loop hook of a routine state, `true` when it returned
    /// `LOOP_END` or the state has no loop hook. The engine ends such states on
    /// the first loop tick for Gothic 2.
    pub fn call_routine_loop(&mut self, npc: InstanceId, functions: RoutineFunctions) -> bool {
        let Some(loop_fn) = functions.loop_fn else {
            return true;
        };
        self.set_self(npc);
        self.set_instance(npc);
        match self.try_call_function_bool(loop_fn) {
            Ok(ended) => ended,
            Err(err) => {
                warn!(
                    "Routine loop instance({npc}) function({}) failed: {err:?}",
                    loop_fn.value()
                );
                false
            }
        }
    }

    /// Runs the end hook of a routine state and clears its active state.
    pub fn call_routine_end(&mut self, npc: InstanceId, functions: RoutineFunctions) {
        if let Some(end_fn) = functions.end_fn {
            self.set_self(npc);
            self.set_instance(npc);
            if let Err(err) = self.try_call_function(end_fn) {
                warn!(
                    "Routine end instance({npc}) function({}) failed: {err:?}",
                    end_fn.value()
                );
            }
        }
        let mut instance = self.npc_state_mut(npc);
        instance.routine.previous_state = instance.routine.current_state.take();
        instance.routine.state_time = 0;
    }

    /// Sets the state time the next `NPC_GetStateTime` call reports.
    pub fn set_routine_state_time(&mut self, npc: InstanceId, seconds: i32) {
        self.routine_state_mut(npc).routine.state_time = seconds;
    }

    /// Current routine state time, in seconds.
    pub fn routine_state_time(&self, npc: InstanceId) -> Option<i32> {
        self.npc_state(npc).map(|npc| npc.routine.state_time)
    }

    /// Mutable routine runtime state written without marking the instance as
    /// changed, the loop and state-time systems touch it every frame.
    fn routine_state_mut(&mut self, npc: InstanceId) -> RwLockWriteGuard<'_, NpcRuntime> {
        let key = crate::NpcObjectId::from_instance(npc)
            .expect("npc runtime state is keyed by a runtime object id");
        self.store
            .data_mut()
            .loaded_state
            .npc_instances
            .entry(key)
            .or_default()
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn call_npc_routines(&mut self) {
        let npc_indices: Vec<_> = self
            .npc_instances()
            .iter()
            .filter(|(_, npc)| {
                npc.read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .visual
                    .initialized
            })
            .map(|(index, _)| *index)
            .collect();
        for index in npc_indices {
            let index = index.instance();
            self.set_self(index);
            self.set_instance(index);
            self.call_npc_routine(index);
        }
    }
}
