//! Semantic model of the G2 `C_GILVALUES` guild movement and fight values.

use super::access::ScriptVmAccess;
use super::ids::StringId;
use super::registry::FieldSlot;

/// `C_GILVALUES` array size in G2.
pub const GIL_MAX: usize = 66;

/// `C_GILVALUES` members modeled by the host.
#[derive(Debug, Clone)]
pub struct GilValues {
    /// `C_GILVALUES.water_depth_knee`.
    pub water_depth_knee: [i32; GIL_MAX],
    /// `C_GILVALUES.water_depth_chest`.
    pub water_depth_chest: [i32; GIL_MAX],
    /// `C_GILVALUES.jumpup_height`.
    pub jumpup_height: [i32; GIL_MAX],
    /// `C_GILVALUES.swim_time`.
    pub swim_time: [i32; GIL_MAX],
    /// `C_GILVALUES.dive_time`.
    pub dive_time: [i32; GIL_MAX],
    /// `C_GILVALUES.step_height`.
    pub step_height: [i32; GIL_MAX],
    /// `C_GILVALUES.jumplow_height`.
    pub jumplow_height: [i32; GIL_MAX],
    /// `C_GILVALUES.jumpmid_height`.
    pub jumpmid_height: [i32; GIL_MAX],
    /// `C_GILVALUES.slide_angle`.
    pub slide_angle: [i32; GIL_MAX],
    /// `C_GILVALUES.disable_autoroll`.
    pub disable_autoroll: [i32; GIL_MAX],
    /// `C_GILVALUES.surface_align`.
    pub surface_align: [i32; GIL_MAX],
    /// `C_GILVALUES.climb_heading_angle`.
    pub climb_heading_angle: [i32; GIL_MAX],
    /// `C_GILVALUES.climb_horiz_angle`.
    pub climb_horiz_angle: [i32; GIL_MAX],
    /// `C_GILVALUES.climb_ground_angle`.
    pub climb_ground_angle: [i32; GIL_MAX],
    /// `C_GILVALUES.fight_range_base`.
    pub fight_range_base: [i32; GIL_MAX],
    /// `C_GILVALUES.fight_range_fist`.
    pub fight_range_fist: [i32; GIL_MAX],
    /// `C_GILVALUES.fight_range_g`.
    pub fight_range_g: [i32; GIL_MAX],
    /// `C_GILVALUES.falldown_height`.
    pub falldown_height: [i32; GIL_MAX],
    /// `C_GILVALUES.falldown_damage`.
    pub falldown_damage: [i32; GIL_MAX],
    /// `C_GILVALUES.blood_disabled`.
    pub blood_disabled: [i32; GIL_MAX],
    /// `C_GILVALUES.blood_max_distance`.
    pub blood_max_distance: [i32; GIL_MAX],
    /// `C_GILVALUES.blood_amount`.
    pub blood_amount: [i32; GIL_MAX],
    /// `C_GILVALUES.blood_flow`.
    pub blood_flow: [i32; GIL_MAX],
    /// `C_GILVALUES.blood_emitter`, `None` when unset.
    pub blood_emitter: [Option<StringId>; GIL_MAX],
    /// `C_GILVALUES.blood_texture`, `None` when unset.
    pub blood_texture: [Option<StringId>; GIL_MAX],
    /// `C_GILVALUES.turn_speed`.
    pub turn_speed: [i32; GIL_MAX],
}

impl Default for GilValues {
    fn default() -> Self {
        Self {
            water_depth_knee: [0; GIL_MAX],
            water_depth_chest: [0; GIL_MAX],
            jumpup_height: [0; GIL_MAX],
            swim_time: [0; GIL_MAX],
            dive_time: [0; GIL_MAX],
            step_height: [0; GIL_MAX],
            jumplow_height: [0; GIL_MAX],
            jumpmid_height: [0; GIL_MAX],
            slide_angle: [0; GIL_MAX],
            disable_autoroll: [0; GIL_MAX],
            surface_align: [0; GIL_MAX],
            climb_heading_angle: [0; GIL_MAX],
            climb_horiz_angle: [0; GIL_MAX],
            climb_ground_angle: [0; GIL_MAX],
            fight_range_base: [0; GIL_MAX],
            fight_range_fist: [0; GIL_MAX],
            fight_range_g: [0; GIL_MAX],
            falldown_height: [0; GIL_MAX],
            falldown_damage: [0; GIL_MAX],
            blood_disabled: [0; GIL_MAX],
            blood_max_distance: [0; GIL_MAX],
            blood_amount: [0; GIL_MAX],
            blood_flow: [0; GIL_MAX],
            blood_emitter: [None; GIL_MAX],
            blood_texture: [None; GIL_MAX],
            turn_speed: [0; GIL_MAX],
        }
    }
}

