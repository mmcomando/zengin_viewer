//! Effects produced by the simulation and applied by the ECS world.

use glam::{Quat, Vec3};

use crate::{
    ActionCommand, ActionSeq, DebugCommand, DialogExecuted, DialogModel, InstanceId, StringCanon,
};

/// Effect stream from the sim to the world.
#[derive(Debug, Clone)]
pub enum SimEffect {
    /// Run one npc action on the elected entity.
    BeginAction {
        /// Npc instance.
        instance: InstanceId,
        /// Sequence number for completion/cancellation correlation.
        seq: ActionSeq,
        /// Action to run.
        action: ActionCommand,
    },
    /// Cancel a running action.
    CancelAction {
        /// Npc instance.
        instance: InstanceId,
        /// Sequence number to cancel.
        seq: ActionSeq,
    },
    /// Open a conversation with a read model.
    OpenDialog(DialogModel),
    /// Replace the options of the open conversation.
    UpdateDialog(DialogModel),
    /// Outputs of one executed dialog option.
    DialogExecuted(DialogExecuted),
    /// Close the open conversation.
    CloseDialog {
        /// Npc instance.
        npc: InstanceId,
    },
    /// Apply a resolved hit.
    ApplyDamage(DamageOutcome),
    /// Result of the player mob-use script checks.
    MobUse(MobUseOutcome),
    /// Reply to `SimControl::DebugSnapshot`.
    DebugSnapshot {
        /// Correlation id from the request.
        request: u64,
        /// Preformatted sim-owned state of the requested instance.
        text: String,
    },
    /// Reply to `SimControl::Save`.
    SaveData {
        /// Correlation id from the request.
        request: u64,
        /// Fingerprint of the script the snapshot was taken from.
        script_fingerprint: u64,
        /// Serialized sim-owned save payload.
        snapshot: String,
    },
    /// Reply to `SimControl::LoadWorld`: the world scripts ran.
    WorldLoaded {
        /// Correlation id from the request.
        request: u64,
        /// The player instance exists after the load.
        has_player_instance: bool,
        /// Visual name of the named arrow item, `None` when the script lacks it.
        item_arrow_visual: Option<String>,
    },
}

/// Result of the player mob-use script checks.
#[derive(Debug, Clone)]
pub enum MobUseOutcome {
    /// The player attaches to the mob through the shared npc pose action.
    Attach {
        /// Player instance.
        player: InstanceId,
        /// Pose scheme.
        scheme: StringCanon,
        /// Mob state to switch to.
        state: i32,
        /// End the pose automatically when it completes.
        auto_end: bool,
    },
    /// The mob state toggles and its `onStateFunc` hook already ran.
    Toggle {
        /// Player instance.
        player: InstanceId,
        /// Mob state to switch to.
        state: i32,
    },
    /// The script denied the use; only clear the pending marker.
    Denied {
        /// Player instance.
        player: InstanceId,
    },
}

impl MobUseOutcome {
    /// Player instance the outcome belongs to.
    #[must_use]
    pub fn player(&self) -> InstanceId {
        match self {
            Self::Attach { player, .. } | Self::Toggle { player, .. } | Self::Denied { player } => {
                *player
            }
        }
    }
}

/// Result of a damage calculation the world applies.
#[derive(Debug, Clone, Copy)]
pub struct DamageOutcome {
    /// Target instance.
    pub target: InstanceId,
    /// Attacker instance.
    pub shooter: InstanceId,
    /// Resolved damage.
    pub damage: i32,
    /// Remaining hitpoints.
    pub hitpoints: i32,
    /// Attacker is the player.
    pub shooter_is_player: bool,
    /// Target is the player.
    pub is_player: bool,
    /// World position of the hit.
    pub position: Vec3,
}

/// Privileged/bulk commands from the app to the sim.
///
/// Gameplay uses `SimEvent` and `SimEffect`; load, save, restart and debug
/// operations use this control stream.
#[derive(Debug, Clone)]
pub enum SimControl {
    /// Publish the waypoints of a parsed world and run its script entry points.
    LoadWorld {
        /// Correlation id echoed in `SimEffect::WorldLoaded`.
        request: u64,
        /// World name.
        name: String,
        /// Run the one-time startup entry points.
        clean_spawn: bool,
        /// Serialized script snapshot to restore instead of loading fresh.
        restore: Option<String>,
        /// Waypoint positions in meters, keyed by lowercase name.
        way_points: Vec<(String, Vec3)>,
    },
    /// Snapshot the current script state for a save.
    Save {
        /// Correlation id echoed in `SimEffect::SaveData`.
        request: u64,
        /// Npc instances that still have an entity; every other saved runtime
        /// is marked dead so `Npc_IsDead` stays true after loading.
        live_npcs: Vec<InstanceId>,
    },
    /// Restore a previously produced save payload.
    LoadSave {
        /// Opaque save payload owned by the sim.
        data: String,
    },
    /// Restart the current world.
    RestartWorld,
    /// Spawn an npc by script name.
    SpawnNpc {
        /// Script instance name.
        name: String,
        /// Optional world position in meters.
        position: Option<Vec3>,
        /// Optional world rotation, identity when omitted.
        rotation: Option<Quat>,
    },
    /// Kill an npc by script name.
    KillNpc {
        /// Script instance name.
        name: String,
    },
    /// Move the game clock to the next occurrence of `hour:minute`.
    SetGameTime {
        /// Hour.
        hour: i32,
        /// Minute.
        minute: i32,
    },
    /// Debug/replay-only mutation of sim state.
    Debug(DebugCommand),
    /// Dump the sim-owned state of one instance for the debug UI.
    DebugSnapshot {
        /// Correlation id echoed in `SimEffect::DebugSnapshot`.
        request: u64,
        /// Instance to dump.
        instance: InstanceId,
    },
}
