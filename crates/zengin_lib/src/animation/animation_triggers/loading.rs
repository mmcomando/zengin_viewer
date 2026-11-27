use std::collections::HashMap;

use bevy::prelude::*;
use zen_kit_rs::model_scripts::ModelScript;
use zen_kit_rs::stream::Read;

use super::defs::{AnimationItemEventDef, AnimationSoundDef, AnimationTriggerDef, AttackTimeline};
use super::runtime::AnimationTriggers;
use crate::{ZenginVfs, get_zengin_asset_bytes, to_world_units};
use dev_util::perf_debug;

/// Compiled model script of the human visual scheme. In Gothic 2 compiled
/// `.MDS` scripts are stored with the `.MSB` extension.
const HUMANS_MODEL_SCRIPT: &str = "_WORK/DATA/ANIMS/_COMPILED/HUMANS.MSB";

/// Scheme of [`HUMANS_MODEL_SCRIPT`], used for the bare name fallback.
pub(super) const HUMANS_SCHEME: &str = "HUMANS";

/// Weapon talent overlays carrying their own attack combo timings.
const SKILL_MODEL_SCRIPTS: &[(&str, &str)] = &[
    (
        "HUMANS_1HST1",
        "_WORK/DATA/ANIMS/_COMPILED/HUMANS_1HST1.MSB",
    ),
    (
        "HUMANS_1HST2",
        "_WORK/DATA/ANIMS/_COMPILED/HUMANS_1HST2.MSB",
    ),
    (
        "HUMANS_2HST1",
        "_WORK/DATA/ANIMS/_COMPILED/HUMANS_2HST1.MSB",
    ),
    (
        "HUMANS_2HST2",
        "_WORK/DATA/ANIMS/_COMPILED/HUMANS_2HST2.MSB",
    ),
];

/// Loads the model script triggers. Best effort: without the script no
/// triggers are registered.
#[allow(clippy::cognitive_complexity)]
pub(super) fn load_human_animation_data(mut commands: Commands, vfs: Res<ZenginVfs>) {
    let _perf = perf_debug!();
    let (triggers, source) = load_triggers_or_fallback(&vfs);

    let animations: usize = triggers.scheme_animations.values().map(HashMap::len).sum();
    let trigger_count: usize = triggers
        .scheme_animations
        .values()
        .flat_map(|animations| animations.values())
        .map(Vec::len)
        .sum();
    let sound_count: usize = triggers
        .scheme_sounds
        .values()
        .flat_map(|animations| animations.values())
        .map(Vec::len)
        .sum();
    info!(
        "Loaded animation triggers({animations}, {trigger_count}) and sounds({sound_count}) from {source}"
    );
    for (scheme, animations) in &triggers.scheme_animations {
        for (animation, animation_triggers) in animations {
            if animation_triggers.is_empty() {
                continue;
            }
            debug!("Triggers({scheme}-{animation}): {animation_triggers:?}");
        }
    }
    for (scheme, sounds) in &triggers.scheme_sounds {
        for (animation, animation_sounds) in sounds {
            if animation_sounds.is_empty() {
                continue;
            }
            debug!("Sounds({scheme}-{animation}): {animation_sounds:?}");
        }
    }

    commands.insert_resource(triggers);
}

/// Loads the model script triggers, falling back to an empty set when the
/// script is missing or unparsable.
fn load_triggers_or_fallback(vfs: &ZenginVfs) -> (AnimationTriggers, &'static str) {
    let mut triggers = AnimationTriggers::default();
    let mut loaded = false;
    let vfs = vfs.0.lock().unwrap();
    for (scheme, path) in std::iter::once((HUMANS_SCHEME, HUMANS_MODEL_SCRIPT))
        .chain(SKILL_MODEL_SCRIPTS.iter().copied())
    {
        let Some(bytes) = get_zengin_asset_bytes(&vfs, path) else {
            warn!(
                "Model script({path}) not found in the anims archive, its triggers are not loaded"
            );
            continue;
        };
        let Some(scheme_triggers) = load_script_triggers(&bytes) else {
            warn!("Model script({path}) failed to parse, its triggers are not loaded");
            continue;
        };
        triggers.merge_scheme(scheme, scheme_triggers);
        loaded = true;
    }
    if !loaded {
        return (AnimationTriggers::default(), "script missing");
    }
    (triggers, "model scripts")
}

