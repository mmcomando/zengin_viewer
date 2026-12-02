//! Shared npc/item handles: the script instance id plus the typed record and
//! the runtime state, both behind their own locks.

use std::sync::{Arc, RwLock};

use daedalus_typed::{Item, Npc};

use crate::state::{ItemRuntime, NpcRuntime};
use crate::{InstanceId, ItemObjectId, NpcObjectId};

/// Handle to one npc instance. Cloning it is cheap: the data is shared through
/// the two `Arc`s, only the object id is copied.
#[derive(Debug, Clone)]
pub struct NpcHandle {
    object_id: NpcObjectId,
    typed: Arc<RwLock<Npc>>,
    runtime: Arc<RwLock<NpcRuntime>>,
}

impl NpcHandle {
    /// Creates a handle from the shared typed and runtime records.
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

    /// Typed `C_Npc` record.
    pub fn typed(&self) -> &Arc<RwLock<Npc>> {
        &self.typed
    }

    /// Runtime state of the npc.
    pub fn runtime(&self) -> &Arc<RwLock<NpcRuntime>> {
        &self.runtime
    }
}

/// Handle to one item instance. Cloning it is cheap: the data is shared through
/// the two `Arc`s, only the object id is copied.
#[derive(Debug, Clone)]
pub struct ItemHandle {
    object_id: ItemObjectId,
    typed: Arc<RwLock<Item>>,
    runtime: Arc<RwLock<ItemRuntime>>,
}

impl ItemHandle {
    /// Creates a handle from the shared typed and runtime records.
    pub fn new(
        object_id: ItemObjectId,
        typed: Arc<RwLock<Item>>,
        runtime: Arc<RwLock<ItemRuntime>>,
    ) -> Self {
        Self {
            object_id,
            typed,
            runtime,
        }
    }

    /// Runtime object id of the item.
    pub fn object_id(&self) -> ItemObjectId {
        self.object_id
    }

    /// Raw script instance id of the item.
    pub fn instance_id(&self) -> InstanceId {
        self.object_id.instance()
    }

    /// Typed `C_Item` record.
    #[allow(dead_code)] // typed item members are not consumed yet
    pub fn typed(&self) -> &Arc<RwLock<Item>> {
        &self.typed
    }

    /// Runtime state of the item.
    pub fn runtime(&self) -> &Arc<RwLock<ItemRuntime>> {
        &self.runtime
    }
}
