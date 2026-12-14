//! Bridges the per-instance npc flows with the ECS: spawns/cancels flows,
//! forwards script enqueues and routine state, and executes the flow's actions.

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;

use crate::instance_index::InstanceIndex;
use crate::messages::{
    AlignToWpChange, AttackChange, ClearAiQueueChange, DialogOutputChange, DodgeChange,
    FinishingMoveChange, FleeChange, GotoChange, GotoFpChange, GotoNpcChange, NpcFlowMessage,
    StandUpChange, StartStateChange, UseItemStateChange, UseMobChange, WaitChange,
};
use crate::npc_actions::{
    AttackAction, DodgeAction, ExecutingActionMarker, FinishingMoveAction, GoToNpcAction,
    GoToWaypointAction, SettleAction, StandUpAction, UseItemStateAction, UseMobAction, WaitAction,
};
use crate::npc_routines::RoutineEntry;
use crate::sim_bridge::ScriptOutputFlush;
use crate::sim_port::{NpcPortEvent, SimPort, SimRequest};
use crate::{AnimationController, DialogUiState, GameNpc, NpcCorpseMarker};
use dev_util::perf_debug;
use zengin_protocol::ActionCommand;
use zengin_protocol::NpcFlowCommand;
use zengin_protocol::StringCanon;
use zengin_protocol::{FunctionId, InstanceId};

/// Upper bound of commands buffered while an instance has no flow.
const MAX_PENDING_COMMANDS: usize = 8;

/// ECS mirror of a running flow state, for systems that react to state
/// changes (standing idle restore, freepoint release, owner election).
#[derive(Component, Debug, Clone, Copy)]
pub struct NpcFlowStateMarker {
    pub ai_state: bool,
    pub state: FunctionId,
    /// The state is the knocked-out (`zs_unconscious`) state.
    pub knocked_out: bool,
}

struct FlowEntry {
    entity: Entity,
    talking: bool,
}

/// Running flows by script instance and commands waiting for a flow.
#[derive(Resource, Default)]
pub struct NpcFlowRegistry {
    flows: HashMap<InstanceId, FlowEntry>,
    pending: HashMap<InstanceId, VecDeque<ActionCommand>>,
}

impl NpcFlowRegistry {
    /// Whether the instance currently has a flow.
    pub fn contains(&self, instance: InstanceId) -> bool {
        self.flows.contains_key(&instance)
    }

    /// Elected entity of the instance's flow, when there is one.
    pub(crate) fn entity(&self, instance: InstanceId) -> Option<Entity> {
        self.flows.get(&instance).map(|flow| flow.entity)
    }

    /// Delivers a command to the instance's flow, buffering it until one exists.
    fn route(&mut self, port: &SimPort, instance: InstanceId, command: ActionCommand) {
        if self.flows.contains_key(&instance) {
            port.send(SimRequest::SendNpcEvent {
                instance,
                event: NpcPortEvent::Command(command),
            });
            return;
        }
        let pending = self.pending.entry(instance).or_default();
        if pending.len() < MAX_PENDING_COMMANDS {
            pending.push_back(command);
        }
    }
}

/// Sequence number of the action each elected entity is executing.
#[derive(Resource, Default)]
struct NpcFlowActionTracker {
    actions: HashMap<Entity, (InstanceId, u64)>,
}

pub struct NpcFlowPlugin;

/// Queues a goto for the instance's flow, used by the replay command that names
/// a waypoint directly.
pub fn enqueue_npc_goto(world: &mut World, instance: InstanceId, waypoint: StringCanon) {
    let Some(registry) = world.get_resource::<NpcFlowRegistry>() else {
        return;
    };
    if !registry.contains(instance) {
        return;
    }
    let Some(port) = world.get_resource::<SimPort>() else {
        return;
    };
    port.send(SimRequest::SendNpcEvent {
        instance,
        event: NpcPortEvent::Command(ActionCommand::Goto(waypoint)),
    });
}

/// Drops the per-world flow bookkeeping. The world teardown despawns the npcs,
/// and `cancel_npc_flows` only runs in game, so the stale instance to entity
/// mapping must not survive into the next world.
pub(crate) fn reset_npc_flows(world: &mut World) {
    if let Some(mut registry) = world.get_resource_mut::<NpcFlowRegistry>() {
        *registry = NpcFlowRegistry::default();
    }
    if let Some(mut tracker) = world.get_resource_mut::<NpcFlowActionTracker>() {
        *tracker = NpcFlowActionTracker::default();
    }
}

