//! Shared npc data handle and the values mirrored for the ECS.

use bevy::prelude::Component;
use daedalus_typed::{DAMAGE_TYPES, HITCHANCE_MAX};

use crate::script::state::TALENTS_MAX;

pub use zengin_sim::NpcHandle;

/// Script combat/perception values mirrored for ECS systems.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct NpcScriptStats {
    /// `C_Npc.fight_tactic`.
    pub fight_tactic: i32,
    /// `C_Npc.senses_range` in engine units.
    pub senses_range: f32,
}

/// Script character-sheet values mirrored for the stats menu.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct NpcStats {
    pub guild: i32,
    pub level: i32,
    pub exp: i32,
    pub exp_next: i32,
    pub lp: i32,
    pub protection: [i32; DAMAGE_TYPES],
    pub strength: i32,
    pub dexterity: i32,
    pub mana: i32,
    pub mana_max: i32,
    pub hitpoints: i32,
    pub hitpoints_max: i32,
    pub hitchance: [i32; HITCHANCE_MAX],
    pub talent_skills: [i32; TALENTS_MAX],
}

impl Default for NpcStats {
    fn default() -> Self {
        Self {
            guild: 0,
            level: 0,
            exp: 0,
            exp_next: 0,
            lp: 0,
            protection: [0; DAMAGE_TYPES],
            strength: 0,
            dexterity: 0,
            mana: 0,
            mana_max: 0,
            hitpoints: 0,
            hitpoints_max: 0,
            hitchance: [0; HITCHANCE_MAX],
            talent_skills: [0; TALENTS_MAX],
        }
    }
}
