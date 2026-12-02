//! Flags telling the ECS that a pending change set is non-empty, so the drain
//! systems can skip the script lock on idle frames.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Flags telling the ECS that a pending change set is non-empty.
#[derive(Clone, Default)]
pub struct ScriptSignals {
    npc_changed: Arc<AtomicBool>,
    item_changed: Arc<AtomicBool>,
    npc_deaths: Arc<AtomicBool>,
    chapter_intro: Arc<AtomicBool>,
    routine_exchanges: Arc<AtomicBool>,
    close_dialog: Arc<AtomicBool>,
}

#[allow(missing_docs, reason = "the accessors name their flag")]
impl ScriptSignals {
    pub fn mark_npc_changed(&self) {
        self.npc_changed.store(true, Ordering::Release);
    }

    pub fn take_npc_changed(&self) -> bool {
        self.npc_changed.swap(false, Ordering::AcqRel)
    }

    pub fn mark_item_changed(&self) {
        self.item_changed.store(true, Ordering::Release);
    }

    pub fn take_item_changed(&self) -> bool {
        self.item_changed.swap(false, Ordering::AcqRel)
    }

    pub fn mark_npc_deaths(&self) {
        self.npc_deaths.store(true, Ordering::Release);
    }

    pub fn take_npc_deaths(&self) -> bool {
        self.npc_deaths.swap(false, Ordering::AcqRel)
    }

    pub fn mark_chapter_intro(&self) {
        self.chapter_intro.store(true, Ordering::Release);
    }

    pub fn take_chapter_intro(&self) -> bool {
        self.chapter_intro.swap(false, Ordering::AcqRel)
    }

    pub fn mark_routine_exchanges(&self) {
        self.routine_exchanges.store(true, Ordering::Release);
    }

    pub fn take_routine_exchanges(&self) -> bool {
        self.routine_exchanges.swap(false, Ordering::AcqRel)
    }

    pub fn mark_close_dialog(&self) {
        self.close_dialog.store(true, Ordering::Release);
    }

    pub fn take_close_dialog(&self) -> bool {
        self.close_dialog.swap(false, Ordering::AcqRel)
    }

    /// Drops every flag, used when the pending sets are cleared wholesale.
    pub fn clear(&self) {
        self.npc_changed.store(false, Ordering::Release);
        self.item_changed.store(false, Ordering::Release);
        self.npc_deaths.store(false, Ordering::Release);
        self.chapter_intro.store(false, Ordering::Release);
        self.routine_exchanges.store(false, Ordering::Release);
        self.close_dialog.store(false, Ordering::Release);
    }
}