impl Plugin for NpcFlowPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NpcFlowRegistry>();
        app.init_resource::<NpcFlowActionTracker>();
        app.add_systems(
            Update,
            (
                cancel_npc_flows,
                spawn_npc_flows.after(cancel_npc_flows),
                forward_routine_entries.after(spawn_npc_flows),
                forward_talk.after(spawn_npc_flows),
                forward_ai_commands.after(ScriptOutputFlush),
                // Routed after the clear queue so a flee of the same batch still
                // lands after the clear, like the other enqueues.
                forward_flee_commands
                    .after(forward_ai_commands)
                    .after(ScriptOutputFlush),
                handle_npc_flow_commands
                    .after(forward_ai_commands)
                    .after(ScriptOutputFlush),
                forward_action_finished,
                drop_flow_states_on_corpse,
            )
                .run_if(in_state(crate::AppState::InGame))
                .run_if(crate::sim_port::sim_port_ready)
                .after(crate::sim_bridge::ScriptChangesApplied),
        );
    }
}

/// Spawns a flow for every near npc. The player gets one too: script actions
/// on the hero (`AI_Dodge` during a talk, `AI_StandUp`, ...) use the same queue
/// and action components as npc actions.
#[allow(clippy::type_complexity)]
fn spawn_npc_flows(
    mut registry: ResMut<NpcFlowRegistry>,
    port: Res<SimPort>,
    npcs: Query<
        (Entity, &GameNpc, Option<&RoutineEntry>),
        (
            Added<AnimationController>,
            Without<ChildOf>,
            Without<NpcCorpseMarker>,
        ),
    >,
) {
    let _perf = perf_debug!();
    for (entity, npc, entry) in &npcs {
        let instance = npc.instance_id();
        if registry.flows.contains_key(&instance) {
            continue;
        }
        port.send(SimRequest::StartNpcFlow {
            instance,
            entity: entity.to_bits(),
            entry: entry.map(|entry| entry.0.clone()),
        });
        registry.flows.insert(
            instance,
            FlowEntry {
                entity,
                talking: false,
            },
        );
        if let Some(pending) = registry.pending.remove(&instance) {
            for command in pending {
                port.send(SimRequest::SendNpcEvent {
                    instance,
                    event: NpcPortEvent::Command(command),
                });
            }
        }
    }
}

fn cancel_npc_flows(
    mut registry: ResMut<NpcFlowRegistry>,
    port: Res<SimPort>,
    mut lost_controllers: RemovedComponents<AnimationController>,
    mut despawned: RemovedComponents<GameNpc>,
) {
    let _perf = perf_debug!();
    // A visual that goes far keeps its instance alive: let the flow run the
    // state's end hook and stop itself.
    for entity in lost_controllers.read() {
        let instance = registry
            .flows
            .iter()
            .find(|(_, flow)| flow.entity == entity)
            .map(|(instance, _)| *instance);
        if let Some(instance) = instance {
            port.send(SimRequest::SendNpcEvent {
                instance,
                event: NpcPortEvent::Deactivated(entity.to_bits()),
            });
        }
    }
    // Despawned entities cannot run their end hook, cancel immediately.
    let despawned: std::collections::HashSet<Entity> = despawned.read().collect();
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
        registry.pending.remove(&instance);
        port.send(SimRequest::CancelNpcFlow { instance });
    }
}

fn forward_routine_entries(
    registry: Res<NpcFlowRegistry>,
    port: Res<SimPort>,
    changed: Query<(Entity, &GameNpc, &RoutineEntry), Changed<RoutineEntry>>,
    mut removed: RemovedComponents<RoutineEntry>,
    npcs: Query<&GameNpc>,
) {
    let _perf = perf_debug!();
    for (entity, npc, entry) in &changed {
        let instance = npc.instance_id();
        if registry.entity(instance) == Some(entity) {
            port.send(SimRequest::SendNpcEvent {
                instance,
                event: NpcPortEvent::RoutineEntry(Some(entry.0.clone())),
            });
        }
    }
    for entity in removed.read() {
        let Ok(npc) = npcs.get(entity) else {
            continue;
        };
        let instance = npc.instance_id();
        if registry.entity(instance) == Some(entity) {
            port.send(SimRequest::SendNpcEvent {
                instance,
                event: NpcPortEvent::RoutineEntry(None),
            });
        }
    }
}

