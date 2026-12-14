//! Requests the script host and the npc flows produce for the world.
//!
//! The sim never touches Bevy messages or ECS types. It sends [`ScriptOutput`]
//! values through [`ScriptOutputPort`]; the world implements the port and maps
//! each value to its own message/component types.

use std::sync::Arc;

use glam::Vec3;
pub use zengin_protocol::{DocumentModel, NpcFlowCommand, OverlayRequest};

use crate::journal::JournalAction;
use crate::signals::ScriptSignals;
use crate::{FunctionId, InstanceId, ItemObjectId, StringCanon};

/// Entity spawn requested by `wld_insertnpc`/`wld_insertitem`.
#[derive(Debug, Clone)]
#[allow(
    missing_docs,
    reason = "variant fields mirror the world message fields"
)]
pub enum SpawnRequest {
    /// Spawn the npc instance at the named waypoint/spot.
    Npc {
        instance: InstanceId,
        spawn_at_place: String,
    },
    /// Spawn the item instance at the named waypoint/spot.
    Item {
        instance: InstanceId,
        spawn_at_place: String,
    },
}

/// One request produced by the sim for the world.
///
/// Variant fields mirror the world-side message types; the world maps each
/// value to its own `Message` when it implements [`ScriptOutputPort`].
#[derive(Debug, Clone)]
#[allow(
    missing_docs,
    reason = "variant fields mirror the world message fields"
)]
pub enum ScriptOutput {
    /// Flow lifecycle command.
    NpcFlow(NpcFlowCommand),
    /// `Wld_SetTime`.
    SetGameTime { hour: i32, minute: i32 },
    /// `AI_PlayAni`/`AI_PlayAniBS`.
    Animation {
        instance_id: InstanceId,
        animation: StringCanon,
    },
    /// `AI_UseMob`; `state > 0` attaches, `state <= 0` releases.
    UseMob {
        instance_id: InstanceId,
        mob_name: StringCanon,
        state: i32,
    },
    /// `AI_UseItemToState`, `item` is the item type object.
    UseItemState {
        instance_id: InstanceId,
        item: InstanceId,
        scheme: StringCanon,
        state: i32,
    },
    /// `AI_WaitMS`.
    Wait {
        instance_id: InstanceId,
        milliseconds: i32,
    },
    /// `AI_StandUp`/`AI_StandUpQuick`.
    StandUp { instance_id: InstanceId },
    /// `AI_Dodge`.
    Dodge { instance_id: InstanceId },
    /// `AI_Flee`: run away from `target`.
    Flee {
        instance_id: InstanceId,
        target: InstanceId,
    },
    /// `AI_StartState`.
    StartState {
        instance_id: InstanceId,
        state: FunctionId,
        other: Option<InstanceId>,
    },
    /// `AI_GoToWP`; `waypoint` is a string symbol id.
    Goto {
        instance_id: InstanceId,
        waypoint: i32,
    },
    /// `AI_GotoFP`/`AI_GotoNextFP`.
    GotoFreepoint {
        instance_id: InstanceId,
        point_name: StringCanon,
    },
    /// `AI_GotoNpc`.
    GotoNpc {
        instance_id: InstanceId,
        target: InstanceId,
    },
    /// Overlay change.
    Overlay {
        instance_id: InstanceId,
        request: OverlayRequest,
    },
    /// `AI_AlignToWP`.
    AlignToWaypoint { instance_id: InstanceId },
    /// `AI_TurnToNPC`.
    TurnToNpc {
        instance_id: InstanceId,
        target: InstanceId,
    },
    /// `AI_ProcessInfos`.
    ProcessInfos { npc: InstanceId, other: InstanceId },
    /// `AI_Attack`.
    Attack {
        instance_id: InstanceId,
        target: InstanceId,
    },
    /// `AI_FinishingMove`.
    FinishingMove {
        instance_id: InstanceId,
        target: InstanceId,
    },
    /// Barrier for the dialog lines of the current dialog script call.
    DialogOutput { instance_id: InstanceId },
    /// `Npc_ClearAIQueue`.
    ClearAiQueue { instance_id: InstanceId },
    /// `wld_insertnpc`/`wld_insertitem`.
    Spawn(SpawnRequest),
    /// Inventory gain, logged when the receiver is the player.
    InventoryGain {
        npc: InstanceId,
        item: ItemObjectId,
        count: i32,
        display_name: String,
    },
    /// `PrintScreen`/`AI_PrintScreen`.
    ScreenMessage {
        text: String,
        x: i32,
        y: i32,
        time_sec: i32,
    },
    /// `Print`.
    PrintLine(String),
    /// `Doc_Show` document/map viewer request.
    ShowDocument(DocumentModel),
    /// `wld_sendtrigger`/`wld_senduntrigger` addressed to a vob name.
    VobTrigger {
        /// Target vob name.
        target: String,
        /// Send an untrigger instead of a trigger event.
        untrigger: bool,
    },

