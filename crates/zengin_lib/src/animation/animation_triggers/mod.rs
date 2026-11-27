//! Animation triggers read from the human model script, plus preloading of
//! the human animation assets.
//!
//! Compiled `.MAN` animations carry no events — the events (sound effects,
//! item place/remove tags, ...) live in the compiled model script
//! (`HUMANS.MDS` in the anims archive). [`AnimationTriggers`] exposes them
//! keyed by animation name so the playback can emit `AnimationTrigger` and
//! `AnimationSound` messages when an animation crosses a trigger or sound frame.

use std::path::Path;

use bevy::prelude::*;

pub(crate) mod defs;
mod loading;
mod runtime;

use loading::load_human_animation_data;
pub use runtime::{AnimationTriggers, crossed_sounds, crossed_triggers, play_animation_sounds};

pub struct AnimationTriggersPlugin;

impl Plugin for AnimationTriggersPlugin {
    fn build(&self, app: &mut App) {
        // Present from the start so systems can require it; the startup loader
        // replaces it with the parsed model script data.
        app.init_resource::<AnimationTriggers>();
        app.add_systems(Startup, load_human_animation_data);
    }
}

/// Animation name from a zengin asset path:
/// `zengin://.../_COMPILED/HUMANS-S_RUN.MAN` -> `S_RUN`.
/// Schemes use underscores only, so the first `-` separates the scheme from
/// the animation name.
pub fn animation_name_from_path(path: &Path) -> Option<&str> {
    animation_ident_from_path(path).map(|(_scheme, animation)| animation)
}

/// Scheme and animation name from a zengin asset path:
/// `HUMANS_1HST1-S_1HATTACK.MAN` -> `("HUMANS_1HST1", "S_1HATTACK")`.
pub fn animation_ident_from_path(path: &Path) -> Option<(&str, &str)> {
    let file = path.file_name()?.to_str()?;
    let stem = file.strip_suffix(".MAN")?;
    stem.split_once('-')
}

#[cfg(test)]
mod tests {
    use super::defs::AttackTimeline;
    use super::*;

    fn timeline(hit_end: &[u32], windows: &[(u32, u32)]) -> AttackTimeline {
        AttackTimeline {
            hit_end: hit_end.to_vec(),
            windows: windows.to_vec(),
        }
    }

    #[test]
    fn untrained_combo_has_two_segments_and_one_window() {
        let timeline = timeline(&[21, 39], &[(12, 26)]);

        assert!(timeline.can_chain(0));
        assert!(!timeline.can_chain(1));
        assert_eq!(timeline.window(0), Some((12, 26)));
        assert_eq!(timeline.window(1), None);
    }

    #[test]
    fn skill_overlay_combos_have_four_segments() {
        let timeline = timeline(&[33, 68, 103, 119], &[(12, 36), (47, 71), (82, 106)]);

        assert!(timeline.can_chain(0));
        assert!(timeline.can_chain(1));
        assert!(timeline.can_chain(2));
        assert!(!timeline.can_chain(3));
    }

    #[test]
    fn extra_window_after_the_last_segment_is_ignored() {
        let timeline = timeline(
            &[28, 60, 92, 113],
            &[(10, 33), (42, 65), (78, 97), (110, 113)],
        );

        assert!(!timeline.can_chain(3));
        assert_eq!(timeline.window(3), Some((110, 113)));
    }

    #[test]
    fn animation_ident_splits_scheme_from_animation() {
        let path = Path::new("HUMANS_1HST1-S_1HATTACK.MAN");

        assert_eq!(
            animation_ident_from_path(path),
            Some(("HUMANS_1HST1", "S_1HATTACK"))
        );
        assert_eq!(animation_name_from_path(path), Some("S_1HATTACK"));
    }
}
