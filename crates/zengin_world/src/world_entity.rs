//! Components of the entities spawned from the loaded world data or its
//! scripts.

use bevy::prelude::*;

use zengin_protocol::{InstanceId, ItemObjectId, ItemSymbolId};

/// Entity spawned from the loaded world data or its scripts.
///
/// GUI, camera and other application-lifetime entities are not tagged, so
/// despawning this component's entities keeps them alive across world restarts.
#[derive(Component, Default)]
pub struct WorldEntityMarker;

/// Entity is despawned by the residency manager when it becomes insignificant.
#[derive(Component, Default)]
pub struct ResidencyManagedMarker;

/// Entity whose transform can change after spawn, so residency tracks its
/// position every frame.
#[derive(Component, Default)]
pub struct ResidencyMovingMarker;

/// Multiplier applied to the residency bounding radius. Values below one make
/// the entity more significant and therefore despawn earlier.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct ResidencyBoost(pub f32);

impl Default for ResidencyBoost {
    fn default() -> Self {
        Self(1.0)
    }
}

/// The mesh of the whole current level.
#[derive(Component, Default)]
#[require(WorldEntityMarker)]
pub struct WorldMesh {}

/// Static vob entity. Its vob id lives in the sibling `MobBase`.
#[derive(Component, Default)]
#[require(WorldEntityMarker)]
pub struct StaticMesh;

/// Static `zCDecal` quad.
#[derive(Component, Default)]
#[require(WorldEntityMarker)]
pub struct DecalMarker;

/// Runtime id of the world-visual template used to respawn a despawned decal or
/// particle emitter. Resolved against the current world's template list and
/// never serialized.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldVisualId(pub(crate) u32);

/// The player entity.
#[derive(Default, Component)]
#[require(WorldEntityMarker)]
pub struct PlayerCharacter;

/// Npc.
#[derive(Debug, Component, Clone)]
#[require(WorldEntityMarker)]
pub struct GameNpc {
    instance_id: InstanceId,
    /// Script instance symbol the runtime object was created from
    script_instance: InstanceId,
}

impl GameNpc {
    pub fn new(instance_id: InstanceId) -> Self {
        Self {
            instance_id,
            script_instance: instance_id,
        }
    }

    /// Npc whose object and script instance symbol are known.
    pub fn with_script_instance(instance_id: InstanceId, script_instance: InstanceId) -> Self {
        Self {
            instance_id,
            script_instance,
        }
    }

    /// Runtime object id of this npc.
    pub fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    /// Script instance symbol this npc was created from.
    pub fn script_instance_id(&self) -> InstanceId {
        self.script_instance
    }
}

/// Npc killed in the world. Routine, action and combat systems leave it alone;
/// the animation stays on the death pose and selection offers it as a loot
/// source.
#[derive(Component)]
pub struct NpcCorpseMarker;

/// Npc knocked out (`ZS_UNCONSCIOUS`) but alive. Routine, perception and action
/// systems leave it alone until it wakes up.
#[derive(Component)]
pub struct NpcUnconsciousMarker;

/// Corpse of an npc killed while knocked out. It dies from the wounded pose
/// instead of standing up for the regular death animation.
#[derive(Component)]
pub struct NpcKnockoutDeathMarker;

/// Identifies Entity with the shared data of a Zengin script item instance.
#[derive(Debug, Component, Clone)]
#[require(WorldEntityMarker)]
pub struct GameItem {
    object_id: ItemObjectId,
}

impl GameItem {
    pub fn new(object_id: ItemObjectId) -> Self {
        Self { object_id }
    }

    /// Script instance id of this item.
    pub fn instance_id(&self) -> InstanceId {
        self.object_id.instance()
    }

    /// Runtime object id of this item.
    pub fn object_id(&self) -> ItemObjectId {
        self.object_id
    }
}

/// Localized name shown above the object when it is selected.
#[derive(Component, Debug, Clone, Default)]
pub struct DisplayName(pub String);

/// Interactive mob vob (`oCMobInter` and its subtypes).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Component, Reflect)]
#[require(WorldEntityMarker)]
pub struct GameMob {
    pub use_with_item: String,
    pub on_state_func: String,
    pub condition_func: String,
    pub rewind: bool,
    /// Script name of the vob notified when the mob is used.
    pub trigger_target: String,
    /// Whether `trigger_target` was already notified. A mob with `rewind ==
    /// false` notifies it only once.
    pub trigger_fired: bool,
    /// Switch-like vob (lever, button, wheel, door): using it toggles the state
    /// and the player stands up automatically after the use animation.
    pub auto_end: bool,
}

/// Chest vob (`oCMobContainer`) with its remaining loot.
#[derive(Debug, Component)]
#[require(WorldEntityMarker)]
pub struct GameChest {
    /// Vob `locked` flag as loaded. A key or pick string is required to unlock.
    pub locked: bool,
    /// Script instance name of the unlocking item, empty when none.
    pub key: String,
    /// Lockpick combination, one `R`/`L` per step, empty when not pickable.
    pub pick_string: String,
    /// Unlocked by a key or a completed lockpick sequence, persists in saves.
    pub cracked: bool,
    /// Remaining contents as `(item symbol, count)` pairs.
    pub items: Vec<(ItemSymbolId, i32)>,
}

/// Data of a flying arrow, used for the hit and cleanup.
#[derive(Component)]
#[require(WorldEntityMarker)]
pub struct Arrow {
    pub weapon: InstanceId,
    pub shooter: InstanceId,
    pub spawned_at: f32,
}
//
// #[cfg(test)]
// mod tests {
//     use super::{WorldEntityMarker, WorldMesh};
//     use bevy::prelude::*;
//
//     #[test]
//     fn world_mesh_is_tagged_as_a_world_entity() {
//         let mut world = World::new();
//         let mesh = world.spawn(WorldMesh::default()).id();
//         assert!(world.get::<WorldEntityMarker>(mesh).is_some());
//     }
// }
