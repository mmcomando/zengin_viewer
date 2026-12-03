//! Fighter tactic table loading for npc combat.

use std::path::PathBuf;

use bevy::log::warn;
use zengin_world::{FightAiResource, gothic2_dir};

/// Loads the tables beside the main script. A missing or unreadable file is
/// logged and yields empty tables, npc combat then keeps its fallback.
pub(crate) fn load_fight_ai_tables() -> FightAiResource {
    let path = PathBuf::from(gothic2_dir() + "/_work/Data/Scripts/_compiled/FIGHT.DAT");
    match daedalus_wasm::daedalus::load_fight_ai_tables(&path) {
        Ok(tables) => FightAiResource(tables),
        Err(err) => {
            warn!(
                "Fight AI tables({}) not loaded, npc attack variety is disabled: {err}",
                path.display()
            );
            FightAiResource::default()
        }
    }
}
