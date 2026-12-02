//! Combat value types shared by the sim and the world.

use crate::InstanceId;

/// Kind of attack whose damage is being calculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttackKind {
    /// Melee swing, uses the attacker's drawn melee weapon when there is one.
    Melee,
    /// Ranged hit with the given weapon item.
    Ranged(InstanceId),
}
