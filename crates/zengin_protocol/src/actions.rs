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
    /// Kill a knocked-out npc with a finishing move.
    FinishingMove(InstanceId),
    /// Use an interactive mob.
    UseMob {
        /// Pose scheme.
        scheme: StringCanon,
        /// Mob state to switch to.
        state: i32,
    },
    /// Use an item in a stateful pose.
    UseItemState {
        /// Item type object.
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
    /// Take one step backwards.
    Dodge,
    /// Run away from another npc.
    Flee(InstanceId),
    /// Hold for a few frames between two script actions so the sim and the ECS
    /// can settle pending messages before the next action starts.
    Settle,
    /// Align to the current waypoint.
    AlignToWp,
    /// Barrier queued at the first `AI_Output` of a dialog call. It completes
    /// when that call's dialog lines finished playing, so later actions wait for
    /// the lines like the engine's `aiQueue` does.
    DialogOutput,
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

/// Overlay change requested for an npc.
#[derive(Debug, Clone, Copy)]
pub enum OverlayRequest {
    /// Apply the overlay whose name is the given string symbol id.
    Apply(i32),
    /// Remove the current overlay.
    Remove,
}

/// Lifecycle command the npc flow produces for the ECS.
#[derive(Debug, Clone, PartialEq)]
pub enum NpcFlowCommand {
    /// The flow started a routine or AI state.
    StateStarted {
        /// Npc instance.
        instance: InstanceId,
        /// The state is an AI state.
        ai_state: bool,
        /// The state is the knocked-out (`zs_unconscious`) state.
        knocked_out: bool,
        /// State function.
        state: FunctionId,
    },
    /// The flow ended its state and is now dormant.
    StateEnded {
        /// Npc instance.
        instance: InstanceId,
    },
    /// The flow stopped entirely (death or cancelled).
    FlowStopped {
        /// Npc instance.
        instance: InstanceId,
    },
    /// The start hook's script calls completed.
    FlushActions {
        /// Npc instance.
        instance: InstanceId,
        /// Start request correlation id.
        request: u64,
    },
    /// Runs one action on the elected entity of `instance`.
    BeginAction {
        /// Npc instance.
        instance: InstanceId,
        /// Action sequence number.
        seq: u64,
        /// Action to run.
        action: ActionCommand,
    },
    /// Cancels the action with this sequence number.
    CancelAction {
        /// Npc instance.
        instance: InstanceId,
        /// Sequence number to cancel.
        seq: u64,
    },
}
