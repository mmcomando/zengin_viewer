//! Body-state values of the daedalus `BS_*` constants.
//!
//! Reported by `Npc_GetBodyState` and compared by `Npc_HasBodyFlag`.

/// `BS_STAND`: interruptable with free hands, the state of an idle npc.
pub const BS_STAND: i32 = BS_FLAG_INTERRUPTABLE | BS_FLAG_FREEHANDS;
/// `BS_SIT`: seated in a chair, bench or on the ground.
pub const BS_SIT: i32 = 0b1011 | BS_FLAG_FREEHANDS;
/// `BS_LIE`: lying in a bed.
pub const BS_LIE: i32 = 12;
/// `BS_ITEMINTERACT`: the npc is using an item with `AI_UseItemToState`.
pub const BS_ITEMINTERACT: i32 = 0b1110 | BS_FLAG_INTERRUPTABLE;
/// `BS_MOBINTERACT`: the npc is attached to a non-interruptable mob.
pub const BS_MOBINTERACT: i32 = 15;
/// `BS_MOBINTERACT_INTERRUPT`: the npc is attached to an interruptable mob,
/// the engine default for a mob interaction.
pub const BS_MOBINTERACT_INTERRUPT: i32 = 0b1_0000 | BS_FLAG_INTERRUPTABLE;
/// `BS_CLIMB`: the npc is climbing a ladder.
pub const BS_CLIMB: i32 = 0b1001 | BS_FLAG_INTERRUPTABLE;
/// `BS_DEAD`: the npc is dead.
pub const BS_DEAD: i32 = 23;

/// `BS_FLAG_INTERRUPTABLE` body-state bit.
pub const BS_FLAG_INTERRUPTABLE: i32 = 1 << 15;
/// `BS_FLAG_FREEHANDS` body-state bit.
pub const BS_FLAG_FREEHANDS: i32 = 1 << 16;

/// `BS_MOD_HIDDEN` body-state modifier bit.
pub const BS_MOD_HIDDEN: i32 = 1 << 7;
/// `BS_MOD_DRUNK` body-state modifier bit.
pub const BS_MOD_DRUNK: i32 = 1 << 8;
/// `BS_MOD_NUTS` body-state modifier bit.
pub const BS_MOD_NUTS: i32 = 1 << 9;
/// `BS_MOD_BURNING` body-state modifier bit.
pub const BS_MOD_BURNING: i32 = 1 << 10;
/// `BS_MOD_CONTROLLED` body-state modifier bit.
pub const BS_MOD_CONTROLLED: i32 = 1 << 11;
