use bevy::prelude::*;

use super::position::RoughPositionXZ;

slotmap::new_key_type! {
    /// Opaque generational identity of one managed object.
    pub struct ResidencyHandle;
}

/// Connects an ECS entity to its [`ResidencyHandle`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[require(RoughPositionXZ)]
pub struct StreamingProxy {
    pub handle: ResidencyHandle,
}

impl StreamingProxy {
    pub const fn new(handle: ResidencyHandle) -> Self {
        Self { handle }
    }
}
