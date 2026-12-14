//! Overlay animation scheme state of npcs.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;

use crate::WeaponClass;
use crate::ZenginVfs;
use crate::loaders::asset_paths::{animation_aliases, animation_file_names};

use dev_util::perf_debug;

/// Overlay animation scheme currently applied to an npc (`Mdl_ApplyOverlayMds`).
#[derive(Component, Default)]
pub struct NpcOverlay(pub Option<String>);

/// Overlay animation scheme selected by the npc's melee talent skill.
#[derive(Component, Default, Debug, Clone, PartialEq, Eq)]
pub struct NpcTalentOverlay {
    /// Scheme of the 1H skill (`HUMANS_1HST1`/`HUMANS_1HST2`).
    pub one_hand: Option<String>,
    /// Scheme of the 2H skill (`HUMANS_2HST1`/`HUMANS_2HST2`).
    pub two_hand: Option<String>,
}

impl NpcTalentOverlay {
    /// Overlay scheme for a melee weapon class.
    pub fn for_class(&self, class: Option<WeaponClass>) -> Option<&str> {
        match class {
            Some(WeaponClass::TwoHanded) => self.two_hand.as_deref(),
            _ => self.one_hand.as_deref(),
        }
    }
}

/// File names in the compiled anim archive, used to resolve overlay animations.
#[derive(Resource, Default)]
pub struct AnimationFiles(pub HashSet<String>);

/// Model script animation aliases per scheme, `None` for animations that only
/// exist as an alias (e.g. `SNAPPER-R_ROAM1` is `SNAPPER-R_HAPPY`).
#[derive(Resource, Default)]
pub struct AnimationAliases(pub HashMap<String, HashMap<String, String>>);

/// Strips a model file extension and uppercases: `Humans_Relaxed.mds` ->
/// `HUMANS_RELAXED`.
pub fn overlay_scheme(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    stem.to_uppercase()
}

/// Scheme of the 1H fighting style taught at `skill` level (`HUMANS_1HST1` for
/// the first level, `HUMANS_1HST2` for the master level).
pub fn one_hand_talent_overlay(skill: i32) -> Option<String> {
    match skill {
        0 => None,
        1 => Some("HUMANS_1HST1".to_string()),
        _ => Some("HUMANS_1HST2".to_string()),
    }
}

/// Scheme of the 2H fighting style taught at `skill` level (`HUMANS_2HST1` for
/// the first level, `HUMANS_2HST2` for the master level).
pub fn two_hand_talent_overlay(skill: i32) -> Option<String> {
    match skill {
        0 => None,
        1 => Some("HUMANS_2HST1".to_string()),
        _ => Some("HUMANS_2HST2".to_string()),
    }
}

/// Talent overlays of an npc's current 1H and 2H skills.
pub fn talent_overlay(one_hand: i32, two_hand: i32) -> NpcTalentOverlay {
    NpcTalentOverlay {
        one_hand: one_hand_talent_overlay(one_hand),
        two_hand: two_hand_talent_overlay(two_hand),
    }
}

/// Fills the anim archive inventory from the vfs once. It does not depend on a
/// loaded world, so scenarios that spawn npcs without one still resolve their
/// scripted animations.
pub(crate) fn load_animation_files(
    vfs: Res<ZenginVfs>,
    mut files: ResMut<AnimationFiles>,
    mut aliases: ResMut<AnimationAliases>,
) {
    let _perf = perf_debug!();
    files.0 = animation_file_names(&vfs);
    aliases.0 = animation_aliases(&vfs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_hand_talent_selects_the_skill_overlay() {
        assert_eq!(one_hand_talent_overlay(0), None);
        assert_eq!(one_hand_talent_overlay(1), Some("HUMANS_1HST1".to_string()));
        assert_eq!(one_hand_talent_overlay(2), Some("HUMANS_1HST2".to_string()));
        assert_eq!(one_hand_talent_overlay(9), Some("HUMANS_1HST2".to_string()));
    }

    #[test]
    fn two_hand_talent_selects_the_skill_overlay() {
        assert_eq!(two_hand_talent_overlay(0), None);
        assert_eq!(two_hand_talent_overlay(1), Some("HUMANS_2HST1".to_string()));
        assert_eq!(two_hand_talent_overlay(2), Some("HUMANS_2HST2".to_string()));
        assert_eq!(two_hand_talent_overlay(9), Some("HUMANS_2HST2".to_string()));
    }

    #[test]
    fn overlay_selection_follows_the_melee_class() {
        let overlay = NpcTalentOverlay {
            one_hand: Some("HUMANS_1HST1".to_string()),
            two_hand: Some("HUMANS_2HST1".to_string()),
        };
        assert_eq!(
            overlay.for_class(Some(WeaponClass::OneHanded)),
            Some("HUMANS_1HST1")
        );
        assert_eq!(
            overlay.for_class(Some(WeaponClass::TwoHanded)),
            Some("HUMANS_2HST1")
        );
        assert_eq!(overlay.for_class(None), Some("HUMANS_1HST1"));
    }
}
