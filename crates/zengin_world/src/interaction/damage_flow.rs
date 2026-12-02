//! Starts the sim combat damage flow.

use bevy::prelude::*;

use crate::script::async_runtime::ScriptFlowRuntime;
use zengin_sim::flows::damage_flow;

/// Starts the single damage flow once the runtime exists.
pub fn seed_damage_flow(mut started: Local<bool>, runtime: Option<Res<ScriptFlowRuntime>>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(damage_flow(runtime.context()));
    *started = true;
}
