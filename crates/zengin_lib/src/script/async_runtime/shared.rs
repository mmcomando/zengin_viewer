use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex};

use super::futures::{EventQueue, TimerEntry};
use super::types::{NpcEvent, ScriptDamageEvent, ScriptDialogEvent, ScriptInputAction};
use crate::script::symbol_id::InstanceId;
use zengin_protocol::PerceptionFacts;

pub(super) struct RuntimeShared {
    /// In-game seconds, stored as `f64` bits.
    pub(super) clock_seconds: AtomicU64,
    /// Real elapsed seconds, stored as `f64` bits.
    pub(super) real_clock_seconds: AtomicU64,
    /// In-game minutes since day 1, 00:00.
    pub(super) absolute_minutes: AtomicU32,
    /// In-game minutes since midnight.
    pub(super) minutes_of_day: AtomicU32,
    /// Player instance id, `0` when there is no player.
    pub(super) player: AtomicI32,
    pub(super) auto_talk: AtomicBool,
    pub(super) live: Mutex<HashSet<InstanceId>>,
    pub(super) perceiving: Mutex<HashSet<InstanceId>>,
    pub(super) input: Mutex<EventQueue<ScriptInputAction>>,
    pub(super) dialog: Mutex<EventQueue<ScriptDialogEvent>>,
    pub(super) damage: Mutex<EventQueue<ScriptDamageEvent>>,
    /// Latest sight-cache snapshot published by the ECS.
    pub(super) perception: Mutex<Option<Arc<PerceptionFacts>>>,
    /// Per-instance event mailboxes read by the npc flows.
    pub(super) npc_events: Mutex<HashMap<InstanceId, EventQueue<NpcEvent>>>,
    pub(super) timers: Mutex<Vec<TimerEntry>>,
}

impl Default for RuntimeShared {
    fn default() -> Self {
        Self {
            clock_seconds: AtomicU64::new(0.0f64.to_bits()),
            real_clock_seconds: AtomicU64::new(0.0f64.to_bits()),
            absolute_minutes: AtomicU32::new(0),
            minutes_of_day: AtomicU32::new(0),
            player: AtomicI32::new(0),
            auto_talk: AtomicBool::new(false),
            live: Mutex::new(HashSet::new()),
            perceiving: Mutex::new(HashSet::new()),
            input: Mutex::new(EventQueue::default()),
            dialog: Mutex::new(EventQueue::default()),
            damage: Mutex::new(EventQueue::default()),
            perception: Mutex::new(None),
            npc_events: Mutex::new(HashMap::new()),
            timers: Mutex::new(Vec::new()),
        }
    }
}