mod offset {
    pub const WATER_DEPTH_KNEE: u32 = 0;
    pub const WATER_DEPTH_CHEST: u32 = 264;
    pub const JUMPUP_HEIGHT: u32 = 528;
    pub const SWIM_TIME: u32 = 792;
    pub const DIVE_TIME: u32 = 1056;
    pub const STEP_HEIGHT: u32 = 1320;
    pub const JUMPLOW_HEIGHT: u32 = 1584;
    pub const JUMPMID_HEIGHT: u32 = 1848;
    pub const SLIDE_ANGLE: u32 = 2112;
    pub const DISABLE_AUTOROLL: u32 = 2640;
    pub const SURFACE_ALIGN: u32 = 2904;
    pub const CLIMB_HEADING_ANGLE: u32 = 3168;
    pub const CLIMB_HORIZ_ANGLE: u32 = 3432;
    pub const CLIMB_GROUND_ANGLE: u32 = 3696;
    pub const FIGHT_RANGE_BASE: u32 = 3960;
    pub const FIGHT_RANGE_FIST: u32 = 4224;
    pub const FIGHT_RANGE_G: u32 = 4488;
    pub const FALLDOWN_HEIGHT: u32 = 5808;
    pub const FALLDOWN_DAMAGE: u32 = 6072;
    pub const BLOOD_DISABLED: u32 = 6336;
    pub const BLOOD_MAX_DISTANCE: u32 = 6600;
    pub const BLOOD_AMOUNT: u32 = 6864;
    pub const BLOOD_FLOW: u32 = 7128;
    pub const BLOOD_EMITTER: u32 = 7392;
    pub const BLOOD_TEXTURE: u32 = 8712;
    pub const TURN_SPEED: u32 = 10032;
}

pub(crate) const FIELD_SLOTS: &[FieldSlot] = &[
    FieldSlot {
        member: "water_depth_knee",
        element: 0,
        offset: offset::WATER_DEPTH_KNEE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "water_depth_chest",
        element: 0,
        offset: offset::WATER_DEPTH_CHEST,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "jumpup_height",
        element: 0,
        offset: offset::JUMPUP_HEIGHT,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "swim_time",
        element: 0,
        offset: offset::SWIM_TIME,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "dive_time",
        element: 0,
        offset: offset::DIVE_TIME,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "step_height",
        element: 0,
        offset: offset::STEP_HEIGHT,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "jumplow_height",
        element: 0,
        offset: offset::JUMPLOW_HEIGHT,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "jumpmid_height",
        element: 0,
        offset: offset::JUMPMID_HEIGHT,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "slide_angle",
        element: 0,
        offset: offset::SLIDE_ANGLE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "disable_autoroll",
        element: 0,
        offset: offset::DISABLE_AUTOROLL,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "surface_align",
        element: 0,
        offset: offset::SURFACE_ALIGN,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "climb_heading_angle",
        element: 0,
        offset: offset::CLIMB_HEADING_ANGLE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "climb_horiz_angle",
        element: 0,
        offset: offset::CLIMB_HORIZ_ANGLE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "climb_ground_angle",
        element: 0,
        offset: offset::CLIMB_GROUND_ANGLE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "fight_range_base",
        element: 0,
        offset: offset::FIGHT_RANGE_BASE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "fight_range_fist",
        element: 0,
        offset: offset::FIGHT_RANGE_FIST,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "fight_range_g",
        element: 0,
        offset: offset::FIGHT_RANGE_G,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "falldown_height",
        element: 0,
        offset: offset::FALLDOWN_HEIGHT,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "falldown_damage",
        element: 0,
        offset: offset::FALLDOWN_DAMAGE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "blood_disabled",
        element: 0,
        offset: offset::BLOOD_DISABLED,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "blood_max_distance",
        element: 0,
        offset: offset::BLOOD_MAX_DISTANCE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "blood_amount",
        element: 0,
        offset: offset::BLOOD_AMOUNT,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "blood_flow",
        element: 0,
        offset: offset::BLOOD_FLOW,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "blood_emitter",
        element: 0,
        offset: offset::BLOOD_EMITTER,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "blood_texture",
        element: 0,
        offset: offset::BLOOD_TEXTURE,
        count: GIL_MAX as u32,
    },
    FieldSlot {
        member: "turn_speed",
        element: 0,
        offset: offset::TURN_SPEED,
        count: GIL_MAX as u32,
    },
];

