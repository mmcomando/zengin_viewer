//! Input presses the runtime flows await.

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
