//! Flow-side npc action queue, mirroring the engine's `aiQueue` coalescing.

use std::collections::VecDeque;

use crate::script::string_value::StringCanon;
use crate::script::symbol_id::{FunctionId, InstanceId};

/// Upper bound of queued actions, including the action at the front.
const MAX_QUEUED_ACTIONS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum QueuedAction {
    GoTo(StringCanon),
    GotoNpc(InstanceId),
    Attack(InstanceId),
    UseMob {
        scheme: StringCanon,
        state: i32,
    },
    UseItemState {
        item: InstanceId,
        scheme: StringCanon,
        state: i32,
    },
    Wait {
        remaining: f32,
    },
    StandUp,
    StartState {
        state: FunctionId,
        other: Option<InstanceId>,
    },
}

#[derive(Default)]
pub(super) struct ActionQueue {
    actions: VecDeque<QueuedAction>,
}

impl ActionQueue {
    /// A new destination replaces the queued one instead of stacking behind it.
    pub(super) fn push_goto(&mut self, waypoint: StringCanon) -> bool {
        let queued = self
            .actions
            .iter()
            .rposition(|action| matches!(action, QueuedAction::GoTo(_)));
        if let Some(index) = queued {
            if let Some(QueuedAction::GoTo(action)) = self.actions.get_mut(index) {
                *action = waypoint;
            }
            return true;
        }
        self.push_back(QueuedAction::GoTo(waypoint))
    }

    /// Repeated `AI_GotoNpc` requests for the same target do not stack.
    pub(super) fn push_goto_npc(&mut self, target: InstanceId) -> bool {
        let queued = self
            .actions
            .iter()
            .any(|action| matches!(action, QueuedAction::GotoNpc(queued) if *queued == target));
        if queued {
            return true;
        }
        self.push_back(QueuedAction::GotoNpc(target))
    }

    /// Only the latest request for a mob scheme matters; the routine loop
    /// re-issues it until the body state changes.
    pub(super) fn push_use_mob(&mut self, scheme: StringCanon, state: i32) -> bool {
        let queued = self
            .actions
            .iter()
            .position(|action| matches!(action, QueuedAction::UseMob { scheme: queued, .. } if *queued == scheme));
        if let Some(index) = queued {
            if let Some(QueuedAction::UseMob {
                state: queued_state,
                ..
            }) = self.actions.get_mut(index)
            {
                *queued_state = state;
            }
            return true;
        }
        self.push_back(QueuedAction::UseMob { scheme, state })
    }

    /// Only an identical `AI_UseItemToState` request is deduplicated.
    pub(super) fn push_use_item_state(
        &mut self,
        item: InstanceId,
        scheme: StringCanon,
        state: i32,
    ) -> bool {
        let queued = self.actions.iter().any(|action| {
            matches!(action, QueuedAction::UseItemState { item: queued_item, state: queued_state, .. }
                if *queued_item == item && *queued_state == state)
        });
        if queued {
            return true;
        }
        self.push_back(QueuedAction::UseItemState {
            item,
            scheme,
            state,
        })
    }

    /// Waits always append; several waits in a row are legitimate.
    pub(super) fn push_wait(&mut self, remaining: f32) -> bool {
        self.push_back(QueuedAction::Wait { remaining })
    }

    /// A repeated `AI_StandUp` is a no-op.
    pub(super) fn push_stand_up(&mut self) -> bool {
        if self
            .actions
            .iter()
            .any(|action| matches!(action, QueuedAction::StandUp))
        {
            return true;
        }
        self.push_back(QueuedAction::StandUp)
    }

    /// A repeated `AI_StartState` for the same state is a no-op.
    pub(super) fn push_start_state(
        &mut self,
        state: FunctionId,
        other: Option<InstanceId>,
    ) -> bool {
        if self.actions.iter().any(
            |action| matches!(action, QueuedAction::StartState { state: queued, .. } if *queued == state),
        ) {
            return true;
        }
        self.push_back(QueuedAction::StartState { state, other })
    }

    /// Attacks always append; the AI-state loop gate prevents duplicates.
    pub(super) fn push_attack(&mut self, target: InstanceId) -> bool {
        self.push_back(QueuedAction::Attack(target))
    }

    /// Whether an attack on `target` is already queued.
    pub(super) fn has_attack(&self, target: InstanceId) -> bool {
        self.actions
            .iter()
            .any(|action| matches!(action, QueuedAction::Attack(queued) if *queued == target))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    pub(super) fn pop_front(&mut self) -> Option<QueuedAction> {
        self.actions.pop_front()
    }

    /// Drops every queued action (`Npc_ClearAIQueue`).
    pub(super) fn clear(&mut self) {
        self.actions.clear();
    }

    fn push_back(&mut self, action: QueuedAction) -> bool {
        if self.actions.len() >= MAX_QUEUED_ACTIONS {
            return false;
        }
        self.actions.push_back(action);
        true
    }
}
