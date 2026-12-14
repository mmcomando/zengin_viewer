//! Flow-side npc action queue, mirroring the engine's `aiQueue` coalescing.

use std::collections::VecDeque;

use crate::StringCanon;
use crate::{FunctionId, InstanceId};

/// Upper bound of queued actions, including the action at the front.
const MAX_QUEUED_ACTIONS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum QueuedAction {
    GoTo(StringCanon),
    GotoNpc(InstanceId),
    Attack(InstanceId),
    FinishingMove(InstanceId),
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
    /// Synthesized directly into `executing` to give the ECS a few frames
    /// between two real actions. Never stored in the queue.
    Settle,
    StandUp,
    Dodge,
    Flee(InstanceId),
    /// Wait for the dialog lines produced by the current dialog call to finish.
    DialogOutput,
    StartState {
        state: FunctionId,
        other: Option<InstanceId>,
    },
}

#[derive(Default)]
pub struct ActionQueue {
    actions: VecDeque<QueuedAction>,
}

impl ActionQueue {
    /// A new destination replaces the queued one instead of stacking behind it.
    pub fn push_goto(&mut self, waypoint: StringCanon) -> bool {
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
    pub fn push_goto_npc(&mut self, target: InstanceId) -> bool {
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
    pub fn push_use_mob(&mut self, scheme: StringCanon, state: i32) -> bool {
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
    pub fn push_use_item_state(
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
    pub fn push_wait(&mut self, remaining: f32) -> bool {
        self.push_back(QueuedAction::Wait { remaining })
    }

    /// A repeated `AI_StandUp` is a no-op.
    pub fn push_stand_up(&mut self) -> bool {
        if self
            .actions
            .iter()
            .any(|action| matches!(action, QueuedAction::StandUp))
        {
            return true;
        }
        self.push_back(QueuedAction::StandUp)
    }

    /// A repeated `AI_Dodge` is a no-op (the busy gate already prevents the
    /// per-second loops from stacking steps).
    pub fn push_dodge(&mut self) -> bool {
        if self
            .actions
            .iter()
            .any(|action| matches!(action, QueuedAction::Dodge))
        {
            return true;
        }
        self.push_back(QueuedAction::Dodge)
    }

    /// A repeated `AI_Flee` while one is queued is a no-op; the flee action runs
    /// until the script clears the queue.
    pub fn push_flee(&mut self, target: InstanceId) -> bool {
        if self
            .actions
            .iter()
            .any(|action| matches!(action, QueuedAction::Flee(_)))
        {
            return true;
        }
        self.push_back(QueuedAction::Flee(target))
    }

    /// A repeated `AI_StartState` for the same state is a no-op.
    pub fn push_start_state(&mut self, state: FunctionId, other: Option<InstanceId>) -> bool {
        if self.actions.iter().any(
            |action| matches!(action, QueuedAction::StartState { state: queued, .. } if *queued == state),
        ) {
            return true;
        }
        self.push_back(QueuedAction::StartState { state, other })
    }

    /// Attacks always append; the AI-state loop gate prevents duplicates.
    pub fn push_attack(&mut self, target: InstanceId) -> bool {
        self.push_back(QueuedAction::Attack(target))
    }

    /// A finishing move appends like an attack; the script guards the target
    /// state and the caller does not re-issue it.
    pub fn push_finishing_move(&mut self, target: InstanceId) -> bool {
        self.push_back(QueuedAction::FinishingMove(target))
    }

    /// One barrier per dialog call; the line batch itself is played by the dialog
    /// UI.
    pub fn push_dialog_output(&mut self) -> bool {
        if self
            .actions
            .iter()
            .any(|action| matches!(action, QueuedAction::DialogOutput))
        {
            return true;
        }
        self.push_back(QueuedAction::DialogOutput)
    }

    /// Whether an attack on `target` is already queued.
    pub fn has_attack(&self, target: InstanceId) -> bool {
        self.actions
            .iter()
            .any(|action| matches!(action, QueuedAction::Attack(queued) if *queued == target))
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// Action that would run next, without removing it.
    pub fn front(&self) -> Option<&QueuedAction> {
        self.actions.front()
    }

    pub fn pop_front(&mut self) -> Option<QueuedAction> {
        self.actions.pop_front()
    }

    /// Drops every queued action (`Npc_ClearAIQueue`).
    pub fn clear(&mut self) {
        self.actions.clear();
    }

    /// Keeps only queued `AI_StartState` requests. Used when a dialog opens:
    /// movement stops, but a state the dialog's own info asked for (a
    /// `b_attack` hand-off) still has to run.
    pub fn retain_start_states(&mut self) {
        self.actions
            .retain(|action| matches!(action, QueuedAction::StartState { .. }));
    }

    fn push_back(&mut self, action: QueuedAction) -> bool {
        if self.actions.len() >= MAX_QUEUED_ACTIONS {
            return false;
        }
        self.actions.push_back(action);
        true
    }
}
