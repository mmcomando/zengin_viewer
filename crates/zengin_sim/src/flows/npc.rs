//! Per-instance npc state machine: routine states and their action queue.
//!
//! The flow owns the start/loop/end lifecycle and the ordering of ai actions.
//! It never touches the ECS; it submits script calls to the worker, exchanges
//! events with the bridge and asks the ECS to execute one action at a time.

use tracing::{debug, warn};

use crate::NpcFlowCommand;
use crate::StringCanon;
use crate::async_runtime::{ActionCommand, NpcEvent, NpcWake, ScriptRuntimeContext};
use crate::state::{RoutineEntry, RoutineFunctions};
use crate::worker::ScriptCallError;
use crate::{FunctionId, InstanceId, StringId};

use super::actions::{ActionQueue, QueuedAction};

/// Engine loop cadence of a running routine state (`ZS_*_loop`), in seconds.
const ROUTINE_LOOP_INTERVAL_SECS: f64 = 1.0;

/// End time of the `C_Npc.start_aistate` fallback state, the engine's
/// `gtime(4, 0)` in game minutes.
const START_AISTATE_END_MINUTES: u32 = 4 * 60;

pub async fn npc_flow(
    context: ScriptRuntimeContext,
    instance: InstanceId,
    entity: u64,
) -> Result<(), ScriptCallError> {
    let last_now = context.real_seconds();
    NpcFlow {
        instance,
        entity,
        entry: None,
        running: None,
        queue: ActionQueue::default(),
        executing: None,
        next_seq: 0,
        talking: false,
        awaiting_flush: None,
        next_flush: 0,
        attack_after_flush: None,
        resume_routine: false,
        settle_pending: false,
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
    /// This is the `zs_unconscious` state; its end clears the sim flag.
    knocked_out: bool,
}

#[allow(clippy::struct_excessive_bools)]
struct NpcFlow {
    instance: InstanceId,
    entity: u64,
    entry: Option<RoutineEntry>,
    running: Option<RunningState>,
    queue: ActionQueue,
    executing: Option<(u64, QueuedAction)>,
    next_seq: u64,
    talking: bool,
    awaiting_flush: Option<u64>,
    next_flush: u64,
    attack_after_flush: Option<InstanceId>,
    /// An AI state ended; resume the scheduled routine once its pending
    /// actions are drained. A queued AI state start (e.g. the `zs_attack` of
    /// `b_attack`) has to win over that resumption.
    resume_routine: bool,
    /// The previous real action finished; hold the next one for a settle so the
    /// sim<->ECS messages can settle first.
    settle_pending: bool,
    activated: bool,
    last_now: f64,
}

impl NpcFlow {
    async fn run(&mut self, context: &ScriptRuntimeContext) -> Result<(), ScriptCallError> {
        loop {
            self.accumulate_state_time(context);
            self.pump_actions(context).await?;

            if self.resume_routine
                && self.running.is_none()
                && self.awaiting_flush.is_none()
                && !self.busy()
            {
                self.resume_routine = false;
                self.reconcile_entry(context).await?;
                continue;
            }

            if self.running.is_none()
                && self.entry.is_none()
                && self.activated
                && !self.busy()
                && !self.talking
                && self.awaiting_flush.is_none()
                && self.try_bootstrap(context).await?
            {
                continue;
            }

            let loop_at = match &self.running {
                Some(running)
                    if !self.busy()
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

    fn busy(&self) -> bool {
        !self.queue.is_empty() || self.executing.is_some()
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
                    self.clear_actions(context);
                    self.end_current(context).await?;
                    context.send_output(crate::ScriptOutput::NpcFlow(
                        NpcFlowCommand::FlowStopped {
                            instance: self.instance,
                        },
                    ));
                    return Ok(false);
                }
            }
            NpcEvent::RoutineEntry(entry) => {
                let previous_way_point = self.entry.as_ref().map(|entry| entry.way_point.clone());
                self.entry = entry;
                if !self.talking {
                    self.reconcile_entry(context).await?;
                }
                let way_point = self.entry.as_ref().map(|entry| entry.way_point.clone());
                if way_point != previous_way_point {
                    self.queue_routine_waypoint(context, way_point);
                }
            }
            NpcEvent::Talk(talking) => {
                self.talking = talking;
                if talking {
                    // Stop movement, but keep a state start the dialog's own
                    // info queued (`b_attack` -> `zs_attack`): clearing it here
                    // makes the npc resume its routine and re-open the dialog.
                    self.queue.retain_start_states();
                    self.cancel_executing(context);
                } else {
                    self.reconcile_entry(context).await?;
                }
            }
            NpcEvent::Command(command) => {
                self.enqueue_command(context, command).await?;
            }
            NpcEvent::DialogLinesFinished => {
                if matches!(self.queue.front(), Some(QueuedAction::DialogOutput)) {
                    self.queue.pop_front();
                }
            }
            NpcEvent::ActionFinished { seq } => {
                if self
                    .executing
                    .as_ref()
                    .is_some_and(|(executing, _)| *executing == seq)
                {
                    let finished = self.executing.take();
                    let was_settle =
                        finished.is_some_and(|(_, action)| matches!(action, QueuedAction::Settle));
                    // The settle itself must not request another settle.
                    if !was_settle {
                        self.settle_pending = true;
                    }
                }
            }
            NpcEvent::ActionsFlushed { request } => {
                if self.awaiting_flush == Some(request) {
                    self.awaiting_flush = None;
                    if let Some(target) = self.attack_after_flush.take()
                        && !self.queue.has_attack(target)
                    {
                        self.queue.push_attack(target);
                    }
                }
            }
            NpcEvent::Died { killer } => {
                self.clear_actions(context);
                self.die(context, killer).await?;
                return Ok(false);
            }
            NpcEvent::KnockedOut { killer } => {
                self.clear_actions(context);
                self.knock_out(context, killer).await?;
            }
        }
        Ok(true)
    }

    async fn pump_actions(
        &mut self,
        context: &ScriptRuntimeContext,
    ) -> Result<(), ScriptCallError> {
        if self.awaiting_flush.is_some() || self.executing.is_some() {
            return Ok(());
        }
        // Two script actions never start back to back: the previous action just
        // finished and the next one is already queued, so run a short settle
        // first. It leaves the ECS with the action slot occupied for a few
        // frames, which gives the sim<->ECS message round trip time to settle.
        if self.settle_pending {
            self.settle_pending = false;
            if matches!(self.queue.front(), Some(action) if action_command(action).is_some()) {
                let seq = self.next_seq;
                self.next_seq += 1;
                context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::BeginAction {
                    instance: self.instance,
                    seq,
                    action: ActionCommand::Settle,
                }));
                self.executing = Some((seq, QueuedAction::Settle));
                return Ok(());
            }
        }
        // The engine queues `AI_Output` into the npc aiQueue and only continues
        // after the line finished, so later actions wait for the dialog lines.
        if matches!(self.queue.front(), Some(QueuedAction::DialogOutput)) {
            return Ok(());
        }
        let Some(action) = self.queue.pop_front() else {
            return Ok(());
        };
        if let QueuedAction::StartState {
            state: start_state,
            other: start_other,
        } = &action
        {
            let attack =
                start_other.is_some() && self.is_attack_state(context, *start_state).await?;
            self.start_ai_state(context, *start_state, *start_other)
                .await?;
            if attack {
                self.attack_after_flush = *start_other;
            }
            return Ok(());
        }
        let Some(command) = action_command(&action) else {
            return Ok(());
        };
        let seq = self.next_seq;
        self.next_seq += 1;
        context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::BeginAction {
            instance: self.instance,
            seq,
            action: command,
        }));
        self.executing = Some((seq, action));
        Ok(())
    }

    async fn is_attack_state(
        &self,
        context: &ScriptRuntimeContext,
        state: FunctionId,
    ) -> Result<bool, ScriptCallError> {
        let symbol = state.symbol();
        let name = context
            .worker()
            .submit(move |script| script.call_get_name(symbol))
            .await?;
        Ok(name.eq_ignore_ascii_case("zs_attack"))
    }

    async fn enqueue_command(
        &mut self,
        context: &ScriptRuntimeContext,
        command: ActionCommand,
    ) -> Result<(), ScriptCallError> {
        match command {
            ActionCommand::GotoRaw(id) => {
                if id == 0 {
                    return Ok(());
                }
                let Some(id) = StringId::new(id) else {
                    warn!("AI_GoToWP with invalid waypoint string id({id})");
                    return Ok(());
                };
                let name = context
                    .worker()
                    .submit(move |script| script.get_canon_string(id))
                    .await?;
                let Some(name) = name else {
                    warn!("AI_GoToWP with unknown waypoint string id({})", id.value());
                    return Ok(());
                };
                self.queue_goto(context, name);
            }
            ActionCommand::Goto(name) => self.queue_goto(context, name),
            ActionCommand::GotoNpc(target) => {
                self.queue.push_goto_npc(target);
            }
            ActionCommand::Attack(target) => {
                self.queue.push_attack(target);
            }
            ActionCommand::FinishingMove(target) => {
                self.queue.push_finishing_move(target);
            }
            ActionCommand::DialogOutput => {
                self.queue.push_dialog_output();
            }
            ActionCommand::UseMob { scheme, state } => {
                self.queue.push_use_mob(scheme, state);
            }
            ActionCommand::UseItemState {
                item,
                scheme,
                state,
            } => {
                self.queue.push_use_item_state(item, scheme, state);
            }
            ActionCommand::Wait { milliseconds } => {
                if milliseconds > 0 {
                    self.queue.push_wait(milliseconds as f32 / 1000.0);
                }
            }
            ActionCommand::StandUp => {
                self.queue.push_stand_up();
            }
            ActionCommand::Dodge => {
                self.queue.push_dodge();
            }
            ActionCommand::Flee(target) => {
                self.queue.push_flee(target);
            }
            // Synthesized by the flow itself, a script never sends it.
            ActionCommand::Settle => {}
            ActionCommand::AlignToWp => {
                let way_point = self.entry.as_ref().map(|entry| entry.way_point.clone());
                if let Some(way_point) =
                    way_point.filter(|way_point| !way_point.as_str().is_empty())
                {
                    self.queue_goto(context, way_point);
                }
            }
            ActionCommand::StartState { state, other } => {
                self.queue.push_start_state(state, other);
            }
            ActionCommand::ClearQueue => self.clear_actions(context),
        }
        Ok(())
    }

    /// A new destination replaces a queued goto and cancels one that is running.
    fn queue_goto(&mut self, context: &ScriptRuntimeContext, way_point: StringCanon) {
        if self
            .executing
            .as_ref()
            .is_some_and(|(_, action)| matches!(action, QueuedAction::GoTo(_)))
        {
            self.cancel_executing(context);
        }
        self.queue.push_goto(way_point);
    }

    fn queue_routine_waypoint(
        &mut self,
        context: &ScriptRuntimeContext,
        way_point: Option<StringCanon>,
    ) {
        if self.talking || self.busy() {
            return;
        }
        if self
            .running
            .as_ref()
            .is_some_and(|running| running.ai_state)
        {
            return;
        }
        let Some(way_point) = way_point.filter(|way_point| !way_point.as_str().is_empty()) else {
            return;
        };
        self.queue_goto(context, way_point);
    }

    fn clear_actions(&mut self, context: &ScriptRuntimeContext) {
        self.queue.clear();
        self.attack_after_flush = None;
        self.cancel_executing(context);
    }

    fn cancel_executing(&mut self, context: &ScriptRuntimeContext) {
        let Some((seq, _)) = self.executing.take() else {
            return;
        };
        context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::CancelAction {
            instance: self.instance,
            seq,
        }));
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
                if script
                    .npc_state(instance)
                    .is_some_and(|npc| npc.live.dead || npc.live.knocked_out)
                {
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
            knocked_out: false,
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
                if script
                    .npc_state(instance)
                    .is_some_and(|npc| npc.live.dead || npc.live.knocked_out)
                {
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
            knocked_out: false,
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
                // The player flow only carries script actions; its
                // `start_aistate` is the hero's idle state, not a routine.
                if Some(instance) == script.player_instance() {
                    return None;
                }
                if script
                    .npc_state(instance)
                    .is_some_and(|npc| npc.live.dead || npc.live.knocked_out)
                {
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
            knocked_out: false,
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
                // The routine resumes after the flush, unless the state end
                // queued a new AI state start (`b_attack`). Starting the
                // routine here would queue its walk action ahead of that
                // pending start and carry the npc out of the fight.
                self.resume_routine = true;
            }
            return Ok(());
        }
        running.next_loop_at = context.real_seconds() + ROUTINE_LOOP_INTERVAL_SECS;
        self.flush_actions(context);
        Ok(())
    }

    async fn end_current(&mut self, context: &ScriptRuntimeContext) -> Result<(), ScriptCallError> {
        let Some(running) = self.running.take() else {
            return Ok(());
        };
        let instance = self.instance;
        let functions = running.functions;
        let other = running.other;
        let knocked_out = running.knocked_out;
        context
            .worker()
            .submit(move |script| {
                script.set_state_other(other);
                script.call_routine_end(instance, functions);
                if knocked_out {
                    script.set_knocked_out(instance, false);
                }
            })
            .await?;
        self.send_state_ended(context);
        self.flush_actions(context);
        Ok(())
    }

    async fn die(
        &mut self,
        context: &ScriptRuntimeContext,
        killer: Option<InstanceId>,
    ) -> Result<(), ScriptCallError> {
        let instance = self.instance;
        // Unlike `end_current`, the death path skips the previous state's end
        // hook, like the engine's `onNoHealth`.
        context
            .worker()
            .submit(move |script| {
                script.finish_death(instance, killer);
            })
            .await?;
        self.running = None;
        context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::StateEnded {
            instance,
        }));
        context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::FlowStopped {
            instance,
        }));
        Ok(())
    }

    /// Installs and starts `zs_unconscious`, skipping the previous state's end
    /// hook like the engine's `onNoHealth`. The flow keeps looping the state so
    /// its wake-up timer can end it.
    async fn knock_out(
        &mut self,
        context: &ScriptRuntimeContext,
        killer: Option<InstanceId>,
    ) -> Result<(), ScriptCallError> {
        let instance = self.instance;
        let functions = context
            .worker()
            .submit(move |script| script.call_unconscious_state(instance, killer))
            .await?;
        let Some(functions) = functions else {
            warn!(
                "No zs_unconscious script function, npc({instance}) stays knocked out without state"
            );
            return Ok(());
        };
        self.running = Some(RunningState {
            functions,
            ai_state: true,
            other: killer,
            state_time: 0.0,
            way_point: StringCanon::default(),
            end_at: None,
            next_loop_at: 0.0,
            knocked_out: true,
        });
        self.after_start(context);
        Ok(())
    }

    fn send_state_ended(&self, context: &ScriptRuntimeContext) {
        context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::StateEnded {
            instance: self.instance,
        }));
    }

    /// Asks the ECS to forward the requests produced by the last script call and
    /// waits for the acknowledgement before the next decision.
    fn flush_actions(&mut self, context: &ScriptRuntimeContext) {
        self.next_flush += 1;
        let request = self.next_flush;
        self.awaiting_flush = Some(request);
        context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::FlushActions {
            instance: self.instance,
            request,
        }));
    }

    fn after_start(&mut self, context: &ScriptRuntimeContext) {
        let Some(running) = &self.running else {
            return;
        };
        let ai_state = running.ai_state;
        let state = running.functions.start;
        let knocked_out = running.knocked_out;
        context.send_output(crate::ScriptOutput::NpcFlow(NpcFlowCommand::StateStarted {
            instance: self.instance,
            ai_state,
            state,
            knocked_out,
        }));
        self.flush_actions(context);
    }
}

