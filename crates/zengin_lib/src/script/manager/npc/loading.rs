use super::*;

impl crate::script::manager::ScriptManager {
    pub fn load_item_instances(&mut self) {
        let symbols_num = self.get_all_symbols_num();

        let item_class_id = self.get_symbol_id("c_item");

        for index in 0..symbols_num {
            let Some(index) = SymbolId::new(index) else {
                continue;
            };
            let symbol_info = self.get_symbol_info(index);
            if symbol_info.kind != SymbolKind::Instance {
                continue;
            }
            // Kind was just verified, the checked conversion cannot fail
            let index = InstanceId::from_symbol(index);

            if !self.has_ancestor(&symbol_info, item_class_id) {
                continue;
            }
            if symbol_info.function.is_none() {
                // Instance doesn't have init code, so it won't have meaningful data
                continue;
            }
            let symbol_name = self.call_get_name(index.symbol());

            let Some(visual) = self.get_item_visual(index.symbol()) else {
                println!("No visual for item({})", symbol_name);
                continue;
            };

            let visual_change = self.get_item_visual_change(index.symbol());
            let mut entry = self.item_state_mut(index);
            entry.name = symbol_name;
            entry.visual = visual;
            entry.visual_change = visual_change;
        }
    }


    pub fn load_npc_instances(&mut self) {
        let indices: Vec<InstanceId> = self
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

        for index in indices {
            // Copy the raw visual body ids out before resolving them through
            // the guest (which needs `&mut self`).
            let Some(raw) = self.npc_instances().get(&index).map(|npc| {
                let npc = npc.read().unwrap_or_else(PoisonError::into_inner);
                (
                    npc.visual.body_model_id,
                    npc.visual.head_model_id,
                    npc.visual.hierarchy_id,
                    npc.visual.face_texture_index,
                    npc.visual.body_texture_index,
                )
            }) else {
                continue;
            };
            let (
                body_model_id,
                head_model_id,
                hierarchy_id,
                face_texture_index,
                body_texture_index,
            ) = raw;

            let Some(body_model) = body_model_id
                .and_then(|id| self.get_show_string(id))
                .map(ShowString::into_string)
            else {
                println!(
                    "Not found body model string for npc({index}), body_model({})",
                    body_model_id.map_or_default(StringId::value)
                );
                continue;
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

}
