//! Semantic model of the G2 `C_SPELL` spell definition members.

use super::access::ScriptVmAccess;
use super::registry::FieldSlot;

/// `C_SPELL` members modeled by the host.
#[derive(Debug, Default, Clone)]
pub struct Spell {
    /// Mana invested per damage step.
    pub time_per_mana: f32,
    /// Damage added per spell level.
    pub damage_per_level: i32,
    /// Damage type.
    pub damagetype: i32,
    /// Spell type (`SPELL_*`).
    pub spelltype: i32,
    /// Whether the caster cannot turn while investing.
    pub can_turn_during_invest: i32,
    /// Whether the caster can change targets while investing.
    pub can_change_target_during_invest: i32,
    /// Whether the spell affects multiple targets.
    pub is_multi_effect: i32,
    /// Target collection algorithm (`TARGET_COLLECT_*`).
    pub target_collect_algo: i32,
    /// Target collection type (`TARGET_TYPE_*`).
    pub target_collect_type: i32,
    /// Target collection range.
    pub target_collect_range: i32,
    /// Target collection azimuth in degrees.
    pub target_collect_azi: i32,
    /// Target collection elevation in degrees.
    pub target_collect_elev: i32,
}

mod offset {
    pub const TIME_PER_MANA: u32 = 0;
    pub const DAMAGE_PER_LEVEL: u32 = 4;
    pub const DAMAGETYPE: u32 = 8;
    pub const SPELLTYPE: u32 = 12;
    pub const CAN_TURN_DURING_INVEST: u32 = 16;
    pub const CAN_CHANGE_TARGET_DURING_INVEST: u32 = 20;
    pub const IS_MULTI_EFFECT: u32 = 24;
    pub const TARGET_COLLECT_ALGO: u32 = 28;
    pub const TARGET_COLLECT_TYPE: u32 = 32;
    pub const TARGET_COLLECT_RANGE: u32 = 36;
    pub const TARGET_COLLECT_AZI: u32 = 40;
    pub const TARGET_COLLECT_ELEV: u32 = 44;
}

pub(crate) const FIELD_SLOTS: &[FieldSlot] = &[
    FieldSlot {
        member: "time_per_mana",
        element: 0,
        offset: offset::TIME_PER_MANA,
        count: 1,
    },
    FieldSlot {
        member: "damage_per_level",
        element: 0,
        offset: offset::DAMAGE_PER_LEVEL,
        count: 1,
    },
    FieldSlot {
        member: "damagetype",
        element: 0,
        offset: offset::DAMAGETYPE,
        count: 1,
    },
    FieldSlot {
        member: "spelltype",
        element: 0,
        offset: offset::SPELLTYPE,
        count: 1,
    },
    FieldSlot {
        member: "canturnduringinvest",
        element: 0,
        offset: offset::CAN_TURN_DURING_INVEST,
        count: 1,
    },
    FieldSlot {
        member: "canchangetargetduringinvest",
        element: 0,
        offset: offset::CAN_CHANGE_TARGET_DURING_INVEST,
        count: 1,
    },
    FieldSlot {
        member: "ismultieffect",
        element: 0,
        offset: offset::IS_MULTI_EFFECT,
        count: 1,
    },
    FieldSlot {
        member: "targetcollectalgo",
        element: 0,
        offset: offset::TARGET_COLLECT_ALGO,
        count: 1,
    },
    FieldSlot {
        member: "targetcollecttype",
        element: 0,
        offset: offset::TARGET_COLLECT_TYPE,
        count: 1,
    },
    FieldSlot {
        member: "targetcollectrange",
        element: 0,
        offset: offset::TARGET_COLLECT_RANGE,
        count: 1,
    },
    FieldSlot {
        member: "targetcollectazi",
        element: 0,
        offset: offset::TARGET_COLLECT_AZI,
        count: 1,
    },
    FieldSlot {
        member: "targetcollectelev",
        element: 0,
        offset: offset::TARGET_COLLECT_ELEV,
        count: 1,
    },
];

impl ScriptVmAccess for Spell {
    fn read(&self, offset: u32, element: u32) -> Option<i32> {
        if element != 0 {
            return None;
        }
        match offset {
            offset::TIME_PER_MANA => Some(self.time_per_mana.to_bits() as i32),
            offset::DAMAGE_PER_LEVEL => Some(self.damage_per_level),
            offset::DAMAGETYPE => Some(self.damagetype),
            offset::SPELLTYPE => Some(self.spelltype),
            offset::CAN_TURN_DURING_INVEST => Some(self.can_turn_during_invest),
            offset::CAN_CHANGE_TARGET_DURING_INVEST => Some(self.can_change_target_during_invest),
            offset::IS_MULTI_EFFECT => Some(self.is_multi_effect),
            offset::TARGET_COLLECT_ALGO => Some(self.target_collect_algo),
            offset::TARGET_COLLECT_TYPE => Some(self.target_collect_type),
            offset::TARGET_COLLECT_RANGE => Some(self.target_collect_range),
            offset::TARGET_COLLECT_AZI => Some(self.target_collect_azi),
            offset::TARGET_COLLECT_ELEV => Some(self.target_collect_elev),
            _ => None,
        }
    }

    fn write(&mut self, offset: u32, element: u32, value: i32) -> bool {
        if element != 0 {
            return false;
        }
        match offset {
            offset::TIME_PER_MANA => self.time_per_mana = f32::from_bits(value as u32),
            offset::DAMAGE_PER_LEVEL => self.damage_per_level = value,
            offset::DAMAGETYPE => self.damagetype = value,
            offset::SPELLTYPE => self.spelltype = value,
            offset::CAN_TURN_DURING_INVEST => self.can_turn_during_invest = value,
            offset::CAN_CHANGE_TARGET_DURING_INVEST => self.can_change_target_during_invest = value,
            offset::IS_MULTI_EFFECT => self.is_multi_effect = value,
            offset::TARGET_COLLECT_ALGO => self.target_collect_algo = value,
            offset::TARGET_COLLECT_TYPE => self.target_collect_type = value,
            offset::TARGET_COLLECT_RANGE => self.target_collect_range = value,
            offset::TARGET_COLLECT_AZI => self.target_collect_azi = value,
            offset::TARGET_COLLECT_ELEV => self.target_collect_elev = value,
            _ => return false,
        }
        true
    }
}