fn action_command(action: &QueuedAction) -> Option<ActionCommand> {
    Some(match action {
        QueuedAction::GoTo(way_point) => ActionCommand::Goto(way_point.clone()),
        QueuedAction::GotoNpc(target) => ActionCommand::GotoNpc(*target),
        QueuedAction::Attack(target) => ActionCommand::Attack(*target),
        QueuedAction::FinishingMove(target) => ActionCommand::FinishingMove(*target),
        QueuedAction::UseMob { scheme, state } => ActionCommand::UseMob {
            scheme: scheme.clone(),
            state: *state,
        },
        QueuedAction::UseItemState {
            item,
            scheme,
            state,
        } => ActionCommand::UseItemState {
            item: *item,
            scheme: scheme.clone(),
            state: *state,
        },
        QueuedAction::Wait { remaining } => ActionCommand::Wait {
            milliseconds: (remaining * 1000.0) as i32,
        },
        QueuedAction::Settle => ActionCommand::Settle,
        QueuedAction::StandUp => ActionCommand::StandUp,
        QueuedAction::Dodge => ActionCommand::Dodge,
        QueuedAction::Flee(target) => ActionCommand::Flee(*target),
        QueuedAction::DialogOutput | QueuedAction::StartState { .. } => return None,
    })
}
