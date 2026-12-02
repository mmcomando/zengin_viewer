//! AI action commands produced by the sim and executed by the world.

use crate::{FunctionId, InstanceId, StringCanon};

/// An ai action request produced by the script bridge or forwarded to an ECS
/// action by a flow.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionCommand {
    /// `AI_GoToWP` with an unresolved waypoint string id.
    GotoRaw(i32),
    /// Walk to an already resolved waypoint or freepoint name.
    Goto(StringCanon),
    /// Walk to another npc.
    GotoNpc(InstanceId),
    /// Attack another npc.
    Attack(InstanceId),
    /// Use an interactive mob.
    UseMob {
        /// Pose scheme.
        scheme: StringCanon,
        /// Mob state to switch to.
        state: i32,
    },
    /// Use an item in a stateful pose.
    UseItemState {
        /// Item instance.
        item: InstanceId,
        /// Pose scheme.
        scheme: StringCanon,
        /// Item state to switch to.
        state: i32,
    },
    /// Wait for the given time.
    Wait {
        /// Duration in milliseconds.
        milliseconds: i32,
    },
    /// Stand up from a seat or bed.
    StandUp,
    /// Align to the current waypoint.
    AlignToWp,
    /// Start an ai state.
    StartState {
        /// State function.
        state: FunctionId,
        /// Partner instance for the state, when it has one.
        other: Option<InstanceId>,
    },
    /// Clear the queued actions.
    ClearQueue,
}
