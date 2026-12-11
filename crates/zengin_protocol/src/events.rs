//! Combat hits resolved by the simulation.

use glam::Vec3;

use crate::{AttackKind, InstanceId};

/// A hit whose damage is resolved by the sim.
#[derive(Debug, Clone, Copy)]
pub struct HitEvent {
    /// Target instance.
    pub target: InstanceId,
    /// Attacker instance.
    pub shooter: InstanceId,
    /// Kind of attack.
    pub attack: AttackKind,
    /// Target is the player.
    pub is_player: bool,
    /// World position of the hit in meters.
    pub position: Vec3,
    /// Flat damage that bypasses the combat formula (`oCTouchDamage`).
    pub damage: Option<i32>,
}
