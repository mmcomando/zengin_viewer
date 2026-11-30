use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::task::{Context, Poll, Waker};

use super::shared::RuntimeShared;
use super::types::{NpcEvent, ScriptDamageEvent, ScriptDialogEvent, ScriptInputAction};
use crate::script::symbol_id::InstanceId;

pub(super) struct EventQueue<T> {
    queue: VecDeque<T>,
    waiters: Vec<Waker>,
}

impl<T> Default for EventQueue<T> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            waiters: Vec::new(),
        }
    }
}

impl<T> EventQueue<T> {
    pub(super) fn push(&mut self, value: T) {
        self.queue.push_back(value);
        for waker in self.waiters.drain(..) {
            waker.wake();
        }
    }

    pub(super) fn poll_match<F>(&mut self, cx: &mut Context<'_>, mut matches: F) -> Poll<T>
    where
        F: FnMut(&T) -> bool,
    {
        if let Some(index) = self.queue.iter().position(&mut matches)
            && let Some(value) = self.queue.remove(index)
        {
            return Poll::Ready(value);
        }
        let waker = cx.waker();
        self.waiters.retain(|waiter| !waiter.will_wake(waker));
        self.waiters.push(waker.clone());
        Poll::Pending
    }

    pub(super) fn clear(&mut self) {
        self.queue.clear();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SleepClock {
    Game,
    Real,
}

pub(super) struct TimerEntry {
    pub(super) clock: SleepClock,
    pub(super) deadline: f64,
    pub(super) waker: Waker,
}

fn clock_value(shared: &RuntimeShared, clock: SleepClock) -> f64 {
    let seconds = match clock {
        SleepClock::Game => &shared.clock_seconds,
        SleepClock::Real => &shared.real_clock_seconds,
    };
    f64::from_bits(seconds.load(Ordering::Relaxed))
}

pub(super) struct SleepFuture {
    shared: Arc<RuntimeShared>,
    deadline: f64,
    clock: SleepClock,
    registered: bool,
}

impl SleepFuture {
    pub(super) fn new(shared: &Arc<RuntimeShared>, clock: SleepClock, seconds: f64) -> Self {
        Self {
            shared: Arc::clone(shared),
            deadline: clock_value(shared, clock) + seconds.max(0.0),
            clock,
            registered: false,
        }
    }
}

impl Future for SleepFuture {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if clock_value(&self.shared, self.clock) >= self.deadline {
            return Poll::Ready(());
        }
        // A select may poll this future again after another branch woke the
        // task; the task waker is stable, so one timer entry is enough.
        if !self.registered {
            self.registered = true;
            self.shared
                .timers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(TimerEntry {
                    clock: self.clock,
                    deadline: self.deadline,
                    waker: cx.waker().clone(),
                });
        }
        Poll::Pending
    }
}

pub(super) struct WaitInput {
    pub(super) shared: Arc<RuntimeShared>,
    pub(super) actions: &'static [ScriptInputAction],
}

impl Future for WaitInput {
    type Output = ScriptInputAction;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<ScriptInputAction> {
        self.shared
            .input
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .poll_match(cx, |action| self.actions.contains(action))
    }
}

pub(super) struct WaitVisibility {
    pub(super) shared: Arc<RuntimeShared>,
    pub(super) instance: InstanceId,
}

impl Future for WaitVisibility {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.shared
            .visibility
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .poll_match(cx, |ready| *ready == self.instance)
            .map(|_| ())
    }
}

pub(super) struct WaitDialogEvent {
    pub(super) shared: Arc<RuntimeShared>,
}

impl Future for WaitDialogEvent {
    type Output = ScriptDialogEvent;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<ScriptDialogEvent> {
        self.shared
            .dialog
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .poll_match(cx, |_| true)
    }
}

pub(super) struct WaitDamageEvent {
    pub(super) shared: Arc<RuntimeShared>,
}

impl Future for WaitDamageEvent {
    type Output = ScriptDamageEvent;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<ScriptDamageEvent> {
        self.shared
            .damage
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .poll_match(cx, |_| true)
    }
}

pub(super) struct WaitNpcEvent {
    pub(super) shared: Arc<RuntimeShared>,
    pub(super) instance: InstanceId,
}

impl Future for WaitNpcEvent {
    type Output = NpcEvent;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<NpcEvent> {
        self.shared
            .npc_events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(self.instance)
            .or_default()
            .poll_match(cx, |_| true)
    }
}

/// Which branch of [`WaitNpcEventOrSleep`] completed.
pub enum NpcWake {
    Event(NpcEvent),
    Timer,
}

/// Waits for an npc event or a real-time deadline, whichever is first.
pub(super) struct WaitNpcEventOrSleep {
    event: WaitNpcEvent,
    sleep: SleepFuture,
}

impl WaitNpcEventOrSleep {
    pub(super) fn new(shared: &Arc<RuntimeShared>, instance: InstanceId, seconds: f64) -> Self {
        Self {
            event: WaitNpcEvent {
                shared: Arc::clone(shared),
                instance,
            },
            sleep: SleepFuture::new(shared, SleepClock::Real, seconds),
        }
    }
}

impl Future for WaitNpcEventOrSleep {
    type Output = NpcWake;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<NpcWake> {
        let this = self.get_mut();
        if let Poll::Ready(event) = Pin::new(&mut this.event).poll(cx) {
            return Poll::Ready(NpcWake::Event(event));
        }
        Pin::new(&mut this.sleep).poll(cx).map(|()| NpcWake::Timer)
    }
}
