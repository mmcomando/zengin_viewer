//! Semantic model of the G2 `C_FOCUS` target focus ranges.

use super::access::ScriptVmAccess;
use super::registry::FieldSlot;

/// `C_FOCUS` members modeled by the host.
#[derive(Debug, Default, Clone)]
pub struct Focus {
    /// Long-range npc focus distance.
    pub npc_longrange: f32,
    /// Inner npc focus range.
    pub npc_range1: f32,
    /// Outer npc focus range.
    pub npc_range2: f32,
    /// Npc focus azimuth in degrees.
    pub npc_azi: f32,
    /// Npc lower elevation bound in degrees.
    pub npc_elevdo: f32,
    /// Npc upper elevation bound in degrees.
    pub npc_elevup: f32,
    /// Npc focus priority.
    pub npc_prio: i32,
    /// Inner item focus range.
    pub item_range1: f32,
    /// Outer item focus range.
    pub item_range2: f32,
    /// Item focus azimuth in degrees.
    pub item_azi: f32,
    /// Item lower elevation bound in degrees.
    pub item_elevdo: f32,
    /// Item upper elevation bound in degrees.
    pub item_elevup: f32,
    /// Item focus priority.
    pub item_prio: i32,
    /// Inner mob focus range.
    pub mob_range1: f32,
    /// Outer mob focus range.
    pub mob_range2: f32,
    /// Mob focus azimuth in degrees.
    pub mob_azi: f32,
    /// Mob lower elevation bound in degrees.
    pub mob_elevdo: f32,
    /// Mob upper elevation bound in degrees.
    pub mob_elevup: f32,
    /// Mob focus priority.
    pub mob_prio: i32,
}

mod offset {
    pub const NPC_LONGRANGE: u32 = 0;
    pub const NPC_RANGE1: u32 = 4;
    pub const NPC_RANGE2: u32 = 8;
    pub const NPC_AZI: u32 = 12;
    pub const NPC_ELEVDO: u32 = 16;
    pub const NPC_ELEVUP: u32 = 20;
    pub const NPC_PRIO: u32 = 24;
    pub const ITEM_RANGE1: u32 = 28;
    pub const ITEM_RANGE2: u32 = 32;
    pub const ITEM_AZI: u32 = 36;
    pub const ITEM_ELEVDO: u32 = 40;
    pub const ITEM_ELEVUP: u32 = 44;
    pub const ITEM_PRIO: u32 = 48;
    pub const MOB_RANGE1: u32 = 52;
    pub const MOB_RANGE2: u32 = 56;
    pub const MOB_AZI: u32 = 60;
    pub const MOB_ELEVDO: u32 = 64;
    pub const MOB_ELEVUP: u32 = 68;
    pub const MOB_PRIO: u32 = 72;
}

pub(crate) const FIELD_SLOTS: &[FieldSlot] = &[
    FieldSlot {
        member: "npc_longrange",
        element: 0,
        offset: offset::NPC_LONGRANGE,
        count: 1,
    },
    FieldSlot {
        member: "npc_range1",
        element: 0,
        offset: offset::NPC_RANGE1,
        count: 1,
    },
    FieldSlot {
        member: "npc_range2",
        element: 0,
        offset: offset::NPC_RANGE2,
        count: 1,
    },
    FieldSlot {
        member: "npc_azi",
        element: 0,
        offset: offset::NPC_AZI,
        count: 1,
    },
    FieldSlot {
        member: "npc_elevdo",
        element: 0,
        offset: offset::NPC_ELEVDO,
        count: 1,
    },
    FieldSlot {
        member: "npc_elevup",
        element: 0,
        offset: offset::NPC_ELEVUP,
        count: 1,
    },
    FieldSlot {
        member: "npc_prio",
        element: 0,
        offset: offset::NPC_PRIO,
        count: 1,
    },
    FieldSlot {
        member: "item_range1",
        element: 0,
        offset: offset::ITEM_RANGE1,
        count: 1,
    },
    FieldSlot {
        member: "item_range2",
        element: 0,
        offset: offset::ITEM_RANGE2,
        count: 1,
    },
    FieldSlot {
        member: "item_azi",
        element: 0,
        offset: offset::ITEM_AZI,
        count: 1,
    },
    FieldSlot {
        member: "item_elevdo",
        element: 0,
        offset: offset::ITEM_ELEVDO,
        count: 1,
    },
    FieldSlot {
        member: "item_elevup",
        element: 0,
        offset: offset::ITEM_ELEVUP,
        count: 1,
    },
    FieldSlot {
        member: "item_prio",
        element: 0,
        offset: offset::ITEM_PRIO,
        count: 1,
    },
    FieldSlot {
        member: "mob_range1",
        element: 0,
        offset: offset::MOB_RANGE1,
        count: 1,
    },
    FieldSlot {
        member: "mob_range2",
        element: 0,
        offset: offset::MOB_RANGE2,
        count: 1,
    },
    FieldSlot {
        member: "mob_azi",
        element: 0,
        offset: offset::MOB_AZI,
        count: 1,
    },
    FieldSlot {
        member: "mob_elevdo",
        element: 0,
        offset: offset::MOB_ELEVDO,
        count: 1,
    },
    FieldSlot {
        member: "mob_elevup",
        element: 0,
        offset: offset::MOB_ELEVUP,
        count: 1,
    },
    FieldSlot {
        member: "mob_prio",
        element: 0,
        offset: offset::MOB_PRIO,
        count: 1,
    },
];

