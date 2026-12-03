//! Application wiring for the zengin viewer.
//!
//! Composes the ECS world (`zengin_world`) with the script host adapters. The
//! world queues [`SimRequest`] values on the [`SimPort`] channel; this crate
//! drains them into the real worker/runtime. The adapters themselves still live
//! in `zengin_world` and move here as P7.3 progresses.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use bevy::prelude::*;
use input_core::GameplayAction;
use zengin_sim::flows::{
    WeaponFlowKeys, damage_flow, dialog_flow, npc_flow, perception_flow, weapon_flow,
};
use zengin_world::{
    DialogPortEvent, GothicScriptsPlugin, InstanceId, NpcEvent, NpcPortEvent, PlayerCharacter,
    RefreshJournalTopics, ScriptBridgePlugin, ScriptCallWorker, ScriptDialogEvent,
    ScriptFlowRuntime, ScriptMessages, ScriptRuntimePlugin, ScriptTaskId, SimPort, SimRequest,
    ZenginWorldPlugin, sim_port_channel,
};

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
    }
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

/// Running perception flows by npc instance.
#[derive(Resource, Default)]
struct PerceptionFlows(HashMap<InstanceId, ScriptTaskId>);

/// Applies every queued sim request on the worker/runtime.
#[allow(clippy::too_many_arguments)]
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

fn apply_sim_request(
    request: SimRequest,
    worker: &ScriptCallWorker,
    runtime: &ScriptFlowRuntime,
    messages: Option<&ScriptMessages>,
    perception: &mut PerceptionFlows,
) {
    match request {
        SimRequest::SetNpcBodyState { instance, state } => {
            worker.run(move |script| script.set_npc_body_state(instance, state));
        }
        SimRequest::SetNpcMobBodyState { instance, scheme } => {
            worker.run(move |script| {
                let state = script.scheme_body_state(scheme.as_str());
                script.set_npc_body_state(instance, Some(state));
            });
        }
        SimRequest::SetDialogActive { active } => {
            worker.run(move |script| script.set_dialog_active(active));
        }
        SimRequest::AddInventory { npc, item, count } => {
            worker.run(move |script| script.add_inventory(npc, item, count));
        }
        SimRequest::CallMobStateHook {
            instance,
            function,
            state,
        } => {
            worker.run(move |script| {
                script.call_mob_state_hook(instance, &function, state);
            });
        }
        SimRequest::DrawMeleeWeapon { npc } => {
            worker.run(move |script| script.draw_melee_weapon_if_armed(npc));
        }
        SimRequest::FinishDeath { instance, killer } => {
            worker.run(move |script| script.finish_death(instance, killer));
        }
        SimRequest::PicklockResult {
            player,
            success,
            broken,
        } => {
            worker.call_instance_arg2("g_picklock", player, i32::from(success), i32::from(broken));
        }
        SimRequest::PassivePerception {
            receivers,
            source,
            other,
            victim,
            perception,
        } => {
            worker.run(move |script| {
                for receiver in receivers {
                    if receiver == source {
                        continue;
                    }
                    script.run_passive_perception(receiver, source, other, victim, perception);
                }
            });
        }
        SimRequest::RequestJournalTopics => {
            let Some(messages) = messages else {
                return;
            };
            let sender = messages.refresh_journal_topics.clone();
            worker.run(move |script| {
                sender.send(RefreshJournalTopics {
                    topics: script.journal_topics(),
                });
            });
        }
        SimRequest::ForwardDamage(event) => runtime.forward_damage_event(event),
        SimRequest::SendNpcEvent { instance, event } => {
            let event = match event {
                NpcPortEvent::Activated { entity, entry } => NpcEvent::Activated { entity, entry },
                NpcPortEvent::Deactivated(entity) => NpcEvent::Deactivated(entity),
                NpcPortEvent::RoutineEntry(entry) => NpcEvent::RoutineEntry(entry),
                NpcPortEvent::Talk(talking) => NpcEvent::Talk(talking),
                NpcPortEvent::Command(command) => NpcEvent::Command(command),
                NpcPortEvent::ActionsFlushed { request } => NpcEvent::ActionsFlushed { request },
                NpcPortEvent::ActionFinished { seq } => NpcEvent::ActionFinished { seq },
                NpcPortEvent::Died { killer } => NpcEvent::Died { killer },
            };
            runtime.send_npc_event(instance, event);
        }
        SimRequest::ForwardDialog(event) => {
            runtime.forward_dialog_event(dialog_event(event));
        }
        SimRequest::PublishPerception(facts) => runtime.publish_perception_facts(facts),
        SimRequest::StartNpcFlow {
            instance,
            entity,
            entry,
        } => {
            runtime.spawn_npc_flow(instance, npc_flow(runtime.context(), instance, entity));
            runtime.send_npc_event(instance, NpcEvent::Activated { entity, entry });
        }
        SimRequest::CancelNpcFlow { instance } => runtime.cancel_npc_flow(instance),
        SimRequest::StartPerceptionFlow { instance } => {
            let task = runtime.spawn_task(perception_flow(runtime.context(), instance));
            perception.0.insert(instance, task);
        }
        SimRequest::CancelPerceptionFlow { instance } => {
            if let Some(task) = perception.0.remove(&instance) {
                runtime.cancel_task(task);
            }
        }
    }
}

/// Converts the world dialog event into the sim flow event.
fn dialog_event(event: DialogPortEvent) -> ScriptDialogEvent {
    match event {
        DialogPortEvent::Talk {
            npc_from,
            npc_talk_to,
            npc_name,
        } => ScriptDialogEvent::Talk {
            npc_from,
            npc_talk_to,
            npc_name,
        },
        DialogPortEvent::Open {
            npc_from,
            npc_talk_to,
            npc_name,
        } => ScriptDialogEvent::Open {
            npc_from,
            npc_talk_to,
            npc_name,
        },
        DialogPortEvent::RefreshRoots {
            npc_from,
            npc_talk_to,
        } => ScriptDialogEvent::RefreshRoots {
            npc_from,
            npc_talk_to,
        },
        DialogPortEvent::ChooseOption {
            npc_from,
            npc_talk_to,
            sequence_function_id,
            info_instance_id,
            from_sub_choices,
            trade,
        } => ScriptDialogEvent::ChooseOption {
            npc_from,
            npc_talk_to,
            sequence_function_id,
            info_instance_id,
            from_sub_choices,
            trade,
        },
        DialogPortEvent::Closed => ScriptDialogEvent::Closed,
    }
}
