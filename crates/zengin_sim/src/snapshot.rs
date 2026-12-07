//! Script-owned part of a save.

use serde::{Deserialize, Serialize};

use crate::InstanceId;
use crate::journal::JournalTopic;
use crate::state::{ItemRuntime, MobRoutineEntry, NpcRuntime};

/// Script-owned part of a save, collected under one script lock.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptSnapshot {
    /// Raw words of every global symbol.
    pub globals: Vec<SavedValues>,
    /// Raw words of every runtime instance.
    pub instances: Vec<SavedValues>,
    /// Instance symbol name -> bound object id.
    pub bindings: Vec<SavedBinding>,
    /// The routine field of `NpcRuntime` is skipped by serde and rebuilt on
    /// load, so only mutable non-routine state is persisted.
    pub npc_runtimes: Vec<(InstanceId, NpcRuntime)>,
    /// Runtime state of every item instance.
    pub item_runtimes: Vec<(InstanceId, ItemRuntime)>,
    /// Journal topics in creation order.
    pub journal: Vec<JournalTopic>,
    /// Guild to guild attitudes.
    pub guild_attitudes: Vec<SavedGuildAttitude>,
    /// Room name to guild assignments (`Wld_AssignRoomToGuild`).
    #[serde(default)]
    pub room_guilds: Vec<(String, i32)>,
    /// Mob state schedules.
    pub mob_routines: Vec<MobRoutineEntry>,
}

/// Raw words of one global symbol or one runtime object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedValues {
    /// Raw symbol or object id.
    pub id: i32,
    /// Symbol name, empty for unnamed objects.
    pub name: String,
    /// Raw word values.
    pub values: Vec<i32>,
}

/// Binding of an instance symbol to a runtime object, persisted by symbol and
/// object id.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedBinding {
    /// Instance symbol name.
    pub symbol: String,
    /// Runtime object id.
    pub object: i32,
}

/// One guild to guild attitude entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedGuildAttitude {
    /// First guild id.
    pub guild_a: i32,
    /// Second guild id.
    pub guild_b: i32,
    /// Attitude value.
    pub attitude: i32,
}
