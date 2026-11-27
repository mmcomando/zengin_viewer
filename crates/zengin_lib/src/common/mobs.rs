use bevy::prelude::*;

/// Sight distance when the npc has no `senses_range`, in meters:
/// `PERC_DIST_ACTIVE_MAX` is 2000 Gothic units and the viewer uses 100 Gothic
/// units per meter.
pub const DEFAULT_SIGHT_RANGE_METERS: f32 = 20.0;

/// Radius within which an npc may pick or use a mob of a scheme, in world units
/// (meters). `OpenGothic` `availableMob` uses 1000 engine units.
pub const MOB_SEARCH_RADIUS: f32 = 10.0;

/// Distance within which an npc counts as using a mob or standing on a
/// freepoint, in world units (meters).
pub const MAX_AI_USE_DISTANCE: f32 = 1.5;

/// Radius within which an npc may pick a freepoint.
pub const FREEPOINT_SEARCH_RADIUS: f32 = 8.2;

/// Attachment point of an interactive mob (`ZS_POS*` node of its mesh).
#[allow(dead_code)] // consumed by the mob use action
#[derive(Debug, Default, Clone, Reflect)]
pub struct MobPosition {
    /// Node name, e.g. `ZS_POS0_FRONT`.
    pub name: String,
    /// Node transform in the mob model space.
    pub transform: Transform,
}

/// `AI_UseMob` scheme of a mob visual: the mesh stem up to the first `_` or
/// `.`, uppercased (`BENCH_NW_CITY_01.ASC` -> `BENCH`).
pub fn mob_scheme(visual_name: &str) -> String {
    visual_name
        .rsplit('/')
        .next()
        .unwrap_or(visual_name)
        .split(['_', '.'])
        .next()
        .unwrap_or_default()
        .to_uppercase()
}

/// Schemes of switch-like mobs: levers, buttons, wheels, doors. Using one
/// toggles its state and ends the player's use automatically.
pub fn is_switch_mob_scheme(scheme: &str) -> bool {
    ["DOOR", "LEVER", "TOUCHPLATE", "TURNSWITCH", "VWHEEL"]
        .iter()
        .any(|name| scheme.eq_ignore_ascii_case(name))
}

/// File stem of a mob visual, the `<STEM>` of its `<STEM>-S_S<n>.MAN`
/// animations (`BSFIRE_OC.MDM` -> `BSFIRE_OC`).
pub fn mob_visual_stem(visual_name: &str) -> String {
    let file = visual_name.rsplit('/').next().unwrap_or(visual_name);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mob_scheme_is_the_stem_before_the_first_underscore_or_dot() {
        assert_eq!(mob_scheme("BENCH_NW_CITY_01.ASC"), "BENCH");
        assert_eq!(mob_scheme("BSANVIL_OC.MDS"), "BSANVIL");
        assert_eq!(mob_scheme("BEDHIGH_PC.ASC"), "BEDHIGH");
        assert_eq!(mob_scheme("chair"), "CHAIR");
        assert_eq!(mob_scheme(""), "");
    }

    #[test]
    fn switch_mob_schemes_are_recognised_case_insensitively() {
        for scheme in ["DOOR", "lever", "ToUcHpLaTe", "turnsWITCH", "vwheel"] {
            assert!(is_switch_mob_scheme(scheme), "{scheme} is a switch");
        }
        for scheme in ["BENCH", "CHAIR", "BSANVIL", ""] {
            assert!(!is_switch_mob_scheme(scheme), "{scheme} is not a switch");
        }
    }
}
