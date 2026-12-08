use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, OnceLock, PoisonError};
use std::thread::{self, JoinHandle, Thread};

use tracing::warn;

use super::context::ScriptRuntimeContext;
use super::executor::{RuntimeCommand, run_runtime};
use super::shared::RuntimeShared;
use super::types::{NpcEvent, ScriptDialogEvent, ScriptInputAction, ScriptTaskId};
use crate::InstanceId;
use crate::output::ScriptOutputHandle;
use crate::worker::{ScriptCallError, ScriptWorkerHandle};
use zengin_protocol::{EffectSender, HitEvent, PerceptionFacts};

/// Handle to the flow runtime thread.
pub struct ScriptFlowRuntime {
    sender: Option<Sender<RuntimeCommand>>,
    join: Option<JoinHandle<()>>,
    context: ScriptRuntimeContext,
    next_task: AtomicU64,
    thread: Arc<OnceLock<Thread>>,
}

impl ScriptFlowRuntime {
    /// Spawns the flow runtime thread for a script worker and message set.
    pub fn spawn(
        worker: ScriptWorkerHandle,
        output: ScriptOutputHandle,
        effects: EffectSender,
    ) -> Self {
        let shared = Arc::new(RuntimeShared::default());
        let thread = Arc::new(OnceLock::new());
        let context = ScriptRuntimeContext {
            worker,
            output,
            effects,
            shared: Arc::clone(&shared),
        };
        let (sender, receiver) = mpsc::channel();
        let thread_slot = Arc::clone(&thread);
        let join = thread::Builder::new()
            .name("script-flows".to_string())
            .spawn(move || run_runtime(shared, thread_slot, receiver))
            .expect("spawn script flow runtime thread");
        Self {
            sender: Some(sender),
            join: Some(join),
            context,
            next_task: AtomicU64::new(1),
            thread,
        }
    }

    pub fn context(&self) -> ScriptRuntimeContext {
        self.context.clone()
    }

    pub fn spawn_task<F>(&self, future: F) -> ScriptTaskId
    where
        F: Future<Output = Result<(), ScriptCallError>> + Send + 'static,
    {
        let id = ScriptTaskId::new(self.next_task.fetch_add(1, Ordering::Relaxed));
        self.send_command(RuntimeCommand::Spawn(id, Box::pin(future)));
        id
    }

    /// Spawns a flow scoped to the current world. A world restart drops it.
    pub fn spawn_world_task<F>(&self, future: F) -> ScriptTaskId
    where
        F: Future<Output = Result<(), ScriptCallError>> + Send + 'static,
    {
        let id = ScriptTaskId::new(self.next_task.fetch_add(1, Ordering::Relaxed));
        self.send_command(RuntimeCommand::SpawnWorld(id, Box::pin(future)));
        id
    }

    /// Starts the flow of `instance`, replacing a previous one.
    pub fn spawn_npc_flow<F>(&self, instance: InstanceId, future: F) -> ScriptTaskId
    where
        F: Future<Output = Result<(), ScriptCallError>> + Send + 'static,
    {
        let id = ScriptTaskId::new(self.next_task.fetch_add(1, Ordering::Relaxed));
        self.send_command(RuntimeCommand::NpcSpawn(id, instance, Box::pin(future)));
        id
    }

    /// Queues an event for `instance`'s flow and wakes it.
    pub fn send_npc_event(&self, instance: InstanceId, event: NpcEvent) {
        self.send_command(RuntimeCommand::NpcEvent(instance, event));
    }

    /// Cancels the flow of `instance` and drops its queued events.
    pub fn cancel_npc_flow(&self, instance: InstanceId) {
        self.send_command(RuntimeCommand::NpcCancel(instance));
    }

    /// Drops every world scoped flow. Called when the script world is restarted:
    /// they hold instance ids of the previous world, which the new registry
    /// would resolve to unrelated objects.
    pub fn reset_world(&self) {
        self.send_command(RuntimeCommand::Reset);
    }

    pub fn cancel_task(&self, id: ScriptTaskId) {
        self.send_command(RuntimeCommand::Cancel(id));
    }

    /// Advances the in-game and real-time clocks used by sleeps.
    pub fn tick(
        &self,
        game_seconds: f64,
        real_seconds: f64,
        absolute_minutes: u32,
        minutes_of_day: u32,
    ) {
        self.send_command(RuntimeCommand::Tick {
            game_seconds,
            real_seconds,
            absolute_minutes,
            minutes_of_day,
        });
    }

    pub fn forward_input(&self, action: ScriptInputAction) {
        self.send_command(RuntimeCommand::Input(action));
    }

    pub fn forward_dialog_event(&self, event: ScriptDialogEvent) {
        self.send_command(RuntimeCommand::Dialog(event));
    }

    pub fn forward_damage_event(&self, event: HitEvent) {
        self.send_command(RuntimeCommand::Damage(event));
    }

    /// Publishes the ECS sight-cache snapshot to the perception flows.
    pub fn publish_perception_facts(&self, facts: PerceptionFacts) {
        self.send_command(RuntimeCommand::Perception(facts));
    }

    pub fn set_live_instances(&self, instances: impl IntoIterator<Item = InstanceId>) {
        let mut live = self
            .context
            .shared
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        live.clear();
        live.extend(instances);
    }

    pub fn set_perceiving_instances(&self, instances: impl IntoIterator<Item = InstanceId>) {
        let mut perceiving = self
            .context
            .shared
            .perceiving
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        perceiving.clear();
        perceiving.extend(instances);
    }

    pub fn set_player_instance(&self, player: Option<InstanceId>) {
        let value = player.map_or(0, InstanceId::value);
        self.context.shared.player.store(value, Ordering::Relaxed);
    }

    pub fn set_auto_talk(&self, enabled: bool) {
        self.context
            .shared
            .auto_talk
            .store(enabled, Ordering::Relaxed);
    }

    /// Stops the runtime and waits for the poll in flight to finish.
    pub fn shutdown(&mut self) {
        if self.join.is_none() {
            return;
        }
        self.sender.take();
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
        if let Some(join) = self.join.take()
            && let Err(error) = join.join()
        {
            warn!("script flow runtime panicked: {error:?}");
        }
    }

    fn send_command(&self, command: RuntimeCommand) {
        let Some(sender) = &self.sender else {
            warn!("script flow runtime is stopped, dropping command");
            return;
        };
        if sender.send(command).is_err() {
            warn!("script flow runtime is gone");
            return;
        }
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }
}

impl Drop for ScriptFlowRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}
