//! Shared item data handles: the script instance id plus the typed `C_Item`
//! record and the viewer runtime state, both behind their own locks.

use std::sync::{Arc, RwLock};

use daedalus_typed::Item;

use crate::script::state::ItemRuntime;
use crate::script::symbol_id::{InstanceId, ItemObjectId};

/// Handle to one item instance. Cloning it is cheap: the data is shared through
/// the two `Arc`s, only the instance id is copied.
#[derive(Debug, Clone)]
pub struct ItemHandle {
    object_id: ItemObjectId,
    typed: Arc<RwLock<Item>>,
    runtime: Arc<RwLock<ItemRuntime>>,
}

impl ItemHandle {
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

    #[allow(dead_code)] // typed item members are not consumed yet
    pub fn typed(&self) -> &Arc<RwLock<Item>> {
        &self.typed
    }

    pub fn runtime(&self) -> &Arc<RwLock<ItemRuntime>> {
        &self.runtime
    }
}
