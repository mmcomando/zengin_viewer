//! Bridges the per-instance npc flows with the ECS: spawns/cancels flows,
//! forwards routine/action state and applies the flow's state commands.

mod flow;

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;

use crate::npc_actions::{ExecutingActionMarker, NpcActionQueue, flush_npc_action_queue};
use crate::script::async_runtime::{NpcEvent, ScriptFlowRuntime};
use crate::script::state::{NpcFlowCommand, RoutineEntry};
use crate::script::symbol_id::InstanceId;
use crate::{AnimationController, DialogUiState, GameNpc, NpcCorpseMarker, PlayerCharacter};
use dev_util::perf_debug;
use flow::npc_flow;

/// ECS mirror of a running flow state, for systems that react to state
/// changes (standing idle restore, freepoint release, owner election).
#[derive(Component, Debug, Clone, Copy)]
pub struct NpcFlowStateMarker {
    pub ai_state: bool,
    pub state: crate::script::symbol_id::FunctionId,
}

struct FlowEntry {
    entity: Entity,
    busy: bool,
    talking: bool,
}

/// Running flows by script instance.
#[derive(Resource, Default)]
pub struct NpcFlowRegistry {
    flows: HashMap<InstanceId, FlowEntry>,
}

impl NpcFlowRegistry {
    /// Whether the instance currently has a flow.
    pub fn contains(&self, instance: InstanceId) -> bool {
        self.flows.contains_key(&instance)
    }
}

pub struct NpcFlowPlugin;

impl Plugin for NpcFlowPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NpcFlowRegistry>();
        app.add_systems(
            Update,
            (
                cancel_npc_flows,
                spawn_npc_flows.after(cancel_npc_flows),
                forward_routine_entries.after(spawn_npc_flows),
                forward_talk.after(spawn_npc_flows),
                forward_busy
                    .after(spawn_npc_flows)
                    .after(crate::npc_actions::enqueue_wait_actions)
                    .before(flush_npc_action_queue),
                handle_npc_flow_commands
                    .after(forward_busy)
                    .before(flush_npc_action_queue),
            )
                .run_if(in_state(crate::AppState::InGame))
                .run_if(resource_exists::<ScriptFlowRuntime>)
                .after(crate::script::bridge::ScriptChangesApplied),
        );
        // A flow may finish on death while its entity is still alive; a later
        // activation spawns a replacement.
        app.add_systems(
            Update,
            drop_flow_states_on_corpse
                .run_if(in_state(crate::AppState::InGame))
                .run_if(resource_exists::<ScriptFlowRuntime>),
        );
    }
}

#[allow(clippy::type_complexity)]
fn spawn_npc_flows(
    mut registry: ResMut<NpcFlowRegistry>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    npcs: Query<
        (Entity, &GameNpc, Option<&RoutineEntry>),
        (
            Added<AnimationController>,
            Without<ChildOf>,
            Without<PlayerCharacter>,
            Without<NpcCorpseMarker>,
        ),
    >,
) {
    let _perf = perf_debug!();
    let Some(runtime) = runtime else {
        return;
    };
    for (entity, npc, entry) in &npcs {
        let instance = npc.instance_id();
        if registry.flows.contains_key(&instance) {
            continue;
        }
        runtime.spawn_npc_flow(instance, npc_flow(runtime.context(), instance, entity));
        registry.flows.insert(
            instance,
            FlowEntry {
                entity,
                busy: false,
                talking: false,
            },
        );
        runtime.send_npc_event(
            instance,
            NpcEvent::Activated {
                entity,
                entry: entry.cloned(),
            },
        );
    }
}

fn cancel_npc_flows(
    mut registry: ResMut<NpcFlowRegistry>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    mut lost_controllers: RemovedComponents<AnimationController>,
    mut despawned: RemovedComponents<GameNpc>,
) {
    let _perf = perf_debug!();
    let Some(runtime) = runtime else {
        return;
    };
    // A visual that goes far keeps its instance alive: let the flow run the
    // state's end hook and stop itself.
    for entity in lost_controllers.read() {
        let instance = registry
            .flows
            .iter()
            .find(|(_, flow)| flow.entity == entity)
            .map(|(instance, _)| *instance);
        if let Some(instance) = instance {
            runtime.send_npc_event(instance, NpcEvent::Deactivated(entity));
        }
    }
    // Despawned entities cannot run their end hook, cancel immediately.
    let despawned: HashSet<Entity> = despawned.read().collect();
    if despawned.is_empty() {
        return;
    }
    let cancelled: Vec<InstanceId> = registry
        .flows
        .iter()
        .filter(|(_, entry)| despawned.contains(&entry.entity))
        .map(|(instance, _)| *instance)
        .collect();
    for instance in cancelled {
        registry.flows.remove(&instance);
        runtime.cancel_npc_flow(instance);
    }
}

