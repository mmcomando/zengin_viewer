//! Read-only world facts published to the simulation.

use std::collections::BTreeMap;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::{Epoch, InstanceId, ItemObjectId, NpcObjectId, Tick};

/// Facts of the world for one tick.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldFacts {
    /// Tick the snapshot describes.
    pub tick: Tick,
    /// World epoch; the sim drops facts and events from an older epoch.
    pub epoch: Epoch,
    /// Game clock.
    pub time: GameTimeFacts,
    /// Player facts, `None` before the player spawns.
    pub player: Option<PlayerFacts>,
    /// Npc facts keyed by object id for stable iteration.
    pub npcs: BTreeMap<NpcObjectId, NpcFacts>,
}

/// Game clock facts.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct GameTimeFacts {
    /// In-game day.
    pub day: u32,
    /// Minutes since midnight.
    pub minute_of_day: u32,
    /// Absolute world seconds.
    pub world_seconds: f64,
}

/// Player facts the sim may read.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PlayerFacts {
    /// Player script instance.
    pub instance: InstanceId,
    /// World position in meters.
    pub position: Vec3,
    /// Horizontal facing direction.
    pub facing: Vec3,
}

/// Per-npc facts the sim may read.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct NpcFacts {
    /// World position in meters.
    pub position: Vec3,
    /// Horizontal facing direction.
    pub facing: Vec3,
    /// The npc is dead.
    pub dead: bool,
    /// The npc has a visual/an animation controller.
    pub has_visual: bool,
    /// `C_Npc.fight_tactic`.
    pub fight_tactic: i32,
    /// Equipped melee weapon item.
    pub melee: Option<ItemObjectId>,
    /// Equipped ranged weapon item.
    pub ranged: Option<ItemObjectId>,
    /// Equipped armor item.
    pub armor: Option<ItemObjectId>,
}

/// Sight-cache facts published at perception cadence.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PerceptionFacts {
    /// Tick the sight cache was built for.
    pub tick: Tick,
    /// Observer -> instances it can see.
    pub seen: BTreeMap<NpcObjectId, Vec<NpcObjectId>>,
}

/// Facts of the interaction probe (reach/facing checks).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct InteractionFacts {
    /// Candidate target, `None` when nothing is selected.
    pub target: Option<InstanceId>,
    /// Distance from the actor to the target in meters.
    pub distance: f32,
    /// The target is inside the interaction reach.
    pub in_reach: bool,
}
