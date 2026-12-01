use std::collections::{BTreeMap, HashSet};

use bevy::{
    math::Vec3,
    prelude::{Component, Message},
};
use serde::{Deserialize, Serialize};

use super::super::inventory::Inventory;
use super::super::string_value::StringCanon;
use super::super::symbol_id::{FunctionId, InstanceId, ItemObjectId, StringId};
use super::weapons::WeaponMode;
#[derive(Debug, Default, Clone, PartialEq, Component)]
pub struct RoutineEntry {
    pub start_h: u32,
    pub start_m: u32,
    pub stop_h: u32,
    pub stop_m: u32,
    /// Canonical (lowercased) waypoint name the entry points at
    pub way_point: StringCanon,
    /// Raw script string id of `way_point`, written to `C_Npc.wp` when the
    /// routine state starts (`0` when unset).
    pub way_point_id: i32,
    /// Symbol of the routine state function (`ZS_*`), `None` when the state
    /// has no function.
    pub state_fn: Option<FunctionId>,
}

impl RoutineEntry {
    /// Whether `minutes_of_day` is inside the entry's start-inclusive,
    /// stop-exclusive window. Entries wrapping midnight stay active past it.
    pub fn is_active_at(&self, minutes_of_day: u32) -> bool {
        let minutes = minutes_of_day % (24 * 60);
        let start = self.start_h * 60 + self.start_m;
        let stop = self.stop_h * 60 + self.stop_m;
        if stop <= start {
            minutes >= start || minutes < stop
        } else {
            minutes >= start && minutes < stop
        }
    }

    /// Minutes from `minutes_of_day` to the end of the entry's window, `0` when
    /// the entry is not active.
    pub fn minutes_until_stop(&self, minutes_of_day: u32) -> u32 {
        if !self.is_active_at(minutes_of_day) {
            return 0;
        }
        let minutes = minutes_of_day % (24 * 60);
        let stop = self.stop_h * 60 + self.stop_m;
        if stop > minutes {
            stop - minutes
        } else {
            (24 * 60 - minutes) + stop
        }
    }
}

/// Function ids of a `ZS_*` routine state. The state function itself is the
/// start hook, `_loop` and `_end` are resolved from its symbol name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoutineFunctions {
    pub start: FunctionId,
    pub loop_fn: Option<FunctionId>,
    pub end_fn: Option<FunctionId>,
}

/// Runtime state of an npc instance, grouped by domain.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcRuntime {
    pub visual: NpcVisualState,
    /// Rebuilt by instance initialization and the normal routine path, not
    /// persisted in a save.
    #[serde(skip)]
    pub routine: NpcRoutineState,
    pub equipment: NpcEquipmentState,
    pub dialog: NpcDialogState,
    /// Item instance counts.
    pub inventory: Inventory,
    pub talents: NpcTalents,
    pub social: NpcSocialState,
    pub live: NpcLiveState,
    #[serde(default)]
    pub perception: NpcPerceptionState,
}

/// Visual state set by the model functions and resolved at load time.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcVisualState {
    /// Set when `Mdl_SetVisualBody`/`Mdl_SetVisual` ran during instance init.
    /// Only these instances are treated as npcs.
    pub initialized: bool,
    /// Body model symbol set via `Mdl_SetVisualBody`.
    pub body_model_id: Option<StringId>,
    pub head_model_id: Option<StringId>,
    /// Hierarchy (visual `.mds` stem) set via `Mdl_SetVisual`.
    pub hierarchy_id: Option<StringId>,
    /// Texture variant index, `0` means default.
    pub body_texture_index: i32,
    /// Texture variant index, `0` means default.
    pub face_texture_index: i32,

    // -- visual body, resolved strings --
    pub body_model: String,
    pub body_texture: Option<String>,
    pub head_model: Option<String>,
    pub face_texture: Option<String>,
    pub hierarchy: Option<String>,

    /// Model scale set via `Mdl_SetModelScale`.
    pub model_scale: Option<Vec3>,

    /// Body fatness set via `Mdl_SetModelFatness`.
    pub model_fatness: Option<f32>,
}

