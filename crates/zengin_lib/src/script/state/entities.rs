use super::*;

impl ImportCallState {
    /// Mutable runtime state of an npc, records the instance as changed.
    pub fn npc_state_mut(&mut self, instance: InstanceId) -> RwLockWriteGuard<'_, NpcRuntime> {
        self.pending.npc_changed.insert(instance);
        let state = self.loaded_state.npc_instances.entry(instance).or_default();
        state.write().unwrap_or_else(PoisonError::into_inner)
    }


    /// Runtime state of an npc, `None` when the instance has none.
    pub fn npc_state(&self, instance: InstanceId) -> Option<RwLockReadGuard<'_, NpcRuntime>> {
        Some(
            self.loaded_state
                .npc_instances
                .get(&instance)?
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }


    /// Adds one `item` to the npc inventory when it has none, like the engine's
    /// `addItem` before an equip.
    pub fn ensure_npc_item(&mut self, npc: InstanceId, item: InstanceId) {
        let mut state = self.npc_state_mut(npc);
        if state.inventory.count(item) == 0 {
            state.inventory.create(item, 1);
        }
    }


    /// Mutable runtime state of an item, records the instance as changed.
    pub fn item_state_mut(&mut self, instance: InstanceId) -> RwLockWriteGuard<'_, ItemRuntime> {
        self.pending.item_changed.insert(instance);
        let state = self
            .loaded_state
            .items_instances
            .entry(instance)
            .or_default();
        state.write().unwrap_or_else(PoisonError::into_inner)
    }


    /// Runtime state of an item, `None` when the instance has none.
    #[allow(dead_code)] // no item consumers yet
    pub fn item_state(&self, instance: InstanceId) -> Option<RwLockReadGuard<'_, ItemRuntime>> {
        Some(
            self.loaded_state
                .items_instances
                .get(&instance)?
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }


    /// Nearest live npc other than `npc` within `radius` (world units) matching
    /// the filters, `None` when the filters match nothing. A `None` filter
    /// matches every value; ties are resolved by the lower instance id.
    #[allow(clippy::float_cmp)]
    pub fn nearest_npc(
        &self,
        npc: InstanceId,
        radius: f32,
        instance: Option<InstanceId>,
        state: Option<FunctionId>,
        guild: Option<i32>,
        exclude_player: bool,
    ) -> Option<InstanceId> {
        let position = self.npc_state(npc)?.live.position?;
        if radius <= 0.0 {
            return None;
        }
        let radius_squared = radius * radius;
        let player = self.player_instance;
        let mut best: Option<(InstanceId, f32)> = None;
        for (&candidate, runtime) in &self.loaded_state.npc_instances {
            if candidate == npc {
                continue;
            }
            if instance.is_some_and(|filter| filter != candidate) {
                continue;
            }
            if exclude_player && Some(candidate) == player {
                continue;
            }
            let runtime = runtime.read().unwrap_or_else(PoisonError::into_inner);
            if runtime.live.dead {
                continue;
            }
            let Some(candidate_position) = runtime.live.position else {
                continue;
            };
            if state.is_some_and(|filter| runtime.routine.current_state != Some(filter)) {
                continue;
            }
            drop(runtime);
            if let Some(guild) = guild {
                let candidate_guild = self
                    .typed
                    .npc(candidate.value() as u32)
                    .map_or(0, |npc| npc.guild);
                if candidate_guild != guild {
                    continue;
                }
            }
            let distance = (candidate_position - position).length_squared();
            if distance > radius_squared {
                continue;
            }
            let better = match best {
                None => true,
                Some((best_id, best_distance)) => {
                    distance < best_distance || (distance == best_distance && candidate < best_id)
                }
            };
            if better {
                best = Some((candidate, distance));
            }
        }
        best.map(|(instance, _)| instance)
    }


    /// Allocates the script object id for one `Wld_InsertNpc` call. The first
    /// spawn of an instance keeps the symbol id, later spawns get an independent
    /// runtime copy with its own typed `C_Npc` record and runtime state.
    pub fn allocate_npc_object(&mut self, source: InstanceId) -> InstanceId {
        let already_spawned = self
            .spawned_npcs
            .get(&source)
            .is_some_and(|spawned| !spawned.is_empty());
        if !already_spawned {
            self.spawned_npcs.entry(source).or_default().push(source);
            return source;
        }
        let next = self
            .next_copy_instance_id
            .unwrap_or_else(|| self.symbol_table.copy_instance_base());
        let Some(copy) = InstanceId::new(next) else {
            warn!(
                "Cannot allocate a copy of npc({}) at id({next}), spawning the shared instance",
                source.value()
            );
            return source;
        };
        self.next_copy_instance_id = Some(copy.value() + 1);
        let mut runtime = self.npc_state(source).map_or_default(|npc| npc.clone());
        // The copy has no entity yet, its sight must not inherit the source's.
        runtime.perception.seen = None;
        if !self
            .typed
            .copy_instance(source.value() as u32, copy.value() as u32)
        {
            warn!(
                "No typed C_Npc data for npc({}), spawning the shared instance",
                source.value()
            );
            return source;
        }
        self.symbol_table
            .register_instance_copy(copy.value(), source.value());
        *self.npc_state_mut(copy) = runtime;
        self.spawned_npcs.entry(source).or_default().push(copy);
        // bevy::log::info!(
        //     "Wld_InsertNpc npc({}) spawned again as copy({})",
        //     source.value(),
        //     copy.value()
        // );
        copy
    }


    /// Drops every duplicated-spawn registration, runtime instance copy and the
    /// copy runtime state.
    pub fn reset_npc_copies(&mut self) {
        let copies: Vec<InstanceId> = self
            .typed
            .copy_ids()
            .filter_map(|id| i32::try_from(id).ok())
            .filter_map(InstanceId::new)
            .collect();
        for copy in copies {
            self.loaded_state.npc_instances.remove(&copy);
        }
        self.spawned_npcs.clear();
        self.next_copy_instance_id = None;
        self.symbol_table.clear_copies();
        self.typed.clear_copies();
    }


    /// Resolves both ids as npc/item instance symbols, `None` when either is
    /// not valid.
    pub fn npc_item_pair(&self, npc: i32, item: i32) -> Option<(InstanceId, InstanceId)> {
        let npc = self.symbol_table.instance(npc)?;
        let item = self.symbol_table.instance(item)?;
        Some((npc, item))
    }

}
