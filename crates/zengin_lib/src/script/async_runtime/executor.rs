use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use bevy::log::warn;

use super::futures::SleepClock;
use super::shared::RuntimeShared;
use super::types::{
    NpcEvent, ScriptDamageEvent, ScriptDialogEvent, ScriptInputAction, ScriptTaskId,
};
use crate::script::symbol_id::InstanceId;
use crate::script::worker::ScriptCallError;
use zengin_protocol::PerceptionFacts;

pub(super) type FlowFuture =
    Pin<Box<dyn Future<Output = Result<(), ScriptCallError>> + Send + 'static>>;

pub(super) enum RuntimeCommand {
    Spawn(ScriptTaskId, FlowFuture),
    /// Starts the flow of `instance`, replacing any previous one.
    NpcSpawn(ScriptTaskId, InstanceId, FlowFuture),
    Cancel(ScriptTaskId),
    NpcCancel(InstanceId),
    Tick {
        game_seconds: f64,
        real_seconds: f64,
        absolute_minutes: u32,
        minutes_of_day: u32,
    },
    Input(ScriptInputAction),
    Dialog(ScriptDialogEvent),
    Damage(ScriptDamageEvent),
    Perception(PerceptionFacts),
    NpcEvent(InstanceId, NpcEvent),
}

struct TaskWaker {
    id: ScriptTaskId,
    ready: Arc<Mutex<VecDeque<ScriptTaskId>>>,
    thread: Arc<OnceLock<Thread>>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.ready
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(self.id);
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }
}

pub(super) fn run_runtime(
    shared: Arc<RuntimeShared>,
    thread_slot: Arc<OnceLock<Thread>>,
    receiver: Receiver<RuntimeCommand>,
) {
    thread_slot.get_or_init(thread::current);
    let ready: Arc<Mutex<VecDeque<ScriptTaskId>>> = Arc::new(Mutex::new(VecDeque::new()));
    let mut tasks: HashMap<ScriptTaskId, FlowFuture> = HashMap::new();
    let mut npc_tasks: HashMap<InstanceId, ScriptTaskId> = HashMap::new();

    loop {
        poll_ready(&mut tasks, &mut npc_tasks, &ready, &thread_slot);
        loop {
            match receiver.try_recv() {
                Ok(command) => {
                    handle_command(command, &shared, &ready, &mut tasks, &mut npc_tasks);
                    poll_ready(&mut tasks, &mut npc_tasks, &ready, &thread_slot);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        thread::park();
    }
}

fn poll_ready(
    tasks: &mut HashMap<ScriptTaskId, FlowFuture>,
    npc_tasks: &mut HashMap<InstanceId, ScriptTaskId>,
    ready: &Arc<Mutex<VecDeque<ScriptTaskId>>>,
    thread_slot: &Arc<OnceLock<Thread>>,
) {
    loop {
        let id = ready
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        let Some(id) = id else {
            break;
        };
        let Some(task) = tasks.get_mut(&id) else {
            continue;
        };
        let waker = Waker::from(Arc::new(TaskWaker {
            id,
            ready: Arc::clone(ready),
            thread: Arc::clone(thread_slot),
        }));
        let mut context = Context::from_waker(&waker);
        match task.as_mut().poll(&mut context) {
            Poll::Ready(Ok(())) => {
                tasks.remove(&id);
                npc_tasks.retain(|_, task| *task != id);
            }
            Poll::Ready(Err(error)) => {
                warn!("script flow failed: {error:?}");
                tasks.remove(&id);
                npc_tasks.retain(|_, task| *task != id);
            }
            Poll::Pending => {}
        }
    }
}

fn handle_command(
    command: RuntimeCommand,
    shared: &Arc<RuntimeShared>,
    ready: &Arc<Mutex<VecDeque<ScriptTaskId>>>,
    tasks: &mut HashMap<ScriptTaskId, FlowFuture>,
    npc_tasks: &mut HashMap<InstanceId, ScriptTaskId>,
) {
    match command {
        RuntimeCommand::Spawn(id, future) => {
            tasks.insert(id, future);
            ready
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(id);
        }
        RuntimeCommand::NpcSpawn(id, instance, future) => {
            if let Some(previous) = npc_tasks.insert(instance, id) {
                tasks.remove(&previous);
                // Events queued for the replaced flow are stale.
                shared
                    .npc_events
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&instance);
            }
            tasks.insert(id, future);
            ready
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(id);
        }
        RuntimeCommand::Cancel(id) => {
            tasks.remove(&id);
            npc_tasks.retain(|_, task| *task != id);
        }
        RuntimeCommand::NpcCancel(instance) => {
            if let Some(id) = npc_tasks.remove(&instance) {
                tasks.remove(&id);
            }
            shared
                .npc_events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&instance);
        }
        RuntimeCommand::Tick {
            game_seconds,
            real_seconds,
            absolute_minutes,
            minutes_of_day,
        } => {
            shared
                .clock_seconds
                .store(game_seconds.to_bits(), Ordering::Relaxed);
            shared
                .real_clock_seconds
                .store(real_seconds.to_bits(), Ordering::Relaxed);
            shared
                .absolute_minutes
                .store(absolute_minutes, Ordering::Relaxed);
            shared
                .minutes_of_day
                .store(minutes_of_day, Ordering::Relaxed);
            shared
                .input
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            let mut timers = shared.timers.lock().unwrap_or_else(PoisonError::into_inner);
            let mut index = 0;
            while index < timers.len() {
                let now = match timers[index].clock {
                    SleepClock::Game => game_seconds,
                    SleepClock::Real => real_seconds,
                };
                if timers[index].deadline <= now {
                    let entry = timers.swap_remove(index);
                    entry.waker.wake();
                } else {
                    index += 1;
                }
            }
        }
        RuntimeCommand::Input(action) => {
            shared
                .input
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(action);
        }
        RuntimeCommand::Dialog(event) => {
            shared
                .dialog
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
        }
        RuntimeCommand::Damage(event) => {
            shared
                .damage
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
        }
        RuntimeCommand::Perception(facts) => {
            *shared
                .perception
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(facts));
        }
        RuntimeCommand::NpcEvent(instance, event) => {
            shared
                .npc_events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(instance)
                .or_default()
                .push(event);
        }
    }
}
