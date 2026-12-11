//! World-owned command port into the sim worker and runtime.
//!
//! The world never names the sim worker/runtime types. Systems queue
//! [`SimRequest`] values on [`SimPort`]; `zengin_app` drains them and runs the
//! operation on the real worker/runtime. The channel is one-way and ordered,
//! so requests from the same frame keep their order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::{Entity, Res, Resource};
use zengin_protocol::{
    ActionCommand, FunctionId, HitEvent, InstanceId, PerceptionFacts, RoutineEntry,
    ScriptInputAction, StringCanon,
};

/// Npc lifecycle event the world sends to an instance's flow.
#[derive(Debug, Clone)]
pub enum NpcPortEvent {
    /// The flow's elected entity is active again.
    Activated {
        /// Entity bits of the elected entity.
        entity: u64,
        /// Active routine entry at activation.
        entry: Option<RoutineEntry>,
    },
    /// The elected entity lost its visual.
    Deactivated(u64),
    /// The active routine entry changed.
    RoutineEntry(Option<RoutineEntry>),
    /// The npc is talking (`true`) or stopped talking (`false`).
    Talk(bool),
    /// The dialog lines of the current dialog call finished playing.
    DialogLinesFinished,
    /// Queue an action command.
    Command(ActionCommand),
    /// The start hook's script calls completed.
    ActionsFlushed {
        /// Start request correlation id.
        request: u64,
    },
    /// An action finished or was cancelled.
    ActionFinished {
        /// Action sequence number.
        seq: u64,
    },
    /// The npc died, with the recorded killer.
    Died {
        /// Last hitter, `None` when unknown.
        killer: Option<InstanceId>,
    },
    /// The npc was knocked out, with the recorded killer.
    KnockedOut {
        /// Last hitter, `None` when unknown.
        killer: Option<InstanceId>,
    },
}

/// Dialog event the world sends to the dialog flow.
#[derive(Debug, Clone)]
pub enum DialogPortEvent {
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
    /// Rebuild the open conversation's roots.
    RefreshRoots {
        /// Npc instance.
        npc_from: InstanceId,
        /// Player instance.
        npc_talk_to: InstanceId,
    },
    /// Pick a dialog option.
    ChooseOption {
        /// Npc instance.
        npc_from: InstanceId,
        /// Player instance.
        npc_talk_to: InstanceId,
        /// Sequence function of the picked option.
        sequence_function_id: FunctionId,
        /// Source `C_INFO` instance, when the option is a root.
        info_instance_id: Option<InstanceId>,
        /// The picked entry is a sub choice.
        from_sub_choices: bool,
        /// Start a trade after the lines play.
        trade: bool,
    },
    /// The conversation closed.
    Closed,
}

/// Everything the mob-use flow needs; the ECS data is copied because the flow
/// cannot query it.
#[derive(Debug, Clone)]
pub struct MobUseRequest {
    /// Player instance.
    pub player: InstanceId,
    /// Mob entity.
    pub mob_entity: Entity,
    /// `condition_func` script check.
    pub condition_func: String,
    /// `useWithItem` item name.
    pub use_with_item: String,
    /// `onStateFunc` hook name.
    pub on_state_func: String,
    /// Pose scheme.
    pub scheme: StringCanon,
    /// Target mob state.
    pub state: i32,
    /// End the pose automatically.
    pub auto_end: bool,
    /// The mob has a player pose for this state.
    pub has_pose: bool,
}

/// What the player may do with a chest lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChestAccess {
    /// The chest is unlocked or cracked.
    Open,
    /// The player has the key.
    Key,
    /// The player can pick the lock.
    Lockpick,
    /// The chest needs a key the player does not have.
    MissingKey,
    /// The chest needs a lockpick the player does not have.
    MissingLockpick,
    /// The chest needs a key or a lockpick.
    MissingKeyOrLockpick,
}

/// Everything the chest-access flow needs.
#[derive(Debug, Clone)]
pub struct ChestAccessRequest {
    /// Player entity.
    pub player_entity: Entity,
    /// Player instance.
    pub player: InstanceId,
    /// Chest entity.
    pub chest: Entity,
    /// The chest is locked.
    pub locked: bool,
    /// The lock is already cracked.
    pub cracked: bool,
    /// Key item name.
    pub key: String,
    /// Lockpick requirement string.
    pub pick_string: String,
    /// Vob name for the log.
    pub vob_name: String,
}

/// Result of one chest-access flow.
#[derive(Debug, Clone)]
pub struct ChestAccessResult {
    /// Player entity.
    pub player_entity: Entity,
    /// Player instance.
    pub player: InstanceId,
    /// Chest entity.
    pub chest: Entity,
    /// Resolved access.
    pub access: ChestAccess,
    /// Vob name for the log.
    pub vob_name: String,
}

/// Results produced by chest access flows, drained by the ECS.
#[derive(Debug, Resource, Clone, Default)]
pub struct ChestAccessChannel {
    results: Arc<Mutex<Vec<ChestAccessResult>>>,
}

impl ChestAccessChannel {
    /// Queues one result for the ECS.
    pub fn send(&self, result: ChestAccessResult) {
        self.results
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(result);
    }

