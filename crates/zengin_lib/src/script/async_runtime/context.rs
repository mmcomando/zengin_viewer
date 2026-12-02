use std::collections::HashSet;
use std::future::Future;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use super::futures::{
    NpcWake, SleepClock, SleepFuture, WaitDamageEvent, WaitDialogEvent, WaitInput, WaitNpcEvent,
    WaitNpcEventOrSleep,
};
use super::shared::RuntimeShared;
use super::types::{NpcEvent, ScriptDialogEvent, ScriptInputAction};
use crate::script::output::ScriptOutputHandle;
use crate::script::symbol_id::{InstanceId, NpcObjectId};
use crate::script::worker::ScriptWorkerHandle;
use zengin_protocol::{EffectSender, HitEvent, SimEffect};
use zengin_sim::ScriptOutput;

/// Cloneable runtime handle captured by spawned flows.
#[derive(Clone)]
pub struct ScriptRuntimeContext {
    pub(super) worker: ScriptWorkerHandle,
    pub(super) output: ScriptOutputHandle,
    pub(super) effects: EffectSender,
    pub(super) shared: Arc<RuntimeShared>,
}

impl ScriptRuntimeContext {
    pub fn worker(&self) -> &ScriptWorkerHandle {
        &self.worker
    }

    pub fn output(&self) -> &ScriptOutputHandle {
        &self.output
    }

    /// Queues one request for the world.
    pub fn send_output(&self, output: ScriptOutput) {
        self.output().send(output);
    }

    /// Sends one effect to the ECS. A closed channel means the ECS is gone,
    /// which is safe during shutdown; the effect is dropped.
    pub fn send_effect(&self, effect: SimEffect) {
        drop(self.effects.send(effect));
    }

    /// Waits `seconds` of in-game time. Paused game time does not advance it.
    pub fn sleep(&self, seconds: f64) -> impl Future<Output = ()> {
        SleepFuture::new(&self.shared, SleepClock::Game, seconds)
    }

    /// Waits `seconds` of real (frame) time, unaffected by the game-time speed.
    pub fn sleep_real(&self, seconds: f64) -> impl Future<Output = ()> {
        SleepFuture::new(&self.shared, SleepClock::Real, seconds)
    }

    /// Waits for the next press among `actions`.
    pub fn next_input(
        &self,
        actions: &'static [ScriptInputAction],
    ) -> impl Future<Output = ScriptInputAction> {
        WaitInput {
            shared: Arc::clone(&self.shared),
            actions,
        }
    }

    /// Waits for the next dialog event forwarded by the ECS.
    pub fn next_dialog_event(&self) -> impl Future<Output = ScriptDialogEvent> {
        WaitDialogEvent {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Waits for the next damage request forwarded by the ECS.
    pub fn next_damage_event(&self) -> impl Future<Output = HitEvent> {
        WaitDamageEvent {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Waits for the next event addressed to `instance`'s npc flow.
    pub fn next_npc_event(&self, instance: InstanceId) -> impl Future<Output = NpcEvent> {
        WaitNpcEvent {
            shared: Arc::clone(&self.shared),
            instance,
        }
    }

    /// Waits for the next npc event or `seconds` of real time, whichever comes
    /// first.
    pub fn wait_npc_event_or_sleep_real(
        &self,
        instance: InstanceId,
        seconds: f64,
    ) -> impl Future<Output = NpcWake> {
        WaitNpcEventOrSleep::new(&self.shared, instance, seconds)
    }

    /// In-game minutes since day 1, 00:00.
    pub fn absolute_minutes(&self) -> u32 {
        self.shared.absolute_minutes.load(Ordering::Relaxed)
    }

    /// In-game minutes since midnight.
    pub fn minutes_of_day(&self) -> u32 {
        self.shared.minutes_of_day.load(Ordering::Relaxed)
    }

    /// Real elapsed seconds since the runtime started.
    pub fn real_seconds(&self) -> f64 {
        f64::from_bits(self.shared.real_clock_seconds.load(Ordering::Relaxed))
    }

    /// Sight set of `instance` from the latest ECS perception snapshot.
    pub fn perception_seen(&self, instance: InstanceId) -> Option<HashSet<InstanceId>> {
        let facts = self
            .shared
            .perception
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let key = NpcObjectId::from_instance(instance)?;
        Some(
            facts
                .seen
                .get(&key)?
                .iter()
                .map(|id| id.instance())
                .collect(),
        )
    }

    pub fn player_instance(&self) -> Option<InstanceId> {
        InstanceId::new(self.shared.player.load(Ordering::Relaxed))
    }

    pub fn auto_talk(&self) -> bool {
        self.shared.auto_talk.load(Ordering::Relaxed)
    }

    pub fn is_alive(&self, instance: InstanceId) -> bool {
        self.shared
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&instance)
    }

    pub fn is_perceiving(&self, instance: InstanceId) -> bool {
        self.shared
            .perceiving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&instance)
    }
}

pub fn send_log_line(context: &ScriptRuntimeContext, text: impl Into<String>) {
    context.send_output(ScriptOutput::PrintLine(text.into()));
}
