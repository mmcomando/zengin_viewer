//! Per-instance npc state machine: routine states and their loop cadence.
//!
//! The flow owns the start/loop/end lifecycle. It never touches the ECS; it
//! submits script calls to the worker and exchanges events with the bridge.

use bevy::ecs::entity::Entity;
use bevy::log::debug;

use crate::script::async_runtime::{NpcEvent, NpcWake, ScriptRuntimeContext};
use crate::script::state::{NpcFlowCommand, RoutineEntry, RoutineFunctions};
use crate::script::string_value::StringCanon;
use crate::script::symbol_id::{FunctionId, InstanceId};
use crate::script::worker::ScriptCallError;

/// Engine loop cadence of a running routine state (`ZS_*_loop`), in seconds.
const ROUTINE_LOOP_INTERVAL_SECS: f64 = 1.0;

/// End time of the `C_Npc.start_aistate` fallback state, the engine's
/// `gtime(4, 0)` in game minutes.
const START_AISTATE_END_MINUTES: u32 = 4 * 60;

pub(super) async fn npc_flow(
    context: ScriptRuntimeContext,
    instance: InstanceId,
    entity: Entity,
) -> Result<(), ScriptCallError> {
    let last_now = context.real_seconds();
    NpcFlow {
        instance,
        entity,
        entry: None,
        running: None,
        busy: false,
        talking: false,
        awaiting_flush: None,
        next_flush: 0,
        activated: false,
        last_now,
    }
    .run(&context)
    .await
}

struct RunningState {
    functions: RoutineFunctions,
    ai_state: bool,
    other: Option<InstanceId>,
    state_time: f64,
    way_point: StringCanon,
    end_at: Option<u32>,
    next_loop_at: f64,
}

#[allow(clippy::struct_excessive_bools)]
struct NpcFlow {
    instance: InstanceId,
    entity: Entity,
    entry: Option<RoutineEntry>,
    running: Option<RunningState>,
    busy: bool,
    talking: bool,
    awaiting_flush: Option<u64>,
    next_flush: u64,
    activated: bool,
    last_now: f64,
}

impl NpcFlow {
    async fn run(&mut self, context: &ScriptRuntimeContext) -> Result<(), ScriptCallError> {
        loop {
            self.accumulate_state_time(context);

            if self.running.is_none()
                && self.entry.is_none()
                && self.activated
                && !self.busy
                && !self.talking
                && self.awaiting_flush.is_none()
                && self.try_bootstrap(context).await?
            {
                continue;
            }

            let loop_at = match &self.running {
                Some(running)
                    if !self.busy
                        && self.awaiting_flush.is_none()
                        && (!self.talking || running.ai_state) =>
                {
                    Some(running.next_loop_at)
                }
                _ => None,
            };
            if let Some(deadline) = loop_at {
                let now = context.real_seconds();
                if deadline <= now {
                    self.run_loop(context).await?;
                    continue;
                }
                match context
                    .wait_npc_event_or_sleep_real(self.instance, deadline - now)
                    .await
                {
                    NpcWake::Event(event) => {
                        if !self.handle_event(context, event).await? {
                            return Ok(());
                        }
                    }
                    NpcWake::Timer => {}
                }
            } else {
                let event = context.next_npc_event(self.instance).await;
                if !self.handle_event(context, event).await? {
                    return Ok(());
                }
            }
        }
    }

    fn accumulate_state_time(&mut self, context: &ScriptRuntimeContext) {
        let now = context.real_seconds();
        let delta = (now - self.last_now).max(0.0);
        self.last_now = now;
        if let Some(running) = &mut self.running {
            running.state_time += delta;
        }
    }

