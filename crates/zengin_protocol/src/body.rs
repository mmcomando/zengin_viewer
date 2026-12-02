//! Body-state values shared by the sim host and the world.
//!
//! The numeric values match the script `BS_*` constants and are reported by
//! `Npc_GetBodyState` / compared by `Npc_HasBodyFlag`.

/// `BS_STAND`: interruptable with free hands, the state of an idle npc.
pub const BS_STAND: i32 = BS_FLAG_INTERRUPTABLE | BS_FLAG_FREEHANDS;
/// `BS_SIT`: seated in a chair, bench or on the ground.
pub const BS_SIT: i32 = 0b1011 | BS_FLAG_FREEHANDS;
/// `BS_LIE`: lying in a bed.
pub const BS_LIE: i32 = 12;
/// `BS_ITEMINTERACT`: the npc is using an item with `AI_UseItemToState`.
pub const BS_ITEMINTERACT: i32 = 0b1110 | BS_FLAG_INTERRUPTABLE;

/// `BS_FLAG_INTERRUPTABLE` body-state bit.
pub const BS_FLAG_INTERRUPTABLE: i32 = 1 << 15;
/// `BS_FLAG_FREEHANDS` body-state bit.
pub const BS_FLAG_FREEHANDS: i32 = 1 << 16;