fn forward_talk(
    mut registry: ResMut<NpcFlowRegistry>,
    dialog: Res<DialogUiState>,
    port: Res<SimPort>,
    entries: Query<&RoutineEntry>,
) {
    let _perf = perf_debug!();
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
            let entry = entries.get(entry.entity).ok().map(|entry| entry.0.clone());
            port.send(SimRequest::SendNpcEvent {
                instance: *instance,
                event: NpcPortEvent::RoutineEntry(entry),
            });
            port.send(SimRequest::SendNpcEvent {
                instance: *instance,
                event: NpcPortEvent::Talk(false),
            });
            continue;
        }
        port.send(SimRequest::SendNpcEvent {
            instance: *instance,
            event: NpcPortEvent::Talk(true),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn forward_ai_commands(
    mut registry: ResMut<NpcFlowRegistry>,
    port: Res<SimPort>,
    mut goto: MessageReader<GotoChange>,
    mut goto_fp: MessageReader<GotoFpChange>,
    mut goto_npc: MessageReader<GotoNpcChange>,
    mut attack: MessageReader<AttackChange>,
    mut finishing_move: MessageReader<FinishingMoveChange>,
    mut use_mob: MessageReader<UseMobChange>,
    mut use_item: MessageReader<UseItemStateChange>,
    mut wait: MessageReader<WaitChange>,
    mut stand_up: MessageReader<StandUpChange>,
    mut dodge: MessageReader<DodgeChange>,
    mut align: MessageReader<AlignToWpChange>,
    mut start_state: MessageReader<StartStateChange>,
    mut clear: MessageReader<ClearAiQueueChange>,
    mut dialog_output: MessageReader<DialogOutputChange>,
) {
    let _perf = perf_debug!();
    // The output barrier is queued at the first `AI_Output` of a dialog call,
    // so it must land before the actions the call emits after the lines.
    for change in dialog_output.read() {
        registry.route(&port, change.instance_id, ActionCommand::DialogOutput);
    }
    // Keep the engine order: a clear drops everything before the enqueues of
    // the same batch are queued.
    for change in clear.read() {
        registry.route(&port, change.instance_id, ActionCommand::ClearQueue);
    }
    for change in start_state.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::StartState {
                state: change.state,
                other: change.other,
            },
        );
    }
    for change in stand_up.read() {
        registry.route(&port, change.instance_id, ActionCommand::StandUp);
    }
    for change in dodge.read() {
        registry.route(&port, change.instance_id, ActionCommand::Dodge);
    }

    for change in goto.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::GotoRaw(change.waypoint),
        );
    }
    for change in goto_fp.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::Goto(change.point_name.clone()),
        );
    }
    for change in goto_npc.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::GotoNpc(change.target),
        );
    }
    for change in align.read() {
        registry.route(&port, change.instance_id, ActionCommand::AlignToWp);
    }
    for change in attack.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::Attack(change.target),
        );
    }
    for change in finishing_move.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::FinishingMove(change.target),
        );
    }
    for change in use_mob.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::UseMob {
                scheme: change.mob_name.clone(),
                state: change.state,
            },
        );
    }
    for change in use_item.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::UseItemState {
                item: change.item,
                scheme: change.scheme.clone(),
                state: change.state,
            },
        );
    }
    for change in wait.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::Wait {
                milliseconds: change.milliseconds,
            },
        );
    }
}

fn forward_flee_commands(
    mut registry: ResMut<NpcFlowRegistry>,
    port: Res<SimPort>,
    mut flee: MessageReader<FleeChange>,
) {
    let _perf = perf_debug!();
    for change in flee.read() {
        registry.route(
            &port,
            change.instance_id,
            ActionCommand::Flee(change.target),
        );
    }
}