    /// `Npc_SendPassivePerc`.
    PassivePerception {
        source: InstanceId,
        other: InstanceId,
        victim: Option<InstanceId>,
        perception: i32,
    },
    /// `AI_OutputSVM`/`AI_OutputSVM_Overlay`.
    SvmLine {
        speaker: InstanceId,
        sound: String,
        position: Option<Vec3>,
        overlay: bool,
    },
    /// `Snd_Play`/`Snd_Play3D`.
    Sound {
        name: String,
        position: Option<Vec3>,
    },
    /// `Log_*` journal change.
    JournalChange {
        topic: String,
        action: JournalAction,
    },
    /// `Npc_ChangeAttribute` brought the hitpoints to zero.
    NpcDied {
        instance: InstanceId,
        /// Last hitter recorded by the sim, `None` when unknown.
        killer: Option<InstanceId>,
        /// The npc was knocked out when it died, so it has to fall from the
        /// wounded pose instead of the standing death animation.
        knocked_out: bool,
    },
}

/// Receiving side of the sim -> world output stream.
///
/// `send` may be called while the script mutex is held. Implementations must
/// only queue the value; they must not lock the script again.
pub trait ScriptOutputPort: Send + Sync + 'static {
    /// Queues one output.
    fn send(&self, output: ScriptOutput);
    /// Change signals shared with the world.
    fn signals(&self) -> &ScriptSignals;
    /// Drops everything not forwarded to the world yet.
    fn clear(&self);
}

/// Cloneable handle the sim keeps to its output port. Defaults to a no-op port
/// so a manager can be built without a world (tests, menu scripts).
#[derive(Clone)]
pub struct ScriptOutputHandle(Arc<dyn ScriptOutputPort>);

impl Default for ScriptOutputHandle {
    fn default() -> Self {
        Self(Arc::new(NullScriptOutput::new()))
    }
}

impl ScriptOutputHandle {
    /// Wraps an existing port.
    pub fn new(port: Arc<dyn ScriptOutputPort>) -> Self {
        Self(port)
    }

    /// Queues one output.
    pub fn send(&self, output: ScriptOutput) {
        self.0.send(output);
    }

    /// Change signals shared with the world.
    pub fn signals(&self) -> &ScriptSignals {
        self.0.signals()
    }

    /// Drops everything not forwarded to the world yet.
    pub fn clear(&self) {
        self.0.clear();
    }
}

/// Discards every output. Used when a script runs without a world (tests).
#[derive(Default)]
pub struct NullScriptOutput {
    signals: ScriptSignals,
}

impl NullScriptOutput {
    /// Creates the no-op port.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl ScriptOutputPort for NullScriptOutput {
    fn send(&self, _output: ScriptOutput) {}

    fn signals(&self) -> &ScriptSignals {
        &self.signals
    }

    fn clear(&self) {
        self.signals.clear();
    }
}
