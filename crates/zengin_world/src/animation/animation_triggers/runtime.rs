use std::collections::HashMap;

use bevy::prelude::*;

use super::defs::{AnimationItemEventDef, AnimationSoundDef, AnimationTriggerDef, AttackTimeline};
use super::loading::{HUMANS_SCHEME, SchemeTriggers};
use crate::PlayerCharacter;
use crate::animation::components::AnimationSound;
use crate::audio::{PlaySound, SoundDefinitions};
use dev_util::perf_debug;

/// Animation triggers and sound effects by animation name (uppercased, e.g.
/// `S_BOWSHOOT`). Scheme specific entries take precedence over the `HUMANS`
/// fallback, the weapon overlays redefine the same animation names.
#[derive(Resource, Default)]
pub struct AnimationTriggers {
    pub(super) animations: HashMap<String, Vec<AnimationTriggerDef>>,
    pub(super) scheme_animations: HashMap<String, HashMap<String, Vec<AnimationTriggerDef>>>,
    pub(super) sounds: HashMap<String, Vec<AnimationSoundDef>>,
    pub(super) scheme_sounds: HashMap<String, HashMap<String, Vec<AnimationSoundDef>>>,
    pub(super) ground_sounds: HashMap<String, Vec<AnimationSoundDef>>,
    pub(super) scheme_ground_sounds: HashMap<String, HashMap<String, Vec<AnimationSoundDef>>>,
    pub(super) items: HashMap<String, Vec<AnimationItemEventDef>>,
    pub(super) timelines: HashMap<String, HashMap<String, AttackTimeline>>,
}

impl AnimationTriggers {
    /// Trigger names are the uppercase archive names (`HUMANS_1HST1-S_1HATTACK`
    /// splits into `HUMANS_1HST1` and `S_1HATTACK`).
    pub fn triggers(&self, scheme: &str, animation: &str) -> &[AnimationTriggerDef] {
        self.scheme_animations
            .get(scheme)
            .and_then(|animations| animations.get(animation))
            .or_else(|| self.animations.get(animation))
            .map_or(&[], |triggers| triggers)
    }

    pub fn sounds(&self, scheme: &str, animation: &str) -> &[AnimationSoundDef] {
        self.scheme_sounds
            .get(scheme)
            .and_then(|animations| animations.get(animation))
            .or_else(|| self.sounds.get(animation))
            .map_or(&[], |sounds| sounds)
    }

    /// Footstep events of an animation, with the `HUMANS` fallback.
    pub fn ground_sounds(&self, scheme: &str, animation: &str) -> &[AnimationSoundDef] {
        self.scheme_ground_sounds
            .get(scheme)
            .and_then(|animations| animations.get(animation))
            .or_else(|| self.ground_sounds.get(animation))
            .map_or(&[], |sounds| sounds)
    }

    /// Combo timing of an attack animation, with the `HUMANS` fallback.
    pub fn timeline(&self, scheme: &str, animation: &str) -> Option<&AttackTimeline> {
        self.timelines
            .get(scheme)
            .and_then(|animations| animations.get(animation))
            .or_else(|| self.timelines.get(HUMANS_SCHEME)?.get(animation))
    }

    /// Whether the attack animation still has an impact frame ahead of
    /// `progress`; this is the enemy's wind-up window.
    pub fn is_prehit(&self, scheme: &str, animation: &str, progress: f32) -> bool {
        self.triggers(scheme, animation).iter().any(|trigger| {
            trigger.name.starts_with("OPTIMAL_FRAME") && trigger.frame as f32 > progress
        })
    }

    /// Item slot events (`ITEM_CREATE`, `ITEM_INSERT`, ...) of an animation.
    pub fn item_events(&self, animation: &str) -> &[AnimationItemEventDef] {
        self.items
            .get(&animation.to_uppercase())
            .map_or(&[], |events| events)
    }

    pub(super) fn merge_scheme(&mut self, scheme: &str, data: SchemeTriggers) {
        let scheme_animations = self
            .scheme_animations
            .entry(scheme.to_string())
            .or_default();
        for (animation, triggers) in data.animations {
            if scheme == HUMANS_SCHEME {
                self.animations.insert(animation.clone(), triggers.clone());
            }
            scheme_animations.insert(animation, triggers);
        }
        let scheme_sounds = self.scheme_sounds.entry(scheme.to_string()).or_default();
        for (animation, sounds) in data.sounds {
            if scheme == HUMANS_SCHEME {
                self.sounds.insert(animation.clone(), sounds.clone());
            }
            scheme_sounds.insert(animation, sounds);
        }
        let scheme_ground_sounds = self
            .scheme_ground_sounds
            .entry(scheme.to_string())
            .or_default();
        for (animation, sounds) in data.ground_sounds {
            if scheme == HUMANS_SCHEME {
                self.ground_sounds.insert(animation.clone(), sounds.clone());
            }
            scheme_ground_sounds.insert(animation, sounds);
        }
        if scheme == HUMANS_SCHEME {
            self.items = data.items;
        }
        let scheme_timelines = self.timelines.entry(scheme.to_string()).or_default();
        for (animation, timeline) in data.timelines {
            scheme_timelines.insert(animation, timeline);
        }
    }

