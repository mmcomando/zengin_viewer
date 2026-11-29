use input_core::{GameplayAction, GuiAction, SharedAction};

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
