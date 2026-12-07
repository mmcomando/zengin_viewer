//! Application wiring for the zengin viewer.
//!
//! Composes the ECS world (`zengin_world`) with the script host adapters. The
//! world queues [`SimRequest`] values on the [`SimPort`] channel; this crate
//! drains them into the real worker/runtime and owns the script vm and the data
//! it projects.

use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use bevy::log::warn;
use bevy::prelude::*;
use input_core::GameplayAction;
use zengin_sim::flows::{WeaponFlowKeys, damage_flow, dialog_flow, weapon_flow};
use zengin_world::{PlayerCharacter, SimPort, SimRequest, ZenginWorldPlugin, sim_port_channel};

mod debug;
mod fight_ai;
mod flows;
mod inventory_data;
mod script;

use flows::{PerceptionFlows, apply_sim_request};
use script::async_runtime::ScriptFlowRuntime;
use script::bevy_messages::ScriptMessages;
use script::bridge::ScriptBridgePlugin;
use script::component::GothicScriptsPlugin;
use script::menu::MenuScriptResource;
use script::runtime_systems::ScriptRuntimePlugin;
use script::worker::ScriptCallWorker;

pub use script::component::ScriptSymbolName;

/// Plugin which provides the world and the script host wiring.
pub struct ZenginPlugin;

impl Plugin for ZenginPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ZenginWorldPlugin);
        let (sender, receiver) = sim_port_channel();
        app.insert_resource(SimPort::new(sender));
        app.insert_resource(SimPortReceiver(Mutex::new(receiver)));
        app.init_resource::<PerceptionFlows>();
        app.add_systems(PostUpdate, (install_sim_port, drain_sim_requests).chain());
        app.add_systems(
            Update,
            (seed_dialog_flow, seed_damage_flow, seed_weapon_flow),
        );
        app.add_plugins(ScriptBridgePlugin);
        app.add_plugins(GothicScriptsPlugin);
        app.add_plugins(ScriptRuntimePlugin);
        app.add_systems(Startup, install_menu_source);
    }
}

/// Gives the GUI access to the MENU.DAT projection; the screens stay empty
/// without it.
fn install_menu_source(world: &mut World) {
    let Some(script) = MenuScriptResource::new() else {
        warn!("MENU.DAT unavailable, the MENU.DAT-driven screens stay empty");
        return;
    };
    world.insert_resource(zengin_world::MenuSourceHandle::new(script));
}

/// Receiving half of the world -> sim command channel.
#[derive(Resource)]
struct SimPortReceiver(Mutex<Receiver<SimRequest>>);

const EQUIP_MELEE: u32 = GameplayAction::EquipMelee as u32;
const EQUIP_RANGED: u32 = GameplayAction::EquipRanged as u32;
const DRAW_WEAPON: u32 = GameplayAction::DrawWeapon as u32;

/// Starts the dialog flow once the runtime exists.
fn seed_dialog_flow(runtime: Option<Res<ScriptFlowRuntime>>, mut started: Local<bool>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(dialog_flow(runtime.context()));
    *started = true;
}

/// Starts the damage flow once the runtime exists.
fn seed_damage_flow(runtime: Option<Res<ScriptFlowRuntime>>, mut started: Local<bool>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(damage_flow(runtime.context()));
    *started = true;
}

/// Starts the player weapon flow once the player exists.
fn seed_weapon_flow(
    players: Query<(), With<PlayerCharacter>>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    mut started: Local<bool>,
) {
    if *started || players.is_empty() {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(weapon_flow(
        runtime.context(),
        WeaponFlowKeys {
            melee: EQUIP_MELEE,
            ranged: EQUIP_RANGED,
            draw: DRAW_WEAPON,
        },
    ));
    *started = true;
}

/// Marks the port ready once the worker and runtime exist.
fn install_sim_port(
    worker: Option<Res<ScriptCallWorker>>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    port: Res<SimPort>,
) {
    if port.is_ready() || worker.is_none() || runtime.is_none() {
        return;
    }
    port.set_ready(true);
}

/// Applies every queued sim request on the worker/runtime.
fn drain_sim_requests(
    receiver: Res<SimPortReceiver>,
    worker: Option<Res<ScriptCallWorker>>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    messages: Option<Res<ScriptMessages>>,
    mut perception: ResMut<PerceptionFlows>,
) {
    let Ok(receiver) = receiver.0.lock() else {
        return;
    };
    let requests: Vec<SimRequest> = receiver.try_iter().collect();
    drop(receiver);
    if requests.is_empty() {
        return;
    }
    let (Some(worker), Some(runtime)) = (worker.as_deref(), runtime.as_deref()) else {
        return;
    };
    for request in requests {
        apply_sim_request(
            request,
            worker,
            runtime,
            messages.as_deref(),
            &mut perception,
        );
    }
}
