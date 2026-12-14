use tracing::warn;

use super::*;
use crate::{FunctionId, InstanceId, ItemObjectId, ItemSymbolId, NpcObjectId, SymbolId};

impl ScriptManager {
    /// Source instance symbol of an object, or the symbol itself when the
    /// handle stores an item type symbol id.
    pub fn instance_symbol(&self, instance: InstanceId) -> Option<SymbolId> {
        let raw = instance.raw_u32();
        let typed = &self.store.data().typed;
        if let Some(source) = typed.source_of(raw) {
            return SymbolId::from_raw_u32(source);
        }
        if typed.is_instance_symbol(raw) {
            return SymbolId::new(instance.value());
        }
        None
    }

    /// Source symbol name of an object, `None` when the handle is unknown.
    pub fn instance_symbol_name(&self, instance: InstanceId) -> Option<String> {
        let symbol = self.instance_symbol(instance)?;
        self.store.data().symbol_table.symbol_name(symbol.value())
    }

    /// Item symbol name -> item symbol id for world item vobs and container
    /// Name -> item symbol id for world item vobs and container contents.
    /// Uses symbol metadata, so it does not materialize any object.
    pub fn item_symbol_ids(&self) -> HashMap<String, ItemSymbolId> {
        let typed = &self.store.data().typed;
        let mut ids = HashMap::new();
        for symbol in typed.instance_symbols() {
            if typed.symbol_class(symbol) != Some(daedalus_typed::ClassKind::Item) {
                continue;
            }
            let Some(name) = typed.name(symbol) else {
                continue;
            };
            let Some(id) = SymbolId::from_raw_u32(symbol) else {
                continue;
            };
            ids.insert(name.to_lowercase(), ItemSymbolId::from_symbol(id));
        }
        ids
    }

    /// Whether the symbol is one of the engine's well-known instance globals
    /// (`SELF`, `OTHER`, `VICTIM`, `ITEM`, `HERO`). They are declared as
    /// instances but are scratch variables, not spawnable types.
    pub(crate) fn is_well_known_instance(&self, symbol: u32) -> bool {
        let known = self.store.data().well_known_symbols;
        [
            known.self_symbol,
            known.other_symbol,
            known.victim_symbol,
            known.item_symbol,
            known.hero_symbol,
        ]
        .into_iter()
        .flatten()
        .any(|known| u32::try_from(known).ok() == Some(symbol))
    }

    /// Materializes every item type object and returns its symbol name, object
    /// id and visual. Published once at world load so the ECS can resolve item
    /// visuals without the script mutex.
    pub fn item_type_visuals(&mut self) -> Vec<(String, InstanceId, String)> {
        let symbols: Vec<(String, SymbolId)> = {
            let typed = &self.store.data().typed;
            typed
                .instance_symbols()
                .filter(|symbol| {
                    typed.symbol_class(*symbol) == Some(daedalus_typed::ClassKind::Item)
                })
                .filter_map(|symbol| {
                    let name = typed.name(symbol)?;
                    let id = SymbolId::from_raw_u32(symbol)?;
                    Some((name.to_lowercase(), id))
                })
                .collect()
        };
        let mut visuals = Vec::with_capacity(symbols.len());
        for (name, symbol) in symbols {
            let Some(object) = self.ensure_object(symbol) else {
                continue;
            };
            // Keep allocating the engine globals so object ids stay stable, but
            // they are not item types the ECS should resolve visuals through.
            if self.is_well_known_instance(symbol.raw_u32()) {
                continue;
            }
            let Some(runtime) = self.store.data().loaded_state.items_instances.get(&object) else {
                continue;
            };
            let visual = runtime
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .chosen_visual()
                .to_string();
            visuals.push((name, object, visual));
        }
        visuals
    }

    /// Type object of an item argument. World item objects normalize to the
    /// symbol's stable type object; that object is materialized and initialized
    /// on first use. Inventory and equipment are keyed by this object id.
    pub fn item_type_object(&mut self, item: InstanceId) -> Option<ItemObjectId> {
        let source = self.item_source(item)?;
        let symbol = SymbolId::from_raw_u32(source)?;
        let object = self.ensure_object(symbol)?;
        ItemObjectId::from_instance(object)
    }

    /// Creates and initializes the `C_SVM` definition objects ahead of first use.
    ///
    /// Instance bodies otherwise run lazily per object, and scripts never
    /// reference these symbols, so their members would stay unavailable.
    pub fn load_svm_instances(&mut self) {
        let symbols: Vec<SymbolId> = {
            let typed = &self.store.data().typed;
            typed
                .instance_symbols()
                .filter(|symbol| {
                    typed
                        .class_name(*symbol)
                        .is_some_and(|class| class.eq_ignore_ascii_case("c_svm"))
                })
                .filter_map(SymbolId::from_raw_u32)
                .collect()
        };
        for symbol in symbols {
            self.ensure_object(symbol);
        }
    }

    /// Read-only variant of [`Self::item_type_object`] for existing inventory
    /// entries; does not materialize a missing type object.
    pub fn item_type_handle(&self, item: InstanceId) -> Option<ItemObjectId> {
        let source = self.item_source(item)?;
        let object = self.store.data().typed.resolve_object(source)?;
        ItemObjectId::from_instance(InstanceId::from_raw_u32(object)?)
    }

