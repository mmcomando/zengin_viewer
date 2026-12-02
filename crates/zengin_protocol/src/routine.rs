//! Npc routine entries shared by the sim and the world.

use crate::{FunctionId, StringCanon};

/// Talent slots in G2 (`TALENT_MAX_G2`).
pub const TALENTS_MAX: usize = 22;

/// One routine window: the npc follows `way_point` between the start and stop
/// time and runs `state_fn` when the window opens.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RoutineEntry {
    /// Start hour of the entry's window.
    pub start_h: u32,
    /// Start minute of the entry's window.
    pub start_m: u32,
    /// Stop hour of the entry's window.
    pub stop_h: u32,
    /// Stop minute of the entry's window.
    pub stop_m: u32,
    /// Canonical (lowercased) waypoint name the entry points at.
    pub way_point: StringCanon,
    /// Raw script string id of `way_point`, written to `C_Npc.wp` when the
    /// routine state starts (`0` when unset).
    pub way_point_id: i32,
    /// Symbol of the routine state function (`ZS_*`), `None` when the state
    /// has no function.
    pub state_fn: Option<FunctionId>,
}

impl RoutineEntry {
    /// Whether `minutes_of_day` is inside the entry's start-inclusive,
    /// stop-exclusive window. Entries wrapping midnight stay active past it.
    #[must_use]
    pub fn is_active_at(&self, minutes_of_day: u32) -> bool {
        let minutes = minutes_of_day % (24 * 60);
        let start = self.start_h * 60 + self.start_m;
        let stop = self.stop_h * 60 + self.stop_m;
        if stop <= start {
            minutes >= start || minutes < stop
        } else {
            minutes >= start && minutes < stop
        }
    }

    /// Minutes from `minutes_of_day` to the end of the entry's window, `0` when
    /// the entry is not active.
    #[must_use]
    pub fn minutes_until_stop(&self, minutes_of_day: u32) -> u32 {
        if !self.is_active_at(minutes_of_day) {
            return 0;
        }
        let minutes = minutes_of_day % (24 * 60);
        let stop = self.stop_h * 60 + self.stop_m;
        if stop > minutes {
            stop - minutes
        } else {
            (24 * 60 - minutes) + stop
        }
    }
}
