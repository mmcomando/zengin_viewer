//! Journal messages. The journal state itself lives in `zengin_sim`; this
//! module only adds the Bevy messages the script bridge forwards.

use bevy::prelude::*;

pub use zengin_sim::{JournalAction, JournalManager, JournalSection, JournalStatus, JournalTopic};

/// A journal change produced by the script, drained to the ECS by the script
/// bridge for the game log. Topic and entry texts are already resolved.
#[derive(Debug, Message)]
pub struct JournalChange {
    pub topic: String,
    pub action: JournalAction,
}

/// Journal snapshot produced on the worker when the journal is opened.
#[derive(Debug, Clone, Message)]
pub struct RefreshJournalTopics {
    pub topics: Vec<JournalTopic>,
}