fn forward_routine_entries(
    registry: Res<NpcFlowRegistry>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    changed: Query<(Entity, &GameNpc, &RoutineEntry), Changed<RoutineEntry>>,
    mut removed: RemovedComponents<RoutineEntry>,
    npcs: Query<&GameNpc>,
) {
    let _perf = perf_debug!();
    let Some(runtime) = runtime else {
        return;
    };
    for (entity, npc, entry) in &changed {
        let instance = npc.instance_id();
        if registry.flows.get(&instance).map(|flow| flow.entity) == Some(entity) {
            runtime.send_npc_event(instance, NpcEvent::RoutineEntry(Some(entry.clone())));
        }
    }
    for entity in removed.read() {
        let Ok(npc) = npcs.get(entity) else {
            continue;
        };
        let instance = npc.instance_id();
        if registry.flows.get(&instance).map(|flow| flow.entity) == Some(entity) {
            runtime.send_npc_event(instance, NpcEvent::RoutineEntry(None));
        }
    }
}

fn forward_talk(
    mut registry: ResMut<NpcFlowRegistry>,
    dialog: Res<DialogUiState>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    mut commands: Commands,
    mut queues: Query<&mut NpcActionQueue>,
    entries: Query<&RoutineEntry>,
) {
    let _perf = perf_debug!();
    let Some(runtime) = runtime else {
        return;
    };
    let talking = dialog.talking_npc();
    for (instance, entry) in &mut registry.flows {
        let talking_npc = talking == Some(*instance);
        if entry.talking == talking_npc {
            continue;
        }
        entry.talking = talking_npc;
        if !talking_npc {
            // The schedule may have moved on while the npc was talking; the
            // entry arrives before the resume so the flow reconciles once.
            let entry = entries.get(entry.entity).ok().cloned();
            runtime.send_npc_event(*instance, NpcEvent::RoutineEntry(entry));
            runtime.send_npc_event(*instance, NpcEvent::Talk(false));
            continue;
        }
        runtime.send_npc_event(*instance, NpcEvent::Talk(true));
        if let Ok(mut queue) = queues.get_mut(entry.entity) {
            queue.clear();
        }
        // Removing the marker cancels the running action and its end system
        // stops the locomotion.
        commands
            .entity(entry.entity)
            .remove::<ExecutingActionMarker>();
    }
}

fn forward_busy(
    mut registry: ResMut<NpcFlowRegistry>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    npcs: Query<(&NpcActionQueue, Has<ExecutingActionMarker>)>,
) {
    let _perf = perf_debug!();
    let Some(runtime) = runtime else {
        return;
    };
    for (instance, entry) in &mut registry.flows {
        let Ok((queue, executing)) = npcs.get(entry.entity) else {
            continue;
        };
        let busy = !queue.is_empty() || executing;
        if entry.busy == busy {
            continue;
        }
        entry.busy = busy;
        runtime.send_npc_event(*instance, NpcEvent::Busy(busy));
    }
}

fn handle_npc_flow_commands(
    mut commands: Commands,
    mut received: MessageReader<NpcFlowCommand>,
    mut registry: ResMut<NpcFlowRegistry>,
    runtime: Option<Res<ScriptFlowRuntime>>,
) {
    let _perf = perf_debug!();
    let Some(runtime) = runtime else {
        return;
    };
    for command in received.read() {
        match *command {
            NpcFlowCommand::StateStarted {
                instance,
                ai_state,
                state,
            } => {
                if let Some(entry) = registry.flows.get(&instance) {
                    commands
                        .entity(entry.entity)
                        .insert(NpcFlowStateMarker { ai_state, state });
                }
            }
            NpcFlowCommand::StateEnded { instance } => {
                if let Some(entry) = registry.flows.get(&instance) {
                    commands.entity(entry.entity).remove::<NpcFlowStateMarker>();
                }
            }
            NpcFlowCommand::FlowStopped { instance } => {
                registry.flows.remove(&instance);
            }
            NpcFlowCommand::FlushActions { instance, request } => {
                runtime.send_npc_event(instance, NpcEvent::ActionsFlushed { request });
            }
        }
    }
}

/// Drops the state mirror of a corpse even if its flow ended in another frame.
fn drop_flow_states_on_corpse(
    mut commands: Commands,
    corpses: Query<Entity, (Added<NpcCorpseMarker>, With<NpcFlowStateMarker>)>,
) {
    let _perf = perf_debug!();
    for entity in &corpses {
        commands.entity(entity).remove::<NpcFlowStateMarker>();
    }
}