impl ScriptVmAccess for GilValues {
    fn read(&self, offset: u32, element: u32) -> Option<i32> {
        let index = usize::try_from(element).ok()?;
        match offset {
            offset::WATER_DEPTH_KNEE => self.water_depth_knee.get(index).copied(),
            offset::WATER_DEPTH_CHEST => self.water_depth_chest.get(index).copied(),
            offset::JUMPUP_HEIGHT => self.jumpup_height.get(index).copied(),
            offset::SWIM_TIME => self.swim_time.get(index).copied(),
            offset::DIVE_TIME => self.dive_time.get(index).copied(),
            offset::STEP_HEIGHT => self.step_height.get(index).copied(),
            offset::JUMPLOW_HEIGHT => self.jumplow_height.get(index).copied(),
            offset::JUMPMID_HEIGHT => self.jumpmid_height.get(index).copied(),
            offset::SLIDE_ANGLE => self.slide_angle.get(index).copied(),
            offset::DISABLE_AUTOROLL => self.disable_autoroll.get(index).copied(),
            offset::SURFACE_ALIGN => self.surface_align.get(index).copied(),
            offset::CLIMB_HEADING_ANGLE => self.climb_heading_angle.get(index).copied(),
            offset::CLIMB_HORIZ_ANGLE => self.climb_horiz_angle.get(index).copied(),
            offset::CLIMB_GROUND_ANGLE => self.climb_ground_angle.get(index).copied(),
            offset::FIGHT_RANGE_BASE => self.fight_range_base.get(index).copied(),
            offset::FIGHT_RANGE_FIST => self.fight_range_fist.get(index).copied(),
            offset::FIGHT_RANGE_G => self.fight_range_g.get(index).copied(),
            offset::FALLDOWN_HEIGHT => self.falldown_height.get(index).copied(),
            offset::FALLDOWN_DAMAGE => self.falldown_damage.get(index).copied(),
            offset::BLOOD_DISABLED => self.blood_disabled.get(index).copied(),
            offset::BLOOD_MAX_DISTANCE => self.blood_max_distance.get(index).copied(),
            offset::BLOOD_AMOUNT => self.blood_amount.get(index).copied(),
            offset::BLOOD_FLOW => self.blood_flow.get(index).copied(),
            offset::BLOOD_EMITTER => self
                .blood_emitter
                .get(index)
                .map(|id| id.map_or(0, StringId::value)),
            offset::BLOOD_TEXTURE => self
                .blood_texture
                .get(index)
                .map(|id| id.map_or(0, StringId::value)),
            offset::TURN_SPEED => self.turn_speed.get(index).copied(),
            _ => None,
        }
    }

    fn write(&mut self, offset: u32, element: u32, value: i32) -> bool {
        let Ok(index) = usize::try_from(element) else {
            return false;
        };
        let Some(slot) = (match offset {
            offset::WATER_DEPTH_KNEE => self.water_depth_knee.get_mut(index),
            offset::WATER_DEPTH_CHEST => self.water_depth_chest.get_mut(index),
            offset::JUMPUP_HEIGHT => self.jumpup_height.get_mut(index),
            offset::SWIM_TIME => self.swim_time.get_mut(index),
            offset::DIVE_TIME => self.dive_time.get_mut(index),
            offset::STEP_HEIGHT => self.step_height.get_mut(index),
            offset::JUMPLOW_HEIGHT => self.jumplow_height.get_mut(index),
            offset::JUMPMID_HEIGHT => self.jumpmid_height.get_mut(index),
            offset::SLIDE_ANGLE => self.slide_angle.get_mut(index),
            offset::DISABLE_AUTOROLL => self.disable_autoroll.get_mut(index),
            offset::SURFACE_ALIGN => self.surface_align.get_mut(index),
            offset::CLIMB_HEADING_ANGLE => self.climb_heading_angle.get_mut(index),
            offset::CLIMB_HORIZ_ANGLE => self.climb_horiz_angle.get_mut(index),
            offset::CLIMB_GROUND_ANGLE => self.climb_ground_angle.get_mut(index),
            offset::FIGHT_RANGE_BASE => self.fight_range_base.get_mut(index),
            offset::FIGHT_RANGE_FIST => self.fight_range_fist.get_mut(index),
            offset::FIGHT_RANGE_G => self.fight_range_g.get_mut(index),
            offset::FALLDOWN_HEIGHT => self.falldown_height.get_mut(index),
            offset::FALLDOWN_DAMAGE => self.falldown_damage.get_mut(index),
            offset::BLOOD_DISABLED => self.blood_disabled.get_mut(index),
            offset::BLOOD_MAX_DISTANCE => self.blood_max_distance.get_mut(index),
            offset::BLOOD_AMOUNT => self.blood_amount.get_mut(index),
            offset::BLOOD_FLOW => self.blood_flow.get_mut(index),
            offset::BLOOD_EMITTER => {
                let Some(slot) = self.blood_emitter.get_mut(index) else {
                    return false;
                };
                *slot = StringId::new(value);
                return true;
            }
            offset::BLOOD_TEXTURE => {
                let Some(slot) = self.blood_texture.get_mut(index) else {
                    return false;
                };
                *slot = StringId::new(value);
                return true;
            }
            offset::TURN_SPEED => self.turn_speed.get_mut(index),
            _ => return false,
        }) else {
            return false;
        };
        *slot = value;
        true
    }
}
