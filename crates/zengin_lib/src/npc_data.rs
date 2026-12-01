//! Shared npc data handles: the script instance id plus the typed `C_Npc`
//! record and the viewer runtime state, both behind their own locks.

use std::sync::{Arc, RwLock};

use daedalus_typed::Npc;

use crate::script::state::NpcRuntime;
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
