//! Shared npc data handles: the script instance id plus the typed `C_Npc`
//! record and the viewer runtime state, both behind their own locks.

use std::sync::{Arc, RwLock};

use bevy::prelude::Component;
use daedalus_typed::{DAMAGE_TYPES, HITCHANCE_MAX, Npc};

use crate::script::state::{NpcRuntime, TALENTS_MAX};
use crate::script::symbol_id::{InstanceId, NpcObjectId};

/// Handle to one npc instance. Cloning it is cheap: the data is shared through
/// the two `Arc`s, only the instance id is copied.
#[derive(Debug, Clone)]
pub struct NpcHandle {
    object_id: NpcObjectId,
    typed: Arc<RwLock<Npc>>,
    runtime: Arc<RwLock<NpcRuntime>>,
}

impl NpcHandle {
    pub fn new(
        object_id: NpcObjectId,
        typed: Arc<RwLock<Npc>>,
        runtime: Arc<RwLock<NpcRuntime>>,
    ) -> Self {
        Self {
            object_id,
            typed,
            runtime,
        }
    }

    /// Runtime object id of the npc.
    pub fn object_id(&self) -> NpcObjectId {
        self.object_id
    }

    /// Raw script instance id of the npc.
    pub fn instance_id(&self) -> InstanceId {
        self.object_id.instance()
    }

    pub fn typed(&self) -> &Arc<RwLock<Npc>> {
        &self.typed
    }

    pub fn runtime(&self) -> &Arc<RwLock<NpcRuntime>> {
        &self.runtime
    }
}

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
