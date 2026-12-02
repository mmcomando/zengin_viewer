//! Journal (quest log) values shared by the sim host and the world UI.

use serde::{Deserialize, Serialize};

/// What happened to a journal topic, recorded for the game log.
#[derive(Debug, Clone)]
pub enum JournalAction {
    /// `Log_CreateTopic` created the topic.
    Created {
        /// Section the new topic was created in.
        section: JournalSection,
    },
    /// `Log_SetTopicStatus` set the given status.
    Status(JournalStatus),
    /// `Log_AddEntry` added the given entry text.
    Entry(String),
}

/// Section of a journal topic (`Log_CreateTopic` argument).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JournalSection {
    /// `LOG_MISSION` — normal quest.
    Mission,
    /// `LOG_NOTE` — note.
    Note,
}

impl JournalSection {
    /// Script-side value (`LOG_MISSION`/`LOG_NOTE`), `None` otherwise.
    #[must_use]
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Mission),
            1 => Some(Self::Note),
            _ => None,
        }
    }
}

/// Status of a journal topic (`Log_SetTopicStatus` argument).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JournalStatus {
    /// `LOG_RUNNING` — active quest.
    Running,
    /// `LOG_SUCCESS` — finished quest.
    Success,
    /// `LOG_FAILED` — failed quest.
    Failed,
    /// `LOG_OBSOLETE` — canceled quest.
    Obsolete,
}

impl JournalStatus {
    /// Script-side value (`LOG_RUNNING`..`LOG_OBSOLETE`), `None` otherwise.
    #[must_use]
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            1 => Some(Self::Running),
            2 => Some(Self::Success),
            3 => Some(Self::Failed),
            4 => Some(Self::Obsolete),
            _ => None,
        }
    }
}

/// One journal topic: its section, status and accumulated entries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalTopic {
    /// Script-side topic name.
    pub name: String,
    /// Section the topic belongs to.
    pub section: JournalSection,
    /// Current status.
    pub status: JournalStatus,
    /// Entries in insertion order.
    pub entries: Vec<String>,
}
