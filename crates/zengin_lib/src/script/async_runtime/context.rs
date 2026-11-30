use std::future::Future;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use super::futures::{
    SleepClock, SleepFuture, WaitDamageEvent, WaitDialogEvent, WaitInput, WaitVisibility,
};
use super::shared::RuntimeShared;
use super::types::{ScriptDamageEvent, ScriptDialogEvent, ScriptInputAction};
use crate::script::state::{PrintLine, ScriptMessages, VisibilityRequest};
use crate::script::symbol_id::InstanceId;
use crate::script::worker::ScriptWorkerHandle;

/// Cloneable runtime handle captured by spawned flows.
#[derive(Clone)]
pub struct ScriptRuntimeContext {
    pub(super) worker: ScriptWorkerHandle,
    pub(super) messages: ScriptMessages,
    pub(super) shared: Arc<RuntimeShared>,
}

impl ScriptRuntimeContext {
    pub fn worker(&self) -> &ScriptWorkerHandle {
        &self.worker
    }

    pub fn messages(&self) -> &ScriptMessages {
        &self.messages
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

    /// Waits until the ECS rebuilt the sight cache of `instance`.
    pub fn visibility_ready(&self, instance: InstanceId) -> impl Future<Output = ()> {
        WaitVisibility {
            shared: Arc::clone(&self.shared),
            instance,
        }
    }

    /// Waits for the next dialog event forwarded by the ECS.
    pub fn next_dialog_event(&self) -> impl Future<Output = ScriptDialogEvent> {
        WaitDialogEvent {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Waits for the next damage request forwarded by the ECS.
    pub fn next_damage_event(&self) -> impl Future<Output = ScriptDamageEvent> {
        WaitDamageEvent {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Asks the ECS to rebuild the sight cache before the next perception scan.
    pub fn request_visibility(&self, instance: InstanceId) {
        self.messages
            .visibility_requests
            .send(VisibilityRequest { instance });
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
    context
        .messages()
        .print_lines
        .send(PrintLine { text: text.into() });
}
