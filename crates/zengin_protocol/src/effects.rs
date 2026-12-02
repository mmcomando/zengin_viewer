//! Effects produced by the simulation and applied by the ECS world.

use glam::{Quat, Vec3};

use crate::{
    ActionCommand, ActionSeq, DebugCommand, DialogExecuted, DialogModel, InstanceId, ItemSymbolId,
    StringCanon,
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
    /// Reply to `SimControl::ResolveItemSpawns`.
    ItemSpawnData {
        /// Correlation id from the request.
        request: u64,
        /// Resolved spawn data, one entry per resolved instance.
        items: Vec<ItemSpawnFacts>,
    },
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
        /// Time-of-day mob states registered by `Wld_SetMobRoutine`.
        mob_routines: Vec<MobRoutine>,
        /// Materialized item type objects and their visuals.
        item_visuals: Vec<ItemVisual>,
        /// Body states of the mob schemes listed in the `MOB_*` script lists.
        mob_body_states: Vec<MobBodyState>,
        /// Raw focus name and its resolved display name.
        mob_focus_names: Vec<(String, String)>,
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

/// Materialized item type object and visual published at world load.
#[derive(Debug, Clone)]
pub struct ItemVisual {
    /// Lowercased item symbol name.
    pub name: String,
    /// Materialized item type object.
    pub object: InstanceId,
    /// Visual name of the item type.
    pub visual: String,
}

/// Body state of one mob scheme from the `MOB_*` script lists.
#[derive(Debug, Clone)]
pub struct MobBodyState {
    /// Uppercased scheme name.
    pub scheme: String,
    /// Body state the scheme reports to the scripts.
    pub state: i32,
}

/// Time-of-day mob state assignment registered by `Wld_SetMobRoutine`.
#[derive(Debug, Clone)]
pub struct MobRoutine {
    /// Lowercased mob scheme name.
    pub mob: String,
    /// Hour of the assignment.
    pub hour: i32,
    /// Minute of the assignment.
    pub minute: i32,
    /// Mob state to switch to.
    pub state: i32,
}

/// Resolved data for one item spawn.
#[derive(Debug, Clone)]
pub struct ItemSpawnFacts {
    /// Item id the world asked for (symbol or object).
    pub requested: InstanceId,
    /// Resolved item object.
    pub object: InstanceId,
    /// Symbol name, used as the entity name.
    pub name: String,
    /// Display name with the guest `get-name` fallback.
    pub display_name: String,
    /// Visual name used to resolve the mesh, empty when unknown.
    pub visual: String,
}

/// Interactive mob state mirrored into the sim for the mob host functions.
#[derive(Debug, Clone)]
pub struct MobSnapshot {
    /// Lowercased mob scheme name.
    pub scheme: String,
    /// World position in meters.
    pub position: Vec3,
    /// Every interaction point is taken.
    pub occupied: bool,
    /// Current mob state.
    pub state: i32,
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
        /// Raw focus names used by the world's mobs, resolved by the sim.
        mob_focus_names: Vec<String>,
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
    /// Replace the container contents table used by `Mob_HasItems`.
    SetContainers {
        /// Lowercased vob name and its contents.
        containers: Vec<(String, Vec<(ItemSymbolId, i32)>)>,
    },
    /// Replace the freepoint table used by the goto-freepoint host functions.
    SetFreepoints {
        /// Lowercased name and world position.
        points: Vec<(String, Vec3)>,
    },
    /// Replace the interactive mob table used by the mob host functions.
    SetMobs {
        /// One entry per interactive mob.
        mobs: Vec<MobSnapshot>,
    },
    /// Resolve the script data needed to spawn these item instances.
    ResolveItemSpawns {
        /// Correlation id echoed in `SimEffect::ItemSpawnData`.
        request: u64,
        /// Item symbol or object ids to resolve.
        instances: Vec<InstanceId>,
    },
    /// Free the freepoint reservations of these instances.
    ReleaseFreepoints {
        /// Instances whose reservation is dropped.
        instances: Vec<InstanceId>,
    },
    /// Remove `count` of an item from an npc inventory (death drop).
    RemoveInventory {
        /// Npc instance.
        instance: InstanceId,
        /// Item instance to remove.
        item: InstanceId,
        /// Number of items to remove.
        count: i32,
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
