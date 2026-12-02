//! Starts the sim dialog flow.

use bevy::prelude::*;

use crate::script::async_runtime::ScriptFlowRuntime;
use zengin_sim::flows::dialog_flow;

/// Starts the single dialog flow once the runtime exists.
pub fn seed_dialog_flow(mut started: Local<bool>, runtime: Option<Res<ScriptFlowRuntime>>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(dialog_flow(runtime.context()));
    *started = true;
}
