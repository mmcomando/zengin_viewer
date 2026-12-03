//! World-side ends of the typed sim protocol channels.
//!
//! This module only depends on `zengin_protocol` and Bevy. The sim-side
//! adapters (worker, runtime, output port) live in `zengin_app`; the world
//! queues effects/events/control through these endpoints.

use std::sync::{Mutex, PoisonError};

use bevy::prelude::*;
use zengin_protocol::{
    ControlSender, EffectReceiver, EffectSender, EventSender, SimControl, SimEffect, SimEvent,
};

/// Systems that apply script/sim changes to the world; ordered after the
/// protocol pump.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScriptChangesApplied;

/// Systems that flush script requests into the sim; ordered before the changes.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScriptOutputFlush;

/// Batch of effects produced by the sim during one pump.
#[derive(Debug, Clone, Message)]
pub struct SimEffects(pub Vec<SimEffect>);

/// Batch of events produced by the ECS during one pump.
#[derive(Debug, Clone, Message)]
pub struct SimEvents(pub Vec<SimEvent>);

/// Sending and receiving ends of the protocol streams held by the ECS.
///
/// The receivers are behind a `Mutex` because `std::sync::mpsc::Receiver` is
/// not `Sync`, and Bevy resources must be.
#[derive(Resource)]
pub struct SimConnection {
    /// Effects produced by the sim and applied by the ECS.
    pub effects: Mutex<EffectReceiver>,
    /// Sending end handed to the sim runtime.
    effects_out: Mutex<EffectSender>,
    /// Events produced by the ECS and consumed by the sim.
    pub events: Mutex<EventSender>,
    /// Privileged load/save/debug commands.
    pub control: Mutex<ControlSender>,
}

impl SimConnection {
    /// Creates the ECS side of the protocol streams.
    pub fn new(
        effects_out: EffectSender,
        effects: EffectReceiver,
        events: EventSender,
        control: ControlSender,
    ) -> Self {
        Self {
            effects: Mutex::new(effects),
            effects_out: Mutex::new(effects_out),
            events: Mutex::new(events),
            control: Mutex::new(control),
        }
    }

    /// Clone of the sim-side effect sender.
    pub fn effect_sender(&self) -> EffectSender {
        self.effects_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Queues one privileged command for the sim side.
    pub fn send_control(&self, control: SimControl) -> Result<(), SimControl> {
        let Ok(sender) = self.control.lock() else {
            return Err(control);
        };
        sender.send(control).map_err(|error| error.0)
    }

    /// Drains every queued effect without blocking.
    pub fn drain_effects(&self) -> Vec<SimEffect> {
        let Ok(receiver) = self.effects.lock() else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        while let Ok(effect) = receiver.try_recv() {
            effects.push(effect);
        }
        effects
    }
}

/// Drains queued sim effects into one Bevy message per frame.
pub fn pump_sim_effects(connection: Res<SimConnection>, mut effects: MessageWriter<SimEffects>) {
    let batch = connection.drain_effects();
    if !batch.is_empty() {
        effects.write(SimEffects(batch));
    }
}

/// Forwards the ECS event batch to the sim.
pub fn forward_sim_events(connection: Res<SimConnection>, mut events: MessageReader<SimEvents>) {
    let Ok(sender) = connection.events.lock() else {
        return;
    };
    for event in events.read().flat_map(|batch| batch.0.iter().cloned()) {
        if sender.send(event).is_err() {
            break;
        }
    }
}
