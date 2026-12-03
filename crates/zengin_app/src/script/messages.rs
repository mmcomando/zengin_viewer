//! Bridge-only change messages the script bridge drains into the ECS.

use bevy::prelude::{Entity, Message};

use zengin_protocol::InstanceId;

use zengin_sim::{ItemHandle, JournalAction, NpcHandle};

/// Signal that an item's shared data changed.
#[derive(Debug, Message, Clone)]
pub struct ItemChanged {
    pub instance_id: InstanceId,
    /// Shared data of the instance, so consumers do not need a second lookup.
    pub handle: ItemHandle,
}

/// Signal that the entities carrying an item instance need to refresh their
/// mirrored components.
#[derive(Debug, Message, Clone)]
pub struct ItemEntitiesChanged {
    /// Shared data of the instance, so consumers do not need a second lookup.
    pub handle: ItemHandle,
    pub entities: Vec<Entity>,
}

/// Equipped item handles carried by a change message.
#[derive(Debug, Clone, Default)]
pub struct EquipmentHandles {
    pub melee: Option<ItemHandle>,
    pub ranged: Option<ItemHandle>,
    pub armor: Option<ItemHandle>,
    /// An equipped id had no handle when the change was drained.
    pub unresolved: bool,
}

/// Signal that an npc's shared data changed; consumers compare the fields they
/// mirror and update their component only when the value actually differs.
#[derive(Debug, Message, Clone)]
pub struct NpcChanged {
    pub instance_id: InstanceId,
    /// Shared data of the instance, so consumers do not need a second lookup.
    pub handle: NpcHandle,
    /// Equipped item handles resolved while the script was locked.
    pub equipment: EquipmentHandles,
}

/// Signal that the entities carrying an npc instance need to refresh their
/// mirrored components.
#[derive(Debug, Message, Clone)]
pub struct NpcEntitiesChanged {
    /// Shared data of the instance, so consumers do not need a second lookup.
    pub handle: NpcHandle,
    /// Equipped item handles resolved with the change.
    pub equipment: EquipmentHandles,
    pub entities: Vec<Entity>,
}

/// A journal change produced by the script, drained to the ECS by the script
/// bridge for the game log. Topic and entry texts are already resolved.
#[derive(Debug, Message)]
pub struct JournalChange {
    pub topic: String,
    pub action: JournalAction,
}