/// Routine and AI-state data of an npc.
#[derive(Debug, Default, Clone)]
pub struct NpcRoutineState {
    /// Routine entries set via `TA_Min`.
    pub entries: Vec<RoutineEntry>,

    /// State time (seconds) set via `NPC_SetStateTime`.
    pub state_time: i32,
    /// Routine state function currently active (`Npc_IsInState`).
    pub current_state: Option<FunctionId>,
    /// Previously active routine state function (`Npc_WasInState`).
    pub previous_state: Option<FunctionId>,
}

/// Equipped items and weapon mode of an npc.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcEquipmentState {
    /// Melee weapon equipped (`EquipItem` with an `itmw_*` item).
    pub melee: Option<ItemObjectId>,
    /// Ranged weapon equipped (`EquipItem` with an `itrw_*` item).
    pub ranged: Option<ItemObjectId>,
    /// Armor equipped (`EquipItem` with an `itar_*` item).
    pub armor: Option<ItemObjectId>,
    /// Weapon mode (`Npc_SetToFightMode`/`SetToFistMode`/weapon AI).
    pub weapon_mode: Option<WeaponMode>,
    /// Last non-fist weapon mode drawn, `None` when no weapon was drawn yet.
    pub last_weapon: Option<WeaponMode>,
}

impl NpcEquipmentState {
    /// Sets the drawn weapon mode, remembering the last weapon that was drawn.
    pub fn set_weapon_mode(&mut self, mode: WeaponMode) {
        if mode != WeaponMode::Fists {
            self.last_weapon = Some(mode);
        }
        self.weapon_mode = Some(mode);
    }

    /// Unequips both weapon slots and sheathes to fists (`AI_UnEquipWeapons`
    /// semantics). The items stay in the inventory and armor is untouched.
    pub fn unequip_weapons(&mut self) {
        self.melee = None;
        self.ranged = None;
        self.set_weapon_mode(WeaponMode::Fists);
    }

    /// Weapon mode to draw next: the last drawn weapon when it is still
    /// equipped, otherwise the melee weapon, otherwise fists.
    pub fn last_used_weapon(&self) -> WeaponMode {
        match self.last_weapon {
            Some(WeaponMode::Ranged) if self.ranged.is_some() => WeaponMode::Ranged,
            _ if self.melee.is_some() => WeaponMode::Melee,
            _ => WeaponMode::Fists,
        }
    }
}

/// Dialog knowledge of an npc.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcDialogState {
    /// Root dialog options (`C_INFO`) of this npc, `None` until dialog
    /// information is loaded for it.
    pub roots: Option<Vec<DialogRoot>>,
    /// Info (`C_INFO`) instances known by this npc (`Npc_KnowsInfo`).
    pub known_infos: HashSet<InstanceId>,
}

/// Cached `Npc_CheckInfo` answers: whether the npc has any info of that
/// importance whose condition passes.
#[derive(Debug, Default, Clone, Copy)]
pub struct NpcCheckInfo {
    pub important: bool,
    pub normal: bool,
}

/// Attitude values of an npc.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcSocialState {
    /// Permanent attitude (`Npc_SetAttitude`).
    pub attitude: Option<i32>,
    /// Temporary attitude (`Npc_SetTempAttitude`).
    pub temp_attitude: Option<i32>,
    /// World time until which the npc refuses talk (`Npc_SetRefuseTalk`),
    /// seconds. Ephemeral, so not saved.
    #[serde(skip)]
    pub refuse_talk_until: Option<f64>,
}

