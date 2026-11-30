use bevy::ecs::entity::Entity;
use bevy::math::Vec3;
use input_core::{GameplayAction, GuiAction, SharedAction};

use crate::script::manager::AttackKind;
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
