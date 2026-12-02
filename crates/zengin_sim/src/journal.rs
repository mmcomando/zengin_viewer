//! Journal (quest log) state, populated by the `Log_*` host functions. Topics
//! are identified by their script-side name string.

pub use zengin_protocol::{JournalAction, JournalSection, JournalStatus, JournalTopic};

/// All journal topics in creation order.
#[derive(Debug, Default)]
pub struct JournalManager {
    topics: Vec<JournalTopic>,
}

impl JournalManager {
    /// Topics in creation order, oldest first.
    pub fn topics(&self) -> &[JournalTopic] {
        &self.topics
    }

    /// Replaces all topics, used when restoring a save.
    pub fn replace_topics(&mut self, topics: Vec<JournalTopic>) {
        self.topics = topics;
    }

    /// Adds a new topic in `section`. Returns `false` when a topic with that
    /// name already exists.
    pub fn create_topic(&mut self, name: String, section: JournalSection) -> bool {
        if self.find(&name).is_some() {
            return false;
        }
        self.topics.push(JournalTopic {
            name,
            section,
            status: JournalStatus::Running,
            entries: Vec::new(),
        });
        true
    }

    /// Sets the status of a topic. A missing mission topic is created unless
    /// the status is [`JournalStatus::Obsolete`]. Returns whether the topic
    /// exists or was created.
    pub fn set_topic_status(&mut self, name: &str, status: JournalStatus) -> bool {
        if let Some(topic) = self.find_mut(name) {
            topic.status = status;
            return true;
        }
        if status == JournalStatus::Obsolete {
            return false;
        }
        self.topics.push(JournalTopic {
            name: name.to_string(),
            section: JournalSection::Mission,
            status,
            entries: Vec::new(),
        });
        true
    }

    /// Appends an entry to a topic. Returns `false` when the topic does not
    /// exist.
    pub fn add_entry(&mut self, name: &str, entry: String) -> bool {
        let Some(topic) = self.find_mut(name) else {
            return false;
        };
        topic.entries.push(entry);
        true
    }

    fn find(&self, name: &str) -> Option<&JournalTopic> {
        self.topics.iter().find(|topic| topic.name == name)
    }

    fn find_mut(&mut self, name: &str) -> Option<&mut JournalTopic> {
        self.topics.iter_mut().find(|topic| topic.name == name)
    }
}
