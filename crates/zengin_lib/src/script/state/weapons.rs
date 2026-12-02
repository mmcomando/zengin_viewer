use serde::{Deserialize, Serialize};

pub use zengin_protocol::{WeaponClass, WeaponKind};

/// Weapon mode of an npc, drives the idle animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, bevy::prelude::Reflect)]
pub enum WeaponMode {
    /// No weapon drawn (fists or sheathed).
    Fists,
    /// Melee weapon drawn.
    Melee,
    /// Ranged weapon (bow or crossbow) drawn.
    Ranged,
}

/// `C_Item.mainflag` category bit of armor items (`ITEM_KAT_ARMOR`).
pub const ITEM_MAINFLAG_ARMOR: i32 = 16;

pub use zengin_sim::OverlayRequest;
