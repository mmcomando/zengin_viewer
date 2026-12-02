//! Application wiring for the zengin viewer.
//!
//! Composes the ECS world (`zengin_world`) with the script host adapters. The
//! adapters still live in `zengin_world`; they move here as P7.3 progresses, so
//! `zengin_world` can drop its `zengin_sim` dependency.

use bevy::prelude::*;
use zengin_world::{
    GothicScriptsPlugin, ScriptBridgePlugin, ScriptRuntimePlugin, ZenginWorldPlugin,
};

/// Plugin which provides the world and the script host wiring.
pub struct ZenginPlugin;

impl Plugin for ZenginPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ZenginWorldPlugin);
        app.add_plugins(ScriptBridgePlugin);
        app.add_plugins(GothicScriptsPlugin);
        app.add_plugins(ScriptRuntimePlugin);
    }
}
