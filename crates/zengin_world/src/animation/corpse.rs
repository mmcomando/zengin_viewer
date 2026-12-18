//! Corpse animation: a killed npc plays its death transition and then loops
//! the final lying pose.

use bevy::prelude::*;

use super::unconscious::{
    WOUNDED_POSES, WOUNDED_TRANSITIONS, is_wounded_animation, is_wounded_pose,
};
use super::{
    AnimationData, AutoAnimSequencer, DesiredAnimation, SequencerState, animation_name_from_path,
};
use crate::gameplay::objects::NpcModel;
use crate::{
    AnimationFiles, CachedAssetHandles, NpcCorpseMarker, NpcKnockoutDeathMarker,
    animation_file_name, get_animation_path,
};
use dev_util::perf_debug;
use dev_util::warn_once;

const DEATH_TRANSITIONS: &[&str] = &["T_DEAD", "T_DEADB"];
const DEATH_POSES: &[&str] = &["S_DEAD", "S_DEADB"];
/// Death transition for each [`WOUNDED_POSES`] entry, same order.
const WOUNDED_DEATH_TRANSITIONS: &[&str] = &["T_WOUNDED_2_DEAD", "T_WOUNDEDB_2_DEADB"];

pub fn apply_corpse_animation(
    files: Res<AnimationFiles>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    mut corpses: Query<
        (
            &NpcModel,
            &mut AutoAnimSequencer,
            Has<NpcKnockoutDeathMarker>,
        ),
        With<NpcCorpseMarker>,
    >,
) {
    let _perf = perf_debug!();
    for (model, mut sequencer, knockout_death) in &mut corpses {
        let Some(scheme) = model.animation_scheme.as_deref() else {
            continue;
        };
        if sequencer.direction.is_some() {
            sequencer.direction = None;
        }
        if sequencer.root_motion() {
            sequencer.set_root_motion(false);
        }

        let current = handle_animation_name(sequencer.current_animation());
        let queued = sequencer
            .planned_animation()
            .and_then(handle_animation_name);
        if current.is_some_and(|name| DEATH_POSES.contains(&name)) {
            suspend_if_sequencer_drives(&mut sequencer);
            continue;
        }
        if current.is_some_and(is_death_transition)
            || queued.is_some_and(|name| is_death_transition(name) || DEATH_POSES.contains(&name))
        {
            set_dead_desired(&mut sequencer);
            continue;
        }
        // An npc killed while knocked out is already down: let it die from the
        // lying pose. `T_DEAD` starts standing, so it would get up first.
        if knockout_death {
            if let Some(pose) = current.filter(|name| is_wounded_pose(name))
                && let Some(transition) = wounded_death_transition(pose)
                && files.0.contains(&animation_file_name(scheme, transition))
            {
                let path = get_animation_path(scheme, transition);
                sequencer.queue_animation(handles.get_animation_handle(&asset_server, &path), true);
                set_dead_desired(&mut sequencer);
                continue;
            }
            if current.is_some_and(is_wounded_animation) || queued.is_some_and(is_wounded_animation)
            {
                // The knockdown is still playing, the sequencer walks its fall
                // to the lying pose and the wounded death follows after.
                set_dead_desired(&mut sequencer);
                continue;
            }
            if let Some(fall) = WOUNDED_TRANSITIONS
                .iter()
                .find(|animation| files.0.contains(&animation_file_name(scheme, animation)))
                .copied()
            {
                // Death landed before the knockdown started (a finisher on the
                // knockout frame): fall first, then die lying.
                let path = get_animation_path(scheme, fall);
                sequencer.queue_animation(handles.get_animation_handle(&asset_server, &path), true);
                set_dead_desired(&mut sequencer);
                continue;
            }
        }

        let next = DEATH_TRANSITIONS
            .iter()
            .chain(DEATH_POSES)
            .find(|animation| files.0.contains(&animation_file_name(scheme, animation)))
            .copied();
        let Some(next) = next else {
            warn_once!("Scheme({scheme}) has no death animation, corpse keeps its pose");
            suspend_if_sequencer_drives(&mut sequencer);
            continue;
        };
        let path = get_animation_path(scheme, next);
        sequencer.queue_animation(handles.get_animation_handle(&asset_server, &path), true);
        if DEATH_POSES.contains(&next) {
            suspend_if_sequencer_drives(&mut sequencer);
        } else {
            set_dead_desired(&mut sequencer);
        }
    }
}

fn handle_animation_name(handle: &Handle<AnimationData>) -> Option<&str> {
    let path = Handle::path(handle)?;
    animation_name_from_path(path.path())
}

fn wounded_death_transition(pose: &str) -> Option<&'static str> {
    let index = WOUNDED_POSES.iter().position(|name| *name == pose)?;
    WOUNDED_DEATH_TRANSITIONS.get(index).copied()
}

fn is_death_transition(name: &str) -> bool {
    DEATH_TRANSITIONS.contains(&name) || WOUNDED_DEATH_TRANSITIONS.contains(&name)
}

fn set_dead_desired(sequencer: &mut AutoAnimSequencer) {
    if sequencer.state == SequencerState::Dead
        && sequencer.desired == Some(DesiredAnimation::Dead)
        && !sequencer.force_change
    {
        return;
    }
    sequencer.state = SequencerState::Dead;
    sequencer.desired = Some(DesiredAnimation::Dead);
    sequencer.force_change = false;
}

fn suspend_if_sequencer_drives(sequencer: &mut AutoAnimSequencer) {
    if sequencer.desired.is_some() || sequencer.force_change {
        sequencer.suspend();
    }
}
