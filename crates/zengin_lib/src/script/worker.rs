//! Bevy resource wrapper of the sim script worker thread.

use bevy::prelude::*;

use super::component::ScriptResource;
use super::manager::ScriptManager;
use super::symbol_id::InstanceId;
use zengin_sim::ScriptWorker;
pub use zengin_sim::{CallFuture, CallScriptFunctMessage, ScriptCallError, ScriptWorkerHandle};

/// Resource handle to the script worker thread.
#[derive(Resource)]
pub struct ScriptCallWorker(ScriptWorker);

impl ScriptCallWorker {
    /// Spawns the worker thread for a loaded script.
    pub fn spawn(script: &ScriptResource) -> Self {
        Self(ScriptWorker::spawn(script.shared_manager()))
    }

    pub fn handle(&self) -> ScriptWorkerHandle {
        self.0.handle()
    }

    pub fn send(&self, message: CallScriptFunctMessage) {
        self.0.send(message);
    }

    /// Sends a two-argument call binding `instance` as both script `self` and the
    /// current instance.
    pub fn call_instance_arg2(&self, function: &str, instance: InstanceId, arg1: i32, arg2: i32) {
        self.0.call_instance_arg2(function, instance, arg1, arg2);
    }

    /// Runs a script operation on the worker thread without waiting for it.
    pub fn run<F>(&self, operation: F)
    where
        F: FnOnce(&mut ScriptManager) + Send + 'static,
    {
        self.0.run(operation);
    }

    /// Stops the worker and waits for the operation in flight to finish.
    pub fn shutdown(&mut self) {
        self.0.shutdown();
    }
}

/// Runs the `g_picklock` hook on the worker thread.
pub(crate) fn send_picklock(
    worker: &ScriptCallWorker,
    player: InstanceId,
    success: bool,
    broken: bool,
) {
    worker.call_instance_arg2("g_picklock", player, i32::from(success), i32::from(broken));
}
