//! Events sent from the world to the simulation.

use std::sync::Arc;

use glam::Vec3;

use crate::{ActionSeq, AttackKind, DialogModel, Epoch, InstanceId, Tick, WorldFacts};

/// Event stream from the ECS world to the sim.
#[derive(Debug, Clone)]
pub enum SimEvent {
    /// A new tick with a consistent read-only world snapshot.
    Tick {
        /// Tick the facts describe.
        tick: Tick,
        /// Read-only world facts.
        facts: Arc<WorldFacts>,
    },
    /// Player input translated to a semantic dialog event.
    Dialog(DialogEvent),
    /// The world finished or cancelled an action.
    ActionResult {
        /// Npc instance the action belongs to.
        instance: InstanceId,
        /// Sequence number of the action.
        seq: ActionSeq,
        /// Outcome.
        result: ActionResult,
    },
    /// The world restarted; the sim must drop state from older epochs.
    WorldRestart {
        /// New epoch.
        epoch: Epoch,
    },
}

/// A hit whose damage is resolved by the sim.
#[derive(Debug, Clone, Copy)]
pub struct HitEvent {
    /// Target instance.
    pub target: InstanceId,
    /// Attacker instance.
    pub shooter: InstanceId,
    /// Kind of attack.
    pub attack: AttackKind,
    /// Target is the player.
    pub is_player: bool,
    /// World position of the hit in meters.
    pub position: Vec3,
}

/// Semantic dialog events from the world.
#[derive(Debug, Clone)]
pub enum DialogEvent {
    /// Start a conversation through the npc's assessment function.
    Talk {
        /// Npc instance.
        npc_from: InstanceId,
        /// Player instance.
        npc_talk_to: InstanceId,
        /// Display name.
        npc_name: String,
    },
    /// Open the conversation with the npc's current roots.
    Open {
        /// Npc instance.
        npc_from: InstanceId,
        /// Player instance.
        npc_talk_to: InstanceId,
        /// Display name.
        npc_name: String,
    },
    /// Pick an option.
    Choose {
        /// Npc instance.
        npc_from: InstanceId,
        /// Player instance.
        npc_talk_to: InstanceId,
        /// Sequence function of the picked option.
        sequence_function_id: crate::FunctionId,
        /// Source `C_INFO` instance, when the option is a root.
        info_instance_id: Option<InstanceId>,
        /// The picked entry is a sub choice.
        from_sub_choices: bool,
        /// Start a trade after the lines play.
        trade: bool,
    },
    /// Close the conversation.
    Close,
}

/// Outcome of one npc action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionResult {
    /// The action completed normally.
    Finished,
    /// The action was cancelled.
    Cancelled,
}

impl DialogEvent {
    /// Convenience constructor for opening a model directly.
    #[must_use]
    pub fn open_model(model: &DialogModel) -> Self {
        Self::Open {
            npc_from: model.npc_from,
            npc_talk_to: model.npc_talk_to,
            npc_name: model.npc_name.clone(),
        }
    }
}
