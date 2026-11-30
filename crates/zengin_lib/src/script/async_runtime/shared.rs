use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64};

use super::futures::{EventQueue, TimerEntry};
use super::types::{ScriptDamageEvent, ScriptDialogEvent, ScriptInputAction};
use crate::script::symbol_id::InstanceId;

pub(super) struct RuntimeShared {
    /// In-game seconds, stored as `f64` bits.
    pub(super) clock_seconds: AtomicU64,
    /// Real elapsed seconds, stored as `f64` bits.
    pub(super) real_clock_seconds: AtomicU64,
    /// Player instance id, `0` when there is no player.
    pub(super) player: AtomicI32,
    pub(super) auto_talk: AtomicBool,
    pub(super) live: Mutex<HashSet<InstanceId>>,
    pub(super) perceiving: Mutex<HashSet<InstanceId>>,
    pub(super) input: Mutex<EventQueue<ScriptInputAction>>,
    pub(super) dialog: Mutex<EventQueue<ScriptDialogEvent>>,
    pub(super) damage: Mutex<EventQueue<ScriptDamageEvent>>,
    pub(super) visibility: Mutex<EventQueue<InstanceId>>,
    pub(super) timers: Mutex<Vec<TimerEntry>>,
}

impl Default for RuntimeShared {
    fn default() -> Self {
        Self {
            clock_seconds: AtomicU64::new(0.0f64.to_bits()),
            real_clock_seconds: AtomicU64::new(0.0f64.to_bits()),
            player: AtomicI32::new(0),
            auto_talk: AtomicBool::new(false),
            live: Mutex::new(HashSet::new()),
            perceiving: Mutex::new(HashSet::new()),
            input: Mutex::new(EventQueue::default()),
            dialog: Mutex::new(EventQueue::default()),
            damage: Mutex::new(EventQueue::default()),
            visibility: Mutex::new(EventQueue::default()),
            timers: Mutex::new(Vec::new()),
        }
    }
}