    /// Drains the queued results.
    pub fn take(&self) -> Vec<ChestAccessResult> {
        std::mem::take(&mut *self.results.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// One operation the world asks the sim to run.
pub enum SimRequest {
    /// An input press a runtime flow awaits.
    InputAction(ScriptInputAction),
    /// Set or clear the npc body state reported to the scripts.
    SetNpcBodyState {
        /// Npc instance.
        instance: InstanceId,
        /// Body state, `None` clears it.
        state: Option<i32>,
    },
    /// Resolve a mob scheme body state and set it on the npc.
    SetNpcMobBodyState {
        /// Npc instance.
        instance: InstanceId,
        /// Mob scheme.
        scheme: StringCanon,
    },
    /// Set the script dialog-active flag.
    SetDialogActive {
        /// Whether a conversation is open.
        active: bool,
    },
    /// Add an item to an npc inventory.
    AddInventory {
        /// Npc instance.
        npc: InstanceId,
        /// Item instance.
        item: InstanceId,
        /// Amount.
        count: i32,
    },
    /// Run the mob `onStateFunc` hook.
    CallMobStateHook {
        /// Npc instance.
        instance: InstanceId,
        /// Hook function name.
        function: String,
        /// Mob state.
        state: i32,
    },
    /// Draw the npc's melee weapon if it has one and it is not drawn.
    DrawMeleeWeapon {
        /// Npc instance.
        npc: InstanceId,
    },
    /// Run the script death state.
    FinishDeath {
        /// Npc instance.
        instance: InstanceId,
        /// Killer, `None` when unknown.
        killer: Option<InstanceId>,
    },
    /// Run the script unconscious state for an npc without an active flow.
    KnockOut {
        /// Npc instance.
        instance: InstanceId,
        /// Killer, `None` when unknown.
        killer: Option<InstanceId>,
    },
    /// Kill a knocked-out npc from a finishing move.
    FinishKnockout {
        /// Knocked-out target.
        target: InstanceId,
        /// Attacker, the last hitter.
        killer: Option<InstanceId>,
    },
    /// Report the player's lockpick result.
    PicklockResult {
        /// Player instance.
        player: InstanceId,
        /// The lock was picked.
        success: bool,
        /// The lockpick broke.
        broken: bool,
    },
    /// Deliver a passive perception to every listed receiver.
    PassivePerception {
        /// Receivers that should run the callback.
        receivers: Vec<InstanceId>,
        /// Emitting instance.
        source: InstanceId,
        /// Target instance.
        other: InstanceId,
        /// Victim instance.
        victim: Option<InstanceId>,
        /// Perception id.
        perception: i32,
    },
    /// Rebuild the journal topic snapshot and send it to the world.
    RequestJournalTopics,
    // Resolve a hit into damage.
    ForwardDamage(HitEvent),
    /// Run a Daedalus function with no arguments (`oCTriggerScript`).
    CallScriptFunction {
        /// Function symbol name.
        name: String,
    },
    /// Deliver an event to an npc flow.
    SendNpcEvent {
        /// Npc instance.
        instance: InstanceId,
        /// Event.
        event: NpcPortEvent,
    },
    /// Deliver an event to the dialog flow.
    ForwardDialog(DialogPortEvent),
    /// Publish the sight cache to the perception flows.
    PublishPerception(PerceptionFacts),
    /// Start the flow of an npc once it has an elected entity.
    StartNpcFlow {
        /// Npc instance.
        instance: InstanceId,
        /// Entity bits of the elected entity.
        entity: u64,
        /// Active routine entry at spawn.
        entry: Option<RoutineEntry>,
    },
    /// Cancel the flow of an npc immediately (despawned entity).
    CancelNpcFlow {
        /// Npc instance.
        instance: InstanceId,
    },
    /// Start the perception flow of an npc.
    StartPerceptionFlow {
        /// Npc instance.
        instance: InstanceId,
    },
    /// Cancel the perception flow of an npc.
    CancelPerceptionFlow {
        /// Npc instance.
        instance: InstanceId,
    },
    /// Start the one-shot mob-use script checks.
    StartMobUseFlow {
        /// Copied mob-use data.
        request: MobUseRequest,
    },
    /// Start the one-shot chest-access script checks.
    StartChestAccessFlow {
        /// Copied chest data.
        request: ChestAccessRequest,
        /// Result channel the flow writes to.
        channel: ChestAccessChannel,
    },
    /// Start one inventory operation flow.
    StartInventoryFlow {
        /// Copied inventory request.
        request: crate::gui::inventory::InventoryRequest,
        /// Result channel the flow writes to.
        channel: crate::gui::inventory::InventoryFlowChannel,
    },
}

/// Sending half of the world -> sim command channel.
#[derive(Resource, Default)]
pub struct SimPort {
    sender: Option<Sender<SimRequest>>,
    ready: AtomicBool,
}

impl SimPort {
    /// Creates a port from the channel sender.
    #[must_use]
    pub fn new(sender: Sender<SimRequest>) -> Self {
        Self {
            sender: Some(sender),
            ready: AtomicBool::new(false),
        }
    }

    /// Installs the sender once the app created the channel.
    pub fn install(&mut self, sender: Sender<SimRequest>) {
        self.sender = Some(sender);
    }

    /// Marks the sim worker/runtime as available.
    pub fn set_ready(&self, ready: bool) {
        self.ready.store(ready, Ordering::Relaxed);
    }

    /// Whether the worker/runtime is available and requests are applied.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Relaxed)
    }

    /// Queues one request. Dropped when no app receiver is installed.
    pub fn send(&self, request: SimRequest) {
        if let Some(sender) = &self.sender
            && sender.send(request).is_err()
        {
            // The app receiver is gone; the request cannot be applied.
        }
    }
}

/// Run condition: the sim worker/runtime is available.
#[must_use]
pub fn sim_port_ready(port: Res<SimPort>) -> bool {
    port.is_ready()
}

/// Creates the channel pair used by [`SimPort`] and the app drain system.
#[must_use]
pub fn sim_port_channel() -> (Sender<SimRequest>, std::sync::mpsc::Receiver<SimRequest>) {
    channel()
}
