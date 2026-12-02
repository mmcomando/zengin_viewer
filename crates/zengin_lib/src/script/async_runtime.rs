//! Bevy resource wrapper of the sim flow runtime.
//!
//! The runtime loop, futures, shared state and types live in `zengin_sim`. The
//! wrapper only makes the runtime a Bevy resource.

use std::ops::{Deref, DerefMut};

use bevy::prelude::*;
use zengin_protocol::EffectSender;
use zengin_sim::{ScriptOutputHandle, ScriptWorkerHandle};

pub use zengin_sim::async_runtime::{
    ActionCommand, NpcEvent, NpcWake, ScriptDialogEvent, ScriptInputAction, ScriptRuntimeContext,
    ScriptTaskId, send_log_line,
};

/// Bevy resource handle to the sim flow runtime thread.
#[derive(Resource)]
pub struct ScriptFlowRuntime(zengin_sim::async_runtime::ScriptFlowRuntime);

impl ScriptFlowRuntime {
    /// Spawns the flow runtime thread for a script worker and output port.
    pub fn spawn(
        worker: ScriptWorkerHandle,
        output: ScriptOutputHandle,
        effects: EffectSender,
    ) -> Self {
        Self(zengin_sim::async_runtime::ScriptFlowRuntime::spawn(
            worker, output, effects,
        ))
    }
}

impl Deref for ScriptFlowRuntime {
    type Target = zengin_sim::async_runtime::ScriptFlowRuntime;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for ScriptFlowRuntime {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
