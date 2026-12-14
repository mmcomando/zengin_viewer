use super::*;

impl crate::manager::ScriptManager {
    pub fn load_item_instances(&mut self) {
        // Item type objects are created lazily when a script first references
        // the item symbol. Resolve the runtime mirror only for the objects that
        // actually exist and have initialized data.
        let objects: Vec<InstanceId> = self
            .store
            .data()
            .typed
            .object_ids()
            .filter(|object| {
                self.store.data().typed.class_of(*object) == Some(daedalus_typed::ClassKind::Item)
            })
            .filter_map(|object| i32::try_from(object).ok())
            .filter_map(InstanceId::new)
            .collect();

        for object in objects {
            self.refresh_item_object(object);
        }
    }

    /// Rebuilds the runtime name/visual mirror of one item object after its
    /// instance body ran.
    pub fn refresh_item_object(&mut self, object: InstanceId) {
        let Some(symbol) = self.instance_symbol(object) else {
            return;
        };
        let symbol_raw = u32::try_from(symbol.value()).unwrap_or_default();
        if self.is_well_known_instance(symbol_raw) {
            return;
        }
        if !self.store.data().typed.has_function(symbol.value() as u32) {
            return;
        }
        let Ok(raw) = u32::try_from(object.value()) else {
            return;
        };
        let Some(data) = self.store.data().typed.item(raw) else {
            return;
        };
        let Some(visual) = data
            .visual
            .and_then(|id| self.string_by_id(Some(id.value())))
        else {
            println!("No visual for item({object})");
            return;
        };
        let visual_change = data
            .visual_change
            .and_then(|id| self.string_by_id(Some(id.value())));
        let name = self.instance_symbol_name(object).unwrap_or_default();
        let display_name = data.name.and_then(|id| self.string_by_id(Some(id.value())));
        let mut entry = self.item_state_mut(object);
        entry.name = name;
        entry.display_name = display_name.unwrap_or_else(|| entry.name.clone());
        entry.visual = visual;
        entry.visual_change = visual_change;
    }

    pub fn load_npc_instances(&mut self) {
        let indices: Vec<InstanceId> = self
            .npc_instances()
            .keys()
            .map(|id| id.instance())
            .collect();
        for index in indices {
            self.refresh_npc_object(index);
        }
    }

    /// Resolves the raw visual ids of one npc into the runtime strings the
    /// spawn path reads. Called for every npc after its instance body ran, so
    /// later spawns (dialog inserts, replay spawns) get a complete visual too.
    pub fn refresh_npc_object(&mut self, index: InstanceId) {
        let Some(key) = crate::NpcObjectId::from_instance(index) else {
            return;
        };
        let Some(raw) = self.npc_instances().get(&key).map(|npc| {
            let npc = npc.read().unwrap_or_else(PoisonError::into_inner);
            (
                npc.visual.initialized,
                npc.visual.body_model_id,
                npc.visual.head_model_id,
                npc.visual.hierarchy_id,
                npc.visual.face_texture_index,
                npc.visual.body_texture_index,
            )
        }) else {
            return;
        };
        let (
            initialized,
            body_model_id,
            head_model_id,
            hierarchy_id,
            face_texture_index,
            body_texture_index,
        ) = raw;
        if !initialized {
            return;
        }

        let Some(body_model) = body_model_id
            .and_then(|id| self.get_show_string(id))
            .map(ShowString::into_string)
        else {
            println!(
                "Not found body model string for npc({index}), body_model({})",
                body_model_id.map_or_default(StringId::value)
            );
            return;
        };
        // Empty strings are valid script values meaning "none" (e.g.
        // animals pass "" as the head model), filter them out here.
        let hierarchy = hierarchy_id
            .and_then(|id| self.get_show_string(id))
            .filter(|hierarchy| !hierarchy.string().is_empty());
        let head_model = head_model_id
            .and_then(|id| self.get_show_string(id))
            .filter(|head_model| !head_model.string().is_empty());

        // Sometimes there is model "Hum_Head_Babe." (dot at the end), engine or scripts bug?
        let head_model = head_model.map(|el| {
            let el = el.into_string();
            if !el.contains('.') {
                return el;
            }
            el.replace('.', "")
        });

        let face_texture = if face_texture_index != 0 {
            Some(format!("HUM_HEAD_V{}_C0.TGA", face_texture_index))
        } else {
            None
        };

        let body_texture = if body_texture_index != 0 {
            Some(format!("HUM_BODY_NAKED_V{}_C0.TGA", body_texture_index))
        } else {
            None
        };

        let mut entry = self.npc_state_mut(index);
        entry.visual.body_model = body_model;
        entry.visual.body_texture = body_texture;
        entry.visual.head_model = head_model;
        entry.visual.face_texture = face_texture;
        entry.visual.hierarchy = hierarchy.map(ShowString::into_string);
    }
}
