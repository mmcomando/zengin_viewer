use super::*;
use crate::script::symbol_id::{ItemObjectId, NpcObjectId};

impl ImportCallState {
    /// Runtime object key of a script npc handle. Object ids pass through, a
    /// definition symbol is followed to the object it is bound to.
    fn npc_object_key(&self, instance: InstanceId) -> Option<NpcObjectId> {
        if let Some(key) = NpcObjectId::from_instance(instance) {
            return Some(key);
        }
        let object = self.typed.resolve_object(instance.raw_u32())?;
        NpcObjectId::from_instance(InstanceId::from_raw_u32(object)?)
    }

    /// Records the npc as changed and wakes the ECS drain.
    pub fn mark_npc_changed(&mut self, instance: InstanceId) {
        if self.pending.npc_changed.insert(instance) {
            self.output.signals().mark_npc_changed();
        }
    }

    /// Records the item as changed and wakes the ECS drain.
    pub fn mark_item_changed(&mut self, instance: InstanceId) {
        if self.pending.item_changed.insert(instance) {
            self.output.signals().mark_item_changed();
        }
    }

    /// Mutable runtime state of an npc, records the instance as changed.
    pub fn npc_state_mut(&mut self, instance: InstanceId) -> RwLockWriteGuard<'_, NpcRuntime> {
        self.mark_npc_changed(instance);
        let key = self
            .npc_object_key(instance)
            .expect("npc runtime state is keyed by a runtime object id");
        let state = self.loaded_state.npc_instances.entry(key).or_default();
        state.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runtime state of an npc, `None` when the instance has none.
    pub fn npc_state(&self, instance: InstanceId) -> Option<RwLockReadGuard<'_, NpcRuntime>> {
        let key = self.npc_object_key(instance)?;
        Some(
            self.loaded_state
                .npc_instances
                .get(&key)?
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Adds one `item` to the npc inventory when it has none, like the engine's
    /// `addItem` before an equip.
    pub fn ensure_npc_item(&mut self, npc: InstanceId, item: InstanceId) {
        let Some(item) = self.resolve_item(item.value()) else {
            return;
        };
        let mut state = self.npc_state_mut(npc);
        if state.inventory.count(item) == 0 {
            state.inventory.create(item, 1);
        }
    }

    /// Mutable runtime state of an item, records the instance as changed.
    pub fn item_state_mut(&mut self, instance: InstanceId) -> RwLockWriteGuard<'_, ItemRuntime> {
        self.mark_item_changed(instance);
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
        instance_symbol: Option<u32>,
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
            let candidate = candidate.instance();
            if candidate == npc {
                continue;
            }
            let candidate_source = self
                .typed
                .source_of(u32::try_from(candidate.value()).unwrap_or_default())
                .unwrap_or_else(|| u32::try_from(candidate.value()).unwrap_or_default());
            if instance_symbol.is_some_and(|filter| candidate_source != filter) {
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

    /// Allocates a fresh script object for one script creation call and queues
    /// its instance init function. The object is bound to `source` immediately,
    /// so scripts which read the symbol right after the call see the new object.
    pub fn allocate_instance_object(&mut self, source: InstanceId) -> Option<InstanceId> {
        let Ok(symbol) = u32::try_from(source.value()) else {
            return None;
        };
        if !self.typed.is_instance_symbol(symbol) {
            warn!(
                "Cannot create an object from non-instance({})",
                source.value()
            );
            return None;
        }
        let object = self.typed.init_object(symbol)?;
        let object = InstanceId::new(object as i32)?;
        if self.typed.has_function(symbol) && !self.pending_instance_inits.contains(&object) {
            self.pending_instance_inits.push(object);
        }
        Some(object)
    }

    /// Allocates a fresh, detached item object for `Wld_InsertItem`. World items
    /// do not rebind the item symbol; the symbol keeps its stable type object
    /// which inventory and equipment use.
    pub fn allocate_world_item_object(&mut self, source: InstanceId) -> Option<InstanceId> {
        let Ok(symbol) = u32::try_from(source.value()) else {
            return None;
        };
        if !self.typed.is_instance_symbol(symbol) {
            warn!(
                "Cannot create an item object from non-instance({})",
                source.value()
            );
            return None;
        }
        let object = self.typed.allocate_object(symbol)?;
        let object = InstanceId::new(i32::try_from(object).ok()?)?;
        if self.typed.has_function(symbol) && !self.pending_instance_inits.contains(&object) {
            self.pending_instance_inits.push(object);
        }
        Some(object)
    }

    /// Resolves a raw script value to a live object. Object ids pass through;
    /// an instance symbol without a binding gets a fresh object created from its
    /// template and its init body is queued.
    pub fn resolve_object(&mut self, raw: i32) -> Option<InstanceId> {
        let raw_u32 = u32::try_from(raw).ok()?;
        if let Some(object) = self.typed.resolve_object(raw_u32) {
            return InstanceId::new(object as i32);
        }
        if !self.typed.is_instance_symbol(raw_u32) {
            return None;
        }
        self.allocate_instance_object(InstanceId::new(raw)?)
    }

    /// Drops every runtime script object and binding, keeping symbol metadata.
    pub fn clear_script_objects(&mut self) {
        self.pending_instance_inits.clear();
        self.typed.clear_objects();
    }

    /// Resolves an item argument to its type object. Inventory and equipment
    /// are keyed by that object, exactly like npc handles; a world item object
    /// is normalized to the type object of the symbol it was created from.
    pub fn resolve_item(&mut self, raw: i32) -> Option<ItemObjectId> {
        let raw_u32 = u32::try_from(raw).ok()?;
        let source = self
            .typed
            .source_of(raw_u32)
            .or_else(|| self.typed.is_instance_symbol(raw_u32).then_some(raw_u32))?;
        let object = self.resolve_object(i32::try_from(source).ok()?)?;
        ItemObjectId::from_instance(object)
    }

    /// Resolves both ids as npc/item objects, `None` when either is not valid.
    /// The item id is the item type object inventory is keyed by.
    pub fn npc_item_pair(&mut self, npc: i32, item: i32) -> Option<(InstanceId, ItemObjectId)> {
        let npc = self.resolve_object(npc)?;
        let item = self.resolve_item(item)?;
        Some((npc, item))
    }
}