fn handle_npc_flow_commands(
    mut commands: Commands,
    mut received: MessageReader<NpcFlowMessage>,
    mut registry: ResMut<NpcFlowRegistry>,
    mut tracker: ResMut<NpcFlowActionTracker>,
    index: Res<InstanceIndex>,
    port: Res<SimPort>,
) {
    let _perf = perf_debug!();
    for message in received.read() {
        match &message.0 {
            NpcFlowCommand::StateStarted {
                instance,
                ai_state,
                state,
                knocked_out,
            } => {
                if let Some(entity) = registry.entity(*instance) {
                    commands.entity(entity).insert(NpcFlowStateMarker {
                        ai_state: *ai_state,
                        state: *state,
                        knocked_out: *knocked_out,
                    });
                }
            }
            NpcFlowCommand::StateEnded { instance } => {
                if let Some(entity) = registry.entity(*instance) {
                    commands.entity(entity).remove::<NpcFlowStateMarker>();
                }
            }
            NpcFlowCommand::FlowStopped { instance } => {
                registry.flows.remove(instance);
            }
            NpcFlowCommand::FlushActions { instance, request } => {
                port.send(SimRequest::SendNpcEvent {
                    instance: *instance,
                    event: NpcPortEvent::ActionsFlushed { request: *request },
                });
            }
            NpcFlowCommand::BeginAction {
                instance,
                seq,
                action,
            } => {
                begin_action(
                    &mut commands,
                    &mut tracker,
                    &registry,
                    &index,
                    &port,
                    *instance,
                    *seq,
                    action,
                );
            }
            NpcFlowCommand::CancelAction { instance, .. } => {
                if let Some(entity) = registry.entity(*instance) {
                    commands.entity(entity).remove::<ExecutingActionMarker>();
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn begin_action(
    commands: &mut Commands,
    tracker: &mut NpcFlowActionTracker,
    registry: &NpcFlowRegistry,
    index: &InstanceIndex,
    port: &SimPort,
    instance: InstanceId,
    seq: u64,
    action: &ActionCommand,
) {
    let Some(entity) = registry.entity(instance) else {
        port.send(SimRequest::SendNpcEvent {
            instance,
            event: NpcPortEvent::ActionFinished { seq },
        });
        return;
    };
    match action {
        ActionCommand::Goto(way_point) => {
            commands.entity(entity).insert((
                GoToWaypointAction {
                    waypoint: way_point.clone(),
                },
                ExecutingActionMarker,
            ));
        }
        ActionCommand::GotoNpc(target) => {
            let Some(&target) = index.npcs(*target).first() else {
                port.send(SimRequest::SendNpcEvent {
                    instance,
                    event: NpcPortEvent::ActionFinished { seq },
                });
                return;
            };
            commands.entity(entity).insert((
                GoToNpcAction {
                    target,
                    flee: false,
                },
                ExecutingActionMarker,
            ));
        }
        ActionCommand::Attack(target) => {
            let Some(&target) = index.npcs(*target).first() else {
                port.send(SimRequest::SendNpcEvent {
                    instance,
                    event: NpcPortEvent::ActionFinished { seq },
                });
                return;
            };
            commands
                .entity(entity)
                .insert((AttackAction::new(target), ExecutingActionMarker));
        }
        ActionCommand::FinishingMove(target) => {
            let Some(&target) = index.npcs(*target).first() else {
                port.send(SimRequest::SendNpcEvent {
                    instance,
                    event: NpcPortEvent::ActionFinished { seq },
                });
                return;
            };
            commands
                .entity(entity)
                .insert((FinishingMoveAction::new(target), ExecutingActionMarker));
        }
        ActionCommand::UseMob { scheme, state } => {
            commands.entity(entity).insert((
                UseMobAction::npc(scheme.clone(), *state),
                ExecutingActionMarker,
            ));
        }
        ActionCommand::UseItemState {
            item,
            scheme,
            state,
        } => {
            commands.entity(entity).insert((
                UseItemStateAction {
                    item: *item,
                    scheme: scheme.clone(),
                    state: *state,
                    once: false,
                },
                ExecutingActionMarker,
            ));
        }
        ActionCommand::Wait { milliseconds } => {
            commands.entity(entity).insert((
                WaitAction {
                    remaining: *milliseconds as f32 / 1000.0,
                },
                ExecutingActionMarker,
            ));
        }
        ActionCommand::StandUp => {
            commands
                .entity(entity)
                .insert((StandUpAction, ExecutingActionMarker));
        }
        ActionCommand::Dodge => {
            commands
                .entity(entity)
                .insert((DodgeAction::default(), ExecutingActionMarker));
        }
        ActionCommand::Flee(target) => {
            let Some(&target) = index.npcs(*target).first() else {
                port.send(SimRequest::SendNpcEvent {
                    instance,
                    event: NpcPortEvent::ActionFinished { seq },
                });
                return;
            };
            commands
                .entity(entity)
                .insert((GoToNpcAction { target, flee: true }, ExecutingActionMarker));
        }
        ActionCommand::Settle => {
            commands
                .entity(entity)
                .insert((SettleAction::default(), ExecutingActionMarker));
        }
        ActionCommand::GotoRaw(_)
        | ActionCommand::AlignToWp
        | ActionCommand::DialogOutput
        | ActionCommand::StartState { .. }
        | ActionCommand::ClearQueue => {
            warn!("npc flow sent a non-executable action: {action:?}");
            port.send(SimRequest::SendNpcEvent {
                instance,
                event: NpcPortEvent::ActionFinished { seq },
            });
            return;
        }
    }
    tracker.actions.insert(entity, (instance, seq));
}

fn forward_action_finished(
    mut removed: RemovedComponents<ExecutingActionMarker>,
    mut tracker: ResMut<NpcFlowActionTracker>,
    port: Res<SimPort>,
) {
    let _perf = perf_debug!();
    for entity in removed.read() {
        let Some((instance, seq)) = tracker.actions.remove(&entity) else {
            continue;
        };
        port.send(SimRequest::SendNpcEvent {
            instance,
            event: NpcPortEvent::ActionFinished { seq },
        });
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
