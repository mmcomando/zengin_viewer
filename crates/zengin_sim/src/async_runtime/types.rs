use crate::state::RoutineEntry;
use crate::symbol_id::{FunctionId, InstanceId};

/// Opaque entity token carried by flow events; the world maps it to its own
/// entity type.
pub type EntityToken = u64;

pub use crate::state::ActionCommand;

/// Input action forwarded from the ECS to runtime futures. The payload is the
/// input map's action tag; the world owns the tag assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptInputAction {
    /// Gameplay action tag.
    Gameplay(u32),
    /// GUI action tag.
    Gui(u32),
    /// Shared action tag.
    Shared(u32),
}

/// Handle to a flow spawned on the runtime thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScriptTaskId(u64);

impl ScriptTaskId {
    pub(super) fn new(value: u64) -> Self {
        Self(value)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

/// Dialog events forwarded from the ECS to the dialog flow.
#[derive(Debug, Clone)]
pub enum ScriptDialogEvent {
    Talk {
        npc_from: InstanceId,
        npc_talk_to: InstanceId,
        npc_name: String,
    },
    Open {
        npc_from: InstanceId,
        npc_talk_to: InstanceId,
        npc_name: String,
    },
    RefreshRoots {
        npc_from: InstanceId,
        npc_talk_to: InstanceId,
    },
    ChooseOption {
        npc_from: InstanceId,
        npc_talk_to: InstanceId,
        sequence_function_id: FunctionId,
        info_instance_id: Option<InstanceId>,
        from_sub_choices: bool,
        trade: bool,
    },
    Closed,
}

/// State change delivered to a per-instance npc flow.
#[derive(Debug, Clone, PartialEq)]
pub enum NpcEvent {
    /// The active routine entry appeared, changed or disappeared.
    RoutineEntry(Option<RoutineEntry>),
    /// The npc started or stopped talking.
    Talk(bool),
    /// An ai action request from the script bridge.
    Command(ActionCommand),
    /// The ECS finished or cancelled the action with this sequence number.
    ActionFinished { seq: u64 },
    /// The start hook's requests reached the ECS; the first loop may run.
    ActionsFlushed { request: u64 },
    /// The npc died; the flow runs the death state and stops.
    Died { killer: Option<InstanceId> },
    /// An entity of the instance gained a visual, with the entry active at that
    /// moment.
    Activated {
        entity: EntityToken,
        entry: Option<RoutineEntry>,
    },
    /// An entity of the instance lost its visual.
    Deactivated(EntityToken),
}