    /// Merges only the sound effects of `scheme`. Creature model scripts carry
    /// their own sounds but keep the `HUMANS` triggers and attack timelines.
    pub(super) fn merge_scheme_sounds(&mut self, scheme: &str, data: SchemeTriggers) {
        let scheme_sounds = self.scheme_sounds.entry(scheme.to_string()).or_default();
        for (animation, sounds) in data.sounds {
            scheme_sounds.insert(animation, sounds);
        }
        let scheme_ground_sounds = self
            .scheme_ground_sounds
            .entry(scheme.to_string())
            .or_default();
        for (animation, sounds) in data.ground_sounds {
            scheme_ground_sounds.insert(animation, sounds);
        }
    }
}

/// Triggers whose frame the animation crossed between `old_progress` and
/// `new_progress` (in frames). Frames are half-open intervals `[old, new)`, so
/// a trigger at frame `0` fires when the animation starts. A step that wrapped
/// around the loop covers everything from `old_progress` around to
/// `new_progress`, so a trigger may lie in either part.
pub fn crossed_triggers(
    triggers: &[AnimationTriggerDef],
    old_progress: f32,
    new_progress: f32,
    crossed: bool,
) -> impl Iterator<Item = &AnimationTriggerDef> + '_ {
    triggers.iter().filter(move |trigger| {
        let target = trigger.frame as f32;
        if crossed {
            target >= old_progress || target < new_progress
        } else {
            target >= old_progress && target < new_progress
        }
    })
}

/// Sound effects whose frame the animation crossed between `old_progress` and
/// `new_progress`, with the same frame intervals as [`crossed_triggers`].
pub fn crossed_sounds(
    sounds: &[AnimationSoundDef],
    old_progress: f32,
    new_progress: f32,
    crossed: bool,
) -> impl Iterator<Item = &AnimationSoundDef> + '_ {
    sounds.iter().filter(move |sound| {
        let target = sound.frame as f32;
        if crossed {
            target >= old_progress || target < new_progress
        } else {
            target >= old_progress && target < new_progress
        }
    })
}

/// New sounds spawned in a single frame, keeps dense scenes from stacking
/// voices.
const MAX_SOUNDS_PER_FRAME: usize = 40;
/// Fallback audible range when the model script leaves it unset, in world
/// units (the engine default is 3500 game units = 35 m).
const DEFAULT_SOUND_RANGE: f32 = 35.0;

#[allow(clippy::cognitive_complexity)]
pub fn play_animation_sounds(
    mut sounds: MessageReader<AnimationSound>,
    player: Option<Single<&GlobalTransform, With<PlayerCharacter>>>,
    definitions: Option<Res<SoundDefinitions>>,
    mut play_sound: MessageWriter<PlaySound>,
) {
    let _perf = perf_debug!();
    let (Some(player), Some(definitions)) = (player, definitions) else {
        return;
    };
    let player_position = player.translation();
    let mut sounds_played = 0;
    for sound in sounds.read() {
        if sounds_played >= MAX_SOUNDS_PER_FRAME {
            warn!(
                "Too many sounds per frame, skip sound({})",
                sound.sound_name
            );
            continue;
        }
        let range = if sound.range > 0.0 {
            sound.range
        } else {
            DEFAULT_SOUND_RANGE
        };
        if sound.position.distance(player_position) > range {
            continue;
        }
        let Some(file) = definitions.file(&sound.sound_name) else {
            warn!(
                "Missing sound definition({}) for {:?}",
                sound.sound_name, sound.who
            );
            continue;
        };
        play_sound.write(PlaySound {
            asset_path: format!("zengin://{file}"),
            position: Some(sound.position),
        });
        debug!(
            "AnimationSound play: sound={}, file={file}, entity={:?}, distance={:.0}, range={range:.0}",
            sound.sound_name,
            sound.who,
            sound.position.distance(player_position)
        );
        sounds_played += 1;
    }
}
