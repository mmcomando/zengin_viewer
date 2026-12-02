//! Protocol time and sequence newtypes.
//!
//! The world publishes facts for a tick and the sim emits effects stamped with
//! the tick that produced them. Keeping these as newtypes prevents mixing the
//! three counters at call sites.

use serde::{Deserialize, Serialize};

/// Monotonic world tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Tick(u64);

impl Default for Tick {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Tick {
    /// Tick zero, the initial world state.
    pub const ZERO: Self = Self(0);

    /// Creates a tick from its raw value.
    #[must_use]
    pub fn new(value: u64) -> Self {
        Self(value)
    }

    /// Raw tick value.
    #[must_use]
    pub fn value(self) -> u64 {
        self.0
    }

    /// The next tick, saturating on overflow.
    #[must_use]
    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// World epoch, bumped on every load/restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Epoch(u32);

impl Default for Epoch {
    fn default() -> Self {
        Self::FIRST
    }
}

impl Epoch {
    /// First epoch of a freshly created world.
    pub const FIRST: Self = Self(1);

    /// Creates an epoch from its raw value.
    #[must_use]
    pub fn new(value: u32) -> Self {
        Self(value)
    }

    /// Raw epoch value.
    #[must_use]
    pub fn value(self) -> u32 {
        self.0
    }

    /// The next epoch, saturating on overflow.
    #[must_use]
    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Sequence number of one npc action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ActionSeq(u64);

impl ActionSeq {
    /// Creates a sequence number from its raw value.
    #[must_use]
    pub fn new(value: u64) -> Self {
        Self(value)
    }

    /// Raw sequence value.
    #[must_use]
    pub fn value(self) -> u64 {
        self.0
    }

    /// The next sequence number, saturating on overflow.
    #[must_use]
    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}