/// Perception callbacks and cadence of an npc.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcPerceptionState {
    /// Script function registered for a `PERC_*` id via `Npc_PercEnable`.
    /// Rebuilt by every routine state start hook, so not saved.
    #[serde(skip)]
    pub callbacks: BTreeMap<i32, FunctionId>,
    /// Seconds between perception scans (`Npc_SetPercTime`), `None` for the
    /// engine default. Rebuilt by the state start hooks, so not saved.
    #[serde(skip)]
    pub interval: Option<f32>,
    /// Npcs this npc has an unobstructed sight line to within `senses_range`.
    /// `None` until the world side refreshes it; npcs far from the player never
    /// get a set, so their sight falls back to the distance check.
    #[serde(skip)]
    pub seen: Option<HashSet<InstanceId>>,
}

/// Live world facts shared with the ECS side.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcLiveState {
    /// World position, `None` when the npc has no entity (unknown or dead).
    pub position: Option<Vec3>,
    /// The npc died and its entity was despawned (`Npc_IsDead`).
    #[serde(default)]
    pub dead: bool,
    /// Npc currently looked at (`AI_LookAtNPC`/`AI_StopLookAt`).
    pub look_at: Option<InstanceId>,
    /// Npc the ai targets (`Npc_SetTarget`), the entity `AI_Attack` attacks.
    pub target: Option<InstanceId>,
    /// Last npc that damaged this one (engine `lastHit`), used as the killer of
    /// a script driven death.
    #[serde(skip)]
    pub last_hitter: Option<InstanceId>,
    /// Body state imposed by the mob being used (`Npc_GetBodyState`), `None`
    /// while the npc is not attached to one. Rebuilt from the interaction on
    /// load, so it is not saved.
    #[serde(skip)]
    pub body_state: Option<i32>,
    /// Walk mode set by `AI_SetWalkMode`: `0` run, `1` walk, `2` sneak.
    /// Rebuilt by the routine state start hooks, so a missing field defaults to
    /// running.
    #[serde(default)]
    pub walk_mode: i32,
    /// Horizontal facing direction, rebuilt from the entity transform every
    /// update, so not saved.
    #[serde(skip)]
    pub facing: Option<Vec3>,
}

impl NpcRuntime {
    /// Routine entry active at `minutes_of_day`, matching the engine semantics:
    /// entries start (inclusive) at their start time and stop (exclusive) at
    /// their stop time, entries wrapping over midnight stay active past it.
    pub fn get_routine_entry(&self, minutes_of_day: u32) -> Option<&RoutineEntry> {
        let first = self.routine.entries.first()?;
        for entry in &self.routine.entries {
            if entry.is_active_at(minutes_of_day) {
                return Some(entry);
            }
        }

        return Some(first);
    }
}

/// Runtime state of an item instance, keyed by instance id in
/// [`LoadedState::items_instances`].
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ItemRuntime {
    /// Instance (symbol) name.
    pub name: String,
    /// Localized `C_Item.name`, empty when the item has none.
    #[serde(default)]
    pub display_name: String,
    /// Visual set on the item instance.
    pub visual: String,
    /// Visual override (`visual_change`), takes precedence when set.
    pub visual_change: Option<String>,
}

impl ItemRuntime {
    /// Visual used for rendering, the override when set.
    pub fn chosen_visual(&self) -> &str {
        self.visual_change.as_deref().unwrap_or(&self.visual)
    }
}

#[derive(Debug, Clone, Message, Serialize, Deserialize)]
pub struct DialogRoot {
    /// Symbol of the `C_INFO` instance this root was loaded from
    pub info_instance_id: Option<InstanceId>,
    pub sequence_function_id: FunctionId,
    /// `None` when the root has no condition function
    pub condition_function_id: Option<FunctionId>,
    pub order: i32,
    pub description: String,
    pub important: bool,
    pub permanent: bool,
    /// Selecting this root starts a trade with the npc after its lines play.
    pub trade: bool,
}

/// A sub dialog choice registered by `Info_AddChoice` for a `C_INFO` instance.
#[derive(Debug, Clone)]
pub struct DialogChoice {
    /// Choice text shown in the menu.
    pub description: String,
    pub sequence_function_id: FunctionId,
}