/// Per-animation data of one compiled model script.
#[derive(Default)]
pub(super) struct SchemeTriggers {
    pub(super) animations: HashMap<String, Vec<AnimationTriggerDef>>,
    pub(super) sounds: HashMap<String, Vec<AnimationSoundDef>>,
    pub(super) items: HashMap<String, Vec<AnimationItemEventDef>>,
    pub(super) timelines: HashMap<String, AttackTimeline>,
}

/// Parses the compiled model script into per-animation triggers, sound effects
/// and attack combo timings. Event tags combine the event type and item (e.g.
/// `ITEM_INSERT_ITRW_ARROW`), sound effects use the sound definition name.
/// Frame lists expand to one trigger per frame.
fn load_script_triggers(bytes: &[u8]) -> Option<SchemeTriggers> {
    let read = Read::from_slice(bytes)?;
    let script = ModelScript::load(&read)?;
    let mut data = SchemeTriggers::default();

    for animation in script.animations() {
        let mut triggers = Vec::new();
        let mut animation_sounds = Vec::new();
        let mut animation_items = Vec::new();
        let mut hit_end = Vec::new();
        let mut window_frames = Vec::new();
        // Model script sound frames are absolute animation frames, while the
        // playback progress runs from 0 within the played animation.
        let first_frame = animation.first_frame();

        for effect in animation.sound_effects() {
            if effect.frame() < 0 {
                continue;
            }
            animation_sounds.push(AnimationSoundDef {
                frame: (effect.frame() - first_frame).max(0) as u32,
                name: effect.name(),
                range: to_world_units(effect.range()),
            });
        }

        for tag in animation.event_tags() {
            let kind = format!("{:?}", tag.event_type());
            let item = tag.item();
            let slot = tag.slot();
            if slot.is_empty() {
                if kind.starts_with("ITEM_") {
                    debug!(
                        "Animation({}) item event({kind}, item={item}) has no slot, skipped",
                        animation.name()
                    );
                }
            } else {
                let frame = (tag.frame() - first_frame).max(0) as u32;
                animation_items.push(AnimationItemEventDef {
                    frame,
                    kind: kind.clone(),
                    item,
                    slot,
                });
            }
            // Tags with a frame list carry frames relative to the animation
            // start; the single frame form uses absolute model script frames.
            let frames = tag.frames();
            let positive_frames = || frames.iter().copied().filter(|frame| *frame >= 0);
            if kind == "HIT_END" {
                hit_end.extend(positive_frames().map(|frame| frame as u32));
            } else if kind == "COMBO_WINDOW" {
                window_frames.extend(positive_frames().map(|frame| frame as u32));
            }
            let name = format!("{kind}_{}", tag.item());
            if frames.is_empty() {
                triggers.push(AnimationTriggerDef {
                    frame: (tag.frame() - first_frame).max(0) as u32,
                    name,
                });
                continue;
            }
            for frame in positive_frames() {
                triggers.push(AnimationTriggerDef {
                    frame: frame as u32,
                    name: name.clone(),
                });
            }
        }

        triggers.sort_by_key(|trigger| trigger.frame);
        animation_sounds.sort_by_key(|sound| sound.frame);
        animation_items.sort_by_key(|event| event.frame);
        let name = animation.name().to_uppercase();
        if !hit_end.is_empty() {
            data.timelines.insert(
                name.clone(),
                AttackTimeline {
                    hit_end,
                    windows: window_frames
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pair| (pair[0], pair[1]))
                        .collect(),
                },
            );
        }
        data.animations.insert(name.clone(), triggers);
        data.sounds.insert(name.clone(), animation_sounds);
        data.items.insert(name, animation_items);
    }

    Some(data)
}
