//! Typed channel endpoints.
//!
//! Direction is enforced by the type: an `EffectSender` can only send
//! `SimEffect`, and a `ControlSender` can only send `SimControl`. The inner
//! sender is private so callers cannot bypass the wrapper.

use std::sync::mpsc::{self, Receiver, SendError, Sender, TryRecvError};

use crate::{SimControl, SimEffect};

/// The receiving end of a stream has been dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelClosed;

/// Sending half of the sim -> world effect stream.
#[derive(Clone)]
pub struct EffectSender(Sender<SimEffect>);

impl EffectSender {
    /// Queues one effect, `Err` when the receiver is gone.
    pub fn send(&self, effect: SimEffect) -> Result<(), ChannelClosed> {
        self.0.send(effect).map_err(|_| ChannelClosed)
    }
}

/// Receiving half of the sim -> world effect stream.
pub struct EffectReceiver(Receiver<SimEffect>);

impl EffectReceiver {
    /// Receives one effect without blocking, `Empty` when none is queued.
    pub fn try_recv(&self) -> Result<SimEffect, TryRecvError> {
        self.0.try_recv()
    }

    /// Blocks until an effect is available or the sender is dropped.
    pub fn recv(&self) -> Result<SimEffect, mpsc::RecvError> {
        self.0.recv()
    }
}

/// Creates the effect stream.
#[must_use]
pub fn effect_channel() -> (EffectSender, EffectReceiver) {
    let (sender, receiver) = mpsc::channel();
    (EffectSender(sender), EffectReceiver(receiver))
}

/// Sending half of the app -> sim control stream.
#[derive(Clone)]
pub struct ControlSender(Sender<SimControl>);

impl ControlSender {
    /// Queues one control command.
    pub fn send(&self, control: SimControl) -> Result<(), SendError<SimControl>> {
        self.0.send(control)
    }
}

/// Receiving half of the app -> sim control stream.
pub struct ControlReceiver(Receiver<SimControl>);

impl ControlReceiver {
    /// Receives one control command without blocking, `Empty` when none is
    /// queued.
    pub fn try_recv(&self) -> Result<SimControl, TryRecvError> {
        self.0.try_recv()
    }

    /// Blocks until a control command is available or the sender is dropped.
    pub fn recv(&self) -> Result<SimControl, mpsc::RecvError> {
        self.0.recv()
    }
}

/// Creates the control stream.
#[must_use]
pub fn control_channel() -> (ControlSender, ControlReceiver) {
    let (sender, receiver) = mpsc::channel();
    (ControlSender(sender), ControlReceiver(receiver))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InstanceId;

    #[test]
    fn effect_channel_roundtrips() {
        let (sender, receiver) = effect_channel();
        sender
            .send(SimEffect::CloseDialog {
                npc: InstanceId::first(),
            })
            .expect("send effect");
        assert!(matches!(
            receiver.try_recv(),
            Ok(SimEffect::CloseDialog { .. })
        ));
    }

    #[test]
    fn effect_and_control_channels_are_separate() {
        let (effect, effect_receiver) = effect_channel();
        let (control, control_receiver) = control_channel();
        effect
            .send(SimEffect::CloseDialog {
                npc: InstanceId::first(),
            })
            .expect("send effect");
        control
            .send(SimControl::RestartWorld)
            .expect("send control");
        assert!(matches!(
            effect_receiver.try_recv(),
            Ok(SimEffect::CloseDialog { .. })
        ));
        assert!(matches!(
            control_receiver.try_recv(),
            Ok(SimControl::RestartWorld)
        ));
    }
}