impl ScriptVmAccess for Focus {
    fn read(&self, offset: u32, element: u32) -> Option<i32> {
        if element != 0 {
            return None;
        }
        match offset {
            offset::NPC_LONGRANGE => Some(self.npc_longrange.to_bits() as i32),
            offset::NPC_RANGE1 => Some(self.npc_range1.to_bits() as i32),
            offset::NPC_RANGE2 => Some(self.npc_range2.to_bits() as i32),
            offset::NPC_AZI => Some(self.npc_azi.to_bits() as i32),
            offset::NPC_ELEVDO => Some(self.npc_elevdo.to_bits() as i32),
            offset::NPC_ELEVUP => Some(self.npc_elevup.to_bits() as i32),
            offset::NPC_PRIO => Some(self.npc_prio),
            offset::ITEM_RANGE1 => Some(self.item_range1.to_bits() as i32),
            offset::ITEM_RANGE2 => Some(self.item_range2.to_bits() as i32),
            offset::ITEM_AZI => Some(self.item_azi.to_bits() as i32),
            offset::ITEM_ELEVDO => Some(self.item_elevdo.to_bits() as i32),
            offset::ITEM_ELEVUP => Some(self.item_elevup.to_bits() as i32),
            offset::ITEM_PRIO => Some(self.item_prio),
            offset::MOB_RANGE1 => Some(self.mob_range1.to_bits() as i32),
            offset::MOB_RANGE2 => Some(self.mob_range2.to_bits() as i32),
            offset::MOB_AZI => Some(self.mob_azi.to_bits() as i32),
            offset::MOB_ELEVDO => Some(self.mob_elevdo.to_bits() as i32),
            offset::MOB_ELEVUP => Some(self.mob_elevup.to_bits() as i32),
            offset::MOB_PRIO => Some(self.mob_prio),
            _ => None,
        }
    }

    fn write(&mut self, offset: u32, element: u32, value: i32) -> bool {
        if element != 0 {
            return false;
        }
        match offset {
            offset::NPC_LONGRANGE => self.npc_longrange = f32::from_bits(value as u32),
            offset::NPC_RANGE1 => self.npc_range1 = f32::from_bits(value as u32),
            offset::NPC_RANGE2 => self.npc_range2 = f32::from_bits(value as u32),
            offset::NPC_AZI => self.npc_azi = f32::from_bits(value as u32),
            offset::NPC_ELEVDO => self.npc_elevdo = f32::from_bits(value as u32),
            offset::NPC_ELEVUP => self.npc_elevup = f32::from_bits(value as u32),
            offset::NPC_PRIO => self.npc_prio = value,
            offset::ITEM_RANGE1 => self.item_range1 = f32::from_bits(value as u32),
            offset::ITEM_RANGE2 => self.item_range2 = f32::from_bits(value as u32),
            offset::ITEM_AZI => self.item_azi = f32::from_bits(value as u32),
            offset::ITEM_ELEVDO => self.item_elevdo = f32::from_bits(value as u32),
            offset::ITEM_ELEVUP => self.item_elevup = f32::from_bits(value as u32),
            offset::ITEM_PRIO => self.item_prio = value,
            offset::MOB_RANGE1 => self.mob_range1 = f32::from_bits(value as u32),
            offset::MOB_RANGE2 => self.mob_range2 = f32::from_bits(value as u32),
            offset::MOB_AZI => self.mob_azi = f32::from_bits(value as u32),
            offset::MOB_ELEVDO => self.mob_elevdo = f32::from_bits(value as u32),
            offset::MOB_ELEVUP => self.mob_elevup = f32::from_bits(value as u32),
            offset::MOB_PRIO => self.mob_prio = value,
            _ => return false,
        }
        true
    }
}