    async fn handle_event(
        &mut self,
        context: &ScriptRuntimeContext,
        event: NpcEvent,
    ) -> Result<bool, ScriptCallError> {
        match event {
            NpcEvent::Activated { entity, entry } => {
                self.entity = entity;
                self.entry = entry;
                self.activated = true;
                self.reconcile_entry(context).await?;
            }
            NpcEvent::Deactivated(entity) => {
                if entity == self.entity {
                    self.end_current(context).await?;
                    context
                        .messages()
                        .npc_flow
                        .send(NpcFlowCommand::FlowStopped {
                            instance: self.instance,
                        });
                    return Ok(false);
                }
            }
            NpcEvent::RoutineEntry(entry) => {
                self.entry = entry;
                if !self.talking {
                    self.reconcile_entry(context).await?;
                }
            }
            NpcEvent::Talk(talking) => {
                self.talking = talking;
                if !talking {
                    self.reconcile_entry(context).await?;
                }
            }
            NpcEvent::Busy(busy) => self.busy = busy,
            NpcEvent::ActionsFlushed { request } => {
                if self.awaiting_flush == Some(request) {
                    self.awaiting_flush = None;
                }
            }
            NpcEvent::StartState { state, other } => {
                self.start_ai_state(context, state, other).await?;
            }
            NpcEvent::Died { killer } => {
                self.die(context, killer).await?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    async fn reconcile_entry(
        &mut self,
        context: &ScriptRuntimeContext,
    ) -> Result<(), ScriptCallError> {
        if let Some(running) = &self.running {
            if running.ai_state {
                return Ok(());
            }
            let same = self.entry.as_ref().is_some_and(|entry| {
                entry.state_fn == Some(running.functions.start)
                    && entry.way_point == running.way_point
            });
            if same {
                let now = context.real_seconds();
                if let Some(running) = &mut self.running {
                    running.next_loop_at = now;
                }
                return Ok(());
            }
        }
        let previous = self.running.take();
        let had_previous = previous.is_some();
        let previous = previous.map(|running| (running.functions, running.other));
        let target = self.entry.clone().filter(|entry| entry.state_fn.is_some());
        let instance = self.instance;
        let result = context
            .worker()
            .submit(move |script| {
                if script.npc_state(instance).is_some_and(|npc| npc.live.dead) {
                    return None;
                }
                if let Some((functions, other)) = previous {
                    script.set_state_other(other);
                    script.call_routine_end(instance, functions);
                }
                let entry = target?;
                let state = entry.state_fn?;
                let functions = script.resolve_routine_functions(state);
                script.set_state_other(None);
                script.set_npc_waypoint(instance, entry.way_point_id);
                script.call_routine_start(instance, functions);
                Some((functions, entry))
            })
            .await?;
        if had_previous {
            self.send_state_ended(context);
        }
        let Some((functions, entry)) = result else {
            if had_previous {
                self.flush_actions(context);
            }
            return Ok(());
        };
        let end_at =
            Some(context.absolute_minutes() + entry.minutes_until_stop(context.minutes_of_day()));
        self.running = Some(RunningState {
            functions,
            ai_state: false,
            other: None,
            state_time: 0.0,
            way_point: entry.way_point.clone(),
            end_at,
            next_loop_at: 0.0,
        });
        self.after_start(context);
        Ok(())
    }

    async fn start_ai_state(
        &mut self,
        context: &ScriptRuntimeContext,
        state: FunctionId,
        other: Option<InstanceId>,
    ) -> Result<(), ScriptCallError> {
        // Repeating `AI_StartState` for the running AI state is a no-op; the
        // perception callbacks rely on it to keep the state's timer running.
        if let Some(running) = &self.running
            && running.ai_state
            && running.functions.start == state
        {
            return Ok(());
        }
        let previous = self.running.take();
        let end_at = previous.as_ref().and_then(|running| running.end_at);
        let had_previous = previous.is_some();
        let previous = previous.map(|running| (running.functions, running.other));
        let instance = self.instance;
        let functions = context
            .worker()
            .submit(move |script| {
                if script.npc_state(instance).is_some_and(|npc| npc.live.dead) {
                    return None;
                }
                if let Some((functions, previous_other)) = previous {
                    script.set_state_other(previous_other);
                    script.call_routine_end(instance, functions);
                }
                let functions = script.resolve_routine_functions(state);
                script.set_state_other(other);
                script.call_routine_start(instance, functions);
                Some(functions)
            })
            .await?;
        if had_previous {
            self.send_state_ended(context);
        }
        let Some(functions) = functions else {
            if had_previous {
                self.flush_actions(context);
            }
            return Ok(());
        };
        self.running = Some(RunningState {
            functions,
            ai_state: true,
            other,
            state_time: 0.0,
            way_point: StringCanon::default(),
            end_at,
            next_loop_at: 0.0,
        });
        self.after_start(context);
        Ok(())
    }

    async fn try_bootstrap(
        &mut self,
        context: &ScriptRuntimeContext,
    ) -> Result<bool, ScriptCallError> {
        let instance = self.instance;
        let state = context
            .worker()
            .submit(move |script| {
                if script.npc_state(instance).is_some_and(|npc| npc.live.dead) {
                    return None;
                }
                let npc = script.npc_data(instance.value() as u32)?;
                npc.start_aistate
            })
            .await?;
        let Some(state) = state else {
            return Ok(false);
        };
        debug!(
            "npc({instance}) starting start_aistate state({})",
            state.value()
        );
        let functions = context
            .worker()
            .submit(move |script| {
                let functions = script.resolve_routine_functions(state);
                script.set_state_other(None);
                script.call_routine_start(instance, functions);
                functions
            })
            .await?;
        self.running = Some(RunningState {
            functions,
            ai_state: true,
            other: None,
            state_time: 0.0,
            way_point: StringCanon::default(),
            end_at: Some(context.absolute_minutes() + START_AISTATE_END_MINUTES),
            next_loop_at: 0.0,
        });
        self.after_start(context);
        Ok(true)
    }

    async fn run_loop(&mut self, context: &ScriptRuntimeContext) -> Result<(), ScriptCallError> {
        let Some(running) = &self.running else {
            return Ok(());
        };
        let end_reached = running
            .end_at
            .is_some_and(|end| context.absolute_minutes() >= end);
        let instance = self.instance;
        let functions = running.functions;
        let other = running.other;
        let state_time = running.state_time as i32;
        let (ended, actual) = context
            .worker()
            .submit(move |script| {
                script.set_state_other(other);
                script.set_routine_state_time(instance, state_time);
                let ended = script.call_routine_loop(instance, functions);
                let actual = script.routine_state_time(instance);
                (ended, actual)
            })
            .await?;
        let Some(running) = &mut self.running else {
            return Ok(());
        };
        if let Some(actual) = actual
            && actual != state_time
        {
            // The script reset the state time via `NPC_SetStateTime`.
            running.state_time = f64::from(actual);
        }
        if ended || end_reached {
            let ai_state = running.ai_state;
            self.end_current(context).await?;
            if ai_state {
                // The AI state returned control, resume the scheduled routine.
                self.reconcile_entry(context).await?;
            }
            return Ok(());
        }
        running.next_loop_at = context.real_seconds() + ROUTINE_LOOP_INTERVAL_SECS;
        Ok(())
    }

    async fn end_current(&mut self, context: &ScriptRuntimeContext) -> Result<(), ScriptCallError> {
        let Some(running) = self.running.take() else {
            return Ok(());
        };
        let instance = self.instance;
        let functions = running.functions;
        let other = running.other;
        context
            .worker()
            .submit(move |script| {
                script.set_state_other(other);
                script.call_routine_end(instance, functions);
            })
            .await?;
        self.send_state_ended(context);
        self.flush_actions(context);
        Ok(())
    }

    fn send_state_ended(&self, context: &ScriptRuntimeContext) {
        context
            .messages()
            .npc_flow
            .send(NpcFlowCommand::StateEnded {
                instance: self.instance,
            });
    }

    /// Asks the ECS to forward the requests produced by the last script call and
    /// waits for the acknowledgement before the next decision.
    fn flush_actions(&mut self, context: &ScriptRuntimeContext) {
        self.next_flush += 1;
        let request = self.next_flush;
        self.awaiting_flush = Some(request);
        context
            .messages()
            .npc_flow
            .send(NpcFlowCommand::FlushActions {
                instance: self.instance,
                request,
            });
    }

    async fn die(
        &mut self,
        context: &ScriptRuntimeContext,
        killer: Option<InstanceId>,
    ) -> Result<(), ScriptCallError> {
        let instance = self.instance;
        // The death state runs the previous state's end hook itself.
        context
            .worker()
            .submit(move |script| {
                script.call_death_state(instance, killer);
                let mut state = script.npc_state_mut(instance);
                state.live.position = None;
                state.equipment.melee = None;
                state.equipment.ranged = None;
                state.equipment.weapon_mode = None;
            })
            .await?;
        self.running = None;
        let npc_flow = &context.messages().npc_flow;
        npc_flow.send(NpcFlowCommand::StateEnded { instance });
        npc_flow.send(NpcFlowCommand::FlowStopped { instance });
        Ok(())
    }

    fn after_start(&mut self, context: &ScriptRuntimeContext) {
        let Some(running) = &self.running else {
            return;
        };
        let ai_state = running.ai_state;
        let state = running.functions.start;
        let npc_flow = &context.messages().npc_flow;
        npc_flow.send(NpcFlowCommand::StateStarted {
            instance: self.instance,
            ai_state,
            state,
        });
        self.flush_actions(context);
    }
}
