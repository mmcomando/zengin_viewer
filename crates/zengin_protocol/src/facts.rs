//! Read-only world facts published to the simulation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{NpcObjectId, Tick};

/// Sight-cache facts published at perception cadence.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PerceptionFacts {
    /// Tick the sight cache was built for.
    pub tick: Tick,
    /// Observer -> instances it can see.
    pub seen: BTreeMap<NpcObjectId, Vec<NpcObjectId>>,
}
