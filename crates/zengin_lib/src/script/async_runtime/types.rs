use bevy::ecs::entity::Entity;
use bevy::math::Vec3;
use input_core::{GameplayAction, GuiAction, SharedAction};

use crate::script::manager::AttackKind;
use crate::script::state::RoutineEntry;
use crate::script::symbol_id::{FunctionId, InstanceId};

/// Input action forwarded from the ECS to runtime futures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptInputAction {
    Gameplay(GameplayAction),
    Gui(GuiAction),
    Shared(SharedAction),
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
        npc_entity: Entity,
        npc_from: InstanceId,
        npc_talk_to: InstanceId,
        npc_name: String,
    },
    Open {
        npc_entity: Entity,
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

/// A hit whose script damage calculation runs on the worker.
#[derive(Debug, Clone, Copy)]
pub struct ScriptDamageEvent {
    pub target: Entity,
    pub target_instance: InstanceId,
    pub shooter: InstanceId,
    pub attack: AttackKind,
    pub is_player: bool,
    pub position: Vec3,
}

/// State change delivered to a per-instance npc flow.
#[derive(Debug, Clone, PartialEq)]
pub enum NpcEvent {
    /// The active routine entry appeared, changed or disappeared.
    RoutineEntry(Option<RoutineEntry>),
    /// The npc started or stopped talking.
    Talk(bool),
    /// Whether an action is executing or queued for the npc.
    Busy(bool),
    /// The start hook's requests reached the ECS; the first loop may run.
    ActionsFlushed { request: u64 },
    /// An `AI_StartState` request reached the front of the action queue.
    StartState {
        state: FunctionId,
        other: Option<InstanceId>,
    },
    /// The npc died; the flow runs the death state and stops.
    Died { killer: Option<InstanceId> },
    /// An entity of the instance gained a visual, with the entry active at that
    /// moment.
    Activated {
        entity: Entity,
        entry: Option<RoutineEntry>,
    },
    /// An entity of the instance lost its visual.
    Deactivated(Entity),
}