/// Talent slots per npc, `TALENT_MAX_G2`.
pub const TALENTS_MAX: usize = 22;

/// Talent skill and value slots of one npc.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NpcTalents {
    skills: [i32; TALENTS_MAX],
    values: [i32; TALENTS_MAX],
}

impl NpcTalents {
    fn slot(talent: i32, slots: &[i32; TALENTS_MAX]) -> Option<i32> {
        usize::try_from(talent)
            .ok()
            .filter(|tt| *tt < TALENTS_MAX)
            .map(|tt| slots[tt])
    }

    fn slot_mut(talent: i32, slots: &mut [i32; TALENTS_MAX]) -> Option<&mut i32> {
        usize::try_from(talent)
            .ok()
            .filter(|tt| *tt < TALENTS_MAX)
            .map(|tt| &mut slots[tt])
    }

    pub fn skill(&self, talent: i32) -> i32 {
        Self::slot(talent, &self.skills).unwrap_or(0)
    }

    pub fn value(&self, talent: i32) -> i32 {
        Self::slot(talent, &self.values).unwrap_or(0)
    }

    pub fn set_skill(&mut self, talent: i32, level: i32) {
        if let Some(slot) = Self::slot_mut(talent, &mut self.skills) {
            *slot = level;
        }
    }

    pub fn set_value(&mut self, talent: i32, level: i32) {
        if let Some(slot) = Self::slot_mut(talent, &mut self.values) {
            *slot = level;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(start_h: u32, start_m: u32, stop_h: u32, stop_m: u32) -> RoutineEntry {
        RoutineEntry {
            start_h,
            start_m,
            stop_h,
            stop_m,
            ..Default::default()
        }
    }

    #[test]
    fn routine_entry_window_is_start_inclusive_stop_exclusive() {
        let entry = entry(5, 0, 10, 0);

        assert!(!entry.is_active_at(4 * 60 + 59));
        assert!(entry.is_active_at(5 * 60));
        assert!(entry.is_active_at(9 * 60 + 59));
        assert!(!entry.is_active_at(10 * 60));
    }

    #[test]
    fn routine_entry_window_wraps_midnight() {
        let entry = entry(22, 0, 6, 0);

        assert!(!entry.is_active_at(21 * 60 + 59));
        assert!(entry.is_active_at(22 * 60));
        assert!(entry.is_active_at(5 * 60 + 59));
        assert!(!entry.is_active_at(6 * 60));
    }

    #[test]
    fn minutes_until_stop_counts_across_midnight() {
        let entry = entry(22, 0, 6, 0);

        assert_eq!(entry.minutes_until_stop(23 * 60), 7 * 60);
        assert_eq!(entry.minutes_until_stop(5 * 60), 60);
        assert_eq!(entry.minutes_until_stop(12 * 60), 0);
    }

    #[test]
    fn minutes_until_stop_uses_the_plain_window() {
        let entry = entry(8, 0, 12, 0);

        assert_eq!(entry.minutes_until_stop(8 * 60), 4 * 60);
        assert_eq!(entry.minutes_until_stop(11 * 60 + 30), 30);
        assert_eq!(entry.minutes_until_stop(13 * 60), 0);
    }

    #[test]
    fn unequip_weapons_clears_weapons_and_keeps_armor() {
        let mut equipment = NpcEquipmentState {
            melee: ItemObjectId::new(InstanceId::FIRST + 1),
            ranged: ItemObjectId::new(InstanceId::FIRST + 2),
            armor: ItemObjectId::new(InstanceId::FIRST + 3),
            weapon_mode: Some(WeaponMode::Ranged),
            ..Default::default()
        };

        equipment.unequip_weapons();

        assert_eq!(equipment.melee, None);
        assert_eq!(equipment.ranged, None);
        assert_eq!(equipment.armor, ItemObjectId::new(InstanceId::FIRST + 3));
        assert_eq!(equipment.weapon_mode, Some(WeaponMode::Fists));
    }
}