    fn item_source(&self, item: InstanceId) -> Option<u32> {
        let raw = item.raw_u32();
        let typed = &self.store.data().typed;
        typed
            .source_of(raw)
            .or_else(|| typed.is_instance_symbol(raw).then_some(raw))
    }

    /// Source item symbol of an item handle, for storages keyed by item symbol
    /// (chest contents) instead of item type object.
    pub fn item_source_symbol(&self, item: InstanceId) -> Option<ItemSymbolId> {
        ItemSymbolId::new(i32::try_from(self.item_source(item)?).ok()?)
    }

    /// Name of the instance's source symbol through the guest `get-name`
    /// export, fallback to the raw id.
    pub fn call_get_name_instance(&mut self, instance: InstanceId) -> String {
        match self.instance_symbol(instance) {
            Some(symbol) => self.call_get_name(symbol),
            None => instance.to_string(),
        }
    }

    /// Resolves a raw script value to an object, creating and initializing the
    /// object when the value is an unbound instance symbol.
    pub fn ensure_object_raw(&mut self, raw: i32) -> Option<InstanceId> {
        let raw = u32::try_from(raw).ok()?;
        if let Some(object) = self.store.data().typed.resolve_object(raw) {
            let object = InstanceId::from_raw_u32(object)?;
            self.ensure_object_initialized(object);
            return Some(object);
        }
        if !self.store.data().typed.is_instance_symbol(raw) {
            return None;
        }
        let symbol = SymbolId::from_raw_u32(raw)?;
        self.ensure_object(symbol)
    }

    /// Object bound to an instance symbol, created and initialized on first
    /// use. Safe outside a guest call.
    pub fn ensure_object(&mut self, symbol: SymbolId) -> Option<InstanceId> {
        let raw = symbol.raw_u32();
        if !self.store.data().typed.is_instance_symbol(raw) {
            return None;
        }
        if let Some(object) = self.store.data().typed.resolve_object(raw) {
            let object = InstanceId::from_raw_u32(object)?;
            self.ensure_object_initialized(object);
            return Some(object);
        }
        let object = self.store.data_mut().typed.init_object(raw)?;
        let object = InstanceId::from_raw_u32(object)?;
        self.run_instance_init(object);
        Some(object)
    }

    /// Runs a still pending instance init body. Safe outside a guest call.
    pub fn ensure_object_initialized(&mut self, object: InstanceId) {
        let pending = {
            let list = &mut self.store.data_mut().pending_instance_inits;
            let Some(index) = list.iter().position(|pending| *pending == object) else {
                return;
            };
            list.swap_remove(index);
            true
        };
        if pending {
            self.run_instance_init(object);
        }
    }

    /// Runs every queued instance init body. Called at a safe host-side point
    /// after a script entry point returned.
    pub fn drain_instance_inits(&mut self) {
        loop {
            let pending = std::mem::take(&mut self.store.data_mut().pending_instance_inits);
            if pending.is_empty() {
                return;
            }
            for object in pending {
                self.run_instance_init(object);
            }
        }
    }

    fn run_instance_init(&mut self, object: InstanceId) {
        let Some(source) = self.instance_symbol(object) else {
            return;
        };
        let Ok(source_raw) = u32::try_from(source.value()) else {
            return;
        };
        if !self.store.data().typed.has_function(source_raw) {
            return;
        }
        let self_symbol = self.store.data().well_known_symbols.self_symbol;
        let previous_self = self_symbol
            .and_then(|symbol| u32::try_from(symbol).ok())
            .map_or(0, |symbol| self.store.data().typed.binding(symbol));
        // The init body may run long after `Wld_InsertNpc` created the object;
        // repeated inserts of one instance symbol rebind it to the newest
        // object, so the body's `PushInstance(symbol)` would otherwise target
        // the wrong one. Point the symbol at this object for the duration of
        // its init body.
        let previous_binding = self.store.data().typed.binding(source_raw);
        self.store
            .data_mut()
            .typed
            .bind(source_raw, object.raw_u32());

        self.set_self(object);
        self.set_instance(object);
        let function = FunctionId::from_symbol(source);
        if let Err(err) = self.try_call_function(function) {
            warn!(
                "Instance init object({}) source({}) failed: {err:?}",
                object.value(),
                source.value()
            );
        }
        self.store.data_mut().typed.bind(
            source_raw,
            u32::try_from(previous_binding).unwrap_or_default(),
        );

        if let Some(symbol) = self_symbol {
            self.store.data_mut().typed.write_symbol(
                u32::try_from(symbol).unwrap_or_default(),
                0,
                previous_self,
            );
            let guest = self.instance.mmcomando_zengine_scripts_manage();
            if let Err(err) = guest.call_set_self(&mut self.store, previous_self) {
                warn!("Restoring self after instance init failed: {err:?}");
            }
        }

        match self.store.data().typed.class_of(object.value() as u32) {
            Some(daedalus_typed::ClassKind::Item) => self.refresh_item_object(object),
            Some(daedalus_typed::ClassKind::Npc) => {
                self.refresh_npc_object(object);
                if let Some(object) = NpcObjectId::from_instance(object) {
                    self.attach_dialog_roots(object);
                }
            }
            _ => {}
        }
    }
}
