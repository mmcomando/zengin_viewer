use super::handle::ResidencyHandle;

/// Desired existence of one managed handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ResidencyState {
    /// The entity should exist.
    #[default]
    Present,
    /// The entity should not exist.
    Stored,
}

/// Action the manager asks the caller to apply to the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResidencyRequest {
    /// Remove the entity and keep the handle stored.
    Despawn(ResidencyHandle),
    /// Create the entity from the caller's stored data.
    Spawn(ResidencyHandle),
}

impl ResidencyRequest {
    pub fn handle(self) -> ResidencyHandle {
        match self {
            Self::Despawn(handle) | Self::Spawn(handle) => handle,
        }
    }
}
