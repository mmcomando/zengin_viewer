use std::collections::HashMap;

use bevy::prelude::*;
use zen_kit_rs::model_scripts::ModelScript;
use zen_kit_rs::stream::Read;

use super::defs::{AnimationItemEventDef, AnimationSoundDef, AnimationTriggerDef, AttackTimeline};
use super::runtime::AnimationTriggers;
use crate::{ZenginVfs, to_world_units};
use dev_util::perf_debug;

/// Compiled model scripts. In Gothic 2 compiled `.MDS` scripts are stored with
/// the `.MSB` extension.
const COMPILED_ANIMS_DIR: &str = "/_WORK/DATA/ANIMS/_COMPILED";

/// Scheme of the human model script, used for the bare name fallback.
pub(super) const HUMANS_SCHEME: &str = "HUMANS";

/// Human model script and its weapon talent overlays. Their triggers, item
/// events and attack combo timings drive human combat and equipment; the other
/// model scripts only contribute their sound effects.
const HUMAN_SCHEMES: &[&str] = &[
    "HUMANS",
    "HUMANS_1HST1",
    "HUMANS_1HST2",
    "HUMANS_2HST1",
    "HUMANS_2HST2",
];

/// Loads the model script data. Best effort: without any script nothing is
/// registered.
pub(super) fn load_animation_data(mut commands: Commands, vfs: Res<ZenginVfs>) {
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

    commands.insert_resource(triggers);
}

/// Loads the model scripts, falling back to an empty set when none is
/// available. Every scheme contributes its sound effects; only [`HUMAN_SCHEMES`]
/// additionally contribute triggers, item events and attack timelines.
fn load_triggers_or_fallback(vfs: &ZenginVfs) -> (AnimationTriggers, &'static str) {
    let mut triggers = AnimationTriggers::default();
    let mut loaded = false;
    let vfs = vfs.0.lock().unwrap();
    let Some(dir) = vfs.resolve_path(COMPILED_ANIMS_DIR) else {
        warn!(
            "Compiled anim archive directory({COMPILED_ANIMS_DIR}) not found, animation triggers and sounds are not loaded"
        );
        return (AnimationTriggers::default(), "script missing");
    };
    for node in dir.enumerate_children() {
        let name = node.name();
        let Some((stem, extension)) = name.rsplit_once('.') else {
            continue;
        };
        if !extension.eq_ignore_ascii_case("MSB") && !extension.eq_ignore_ascii_case("MDS") {
            continue;
        }
        let Some(read) = node.open() else {
            warn!("Model script({name}) could not be opened, its data is not loaded");
            continue;
        };
        let Some(scheme_triggers) = load_script_triggers(&read) else {
            warn!("Model script({name}) failed to parse, its data is not loaded");
            continue;
        };
        let scheme = stem.to_uppercase();
        if HUMAN_SCHEMES.contains(&scheme.as_str()) {
            triggers.merge_scheme(&scheme, scheme_triggers);
        } else {
            triggers.merge_scheme_sounds(&scheme, scheme_triggers);
        }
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
    pub(super) ground_sounds: HashMap<String, Vec<AnimationSoundDef>>,
    pub(super) items: HashMap<String, Vec<AnimationItemEventDef>>,
    pub(super) timelines: HashMap<String, AttackTimeline>,
}

/// Parses the compiled model script into per-animation triggers, sound effects
/// and attack combo timings. Event tags combine the event type and item (e.g.
/// `ITEM_INSERT_ITRW_ARROW`), sound effects use the sound definition name.
/// Frame lists expand to one trigger per frame.
fn load_script_triggers(read: &Read) -> Option<SchemeTriggers> {
    let script = ModelScript::load(read)?;
    let mut data = SchemeTriggers::default();

    for animation in script.animations() {
        let mut triggers = Vec::new();
        let mut animation_sounds = Vec::new();
        let mut animation_ground_sounds = Vec::new();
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

        for effect in animation.sound_effects_ground() {
            if effect.frame() < 0 || effect.name().is_empty() {
                continue;
            }
            animation_ground_sounds.push(AnimationSoundDef {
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
        animation_ground_sounds.sort_by_key(|sound| sound.frame);
        animation_items.sort_by_key(|event| event.frame);
        let name = animation.name().to_uppercase();
        if !hit_end.is_empty() || !window_frames.is_empty() {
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
        data.ground_sounds
            .insert(name.clone(), animation_ground_sounds);
        data.items.insert(name, animation_items);
    }

    Some(data)
}
