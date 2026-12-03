//! World-owned command port into the sim worker and runtime.
//!
//! The world never names the sim worker/runtime types. Systems queue
//! [`SimRequest`] values on [`SimPort`]; `zengin_app` drains them and runs the
//! operation on the real worker/runtime. The channel is one-way and ordered,
//! so requests from the same frame keep their order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};

use bevy::prelude::{Res, Resource};
use zengin_protocol::{
    ActionCommand, FunctionId, HitEvent, InstanceId, PerceptionFacts, RoutineEntry, StringCanon,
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

/// One operation the world asks the sim to run.
#[derive(Debug, Clone)]
pub enum SimRequest {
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
    /// Resolve a hit into damage.
    ForwardDamage(HitEvent),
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
