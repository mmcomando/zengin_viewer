//! Knocked-out npc animation: the wounded transition and loop, then the get-up
//! transition when the npc wakes.

use bevy::prelude::*;

use super::{
    AnimationData, AutoAnimSequencer, DesiredAnimation, SequencerState, animation_name_from_path,
};
use crate::gameplay::objects::NpcModel;
use crate::{
    AnimationFiles, CachedAssetHandles, NpcCorpseMarker, NpcUnconsciousMarker, animation_file_name,
    get_animation_path,
};
use dev_util::perf_debug;
use dev_util::warn_once;

pub(crate) const WOUNDED_TRANSITIONS: &[&str] = &["T_STAND_2_WOUNDED", "T_STAND_2_WOUNDEDB"];
pub(crate) const WOUNDED_POSES: &[&str] = &["S_WOUNDED", "S_WOUNDEDB"];

pub fn apply_unconscious_animation(
    files: Res<AnimationFiles>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    mut npcs: Query<(&NpcModel, &mut AutoAnimSequencer), With<NpcUnconsciousMarker>>,
) {
    let _perf = perf_debug!();
    for (model, mut sequencer) in &mut npcs {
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
        let next = sequencer
            .planned_animation()
            .and_then(handle_animation_name);
        let busy =
            current.is_some_and(is_wounded_animation) || next.is_some_and(is_wounded_animation);
        if !busy {
            let transition = WOUNDED_TRANSITIONS
                .iter()
                .find(|animation| files.0.contains(&animation_file_name(scheme, animation)))
                .copied();
            let Some(transition) = transition else {
                warn_once!(
                    "Scheme({scheme}) has no wounded animation, knocked out npc keeps its pose"
                );
                set_unconscious_desired(&mut sequencer);
                continue;
            };
            let path = get_animation_path(scheme, transition);
            sequencer.queue_animation(handles.get_animation_handle(&asset_server, &path), true);
        }
        set_unconscious_desired(&mut sequencer);
    }
}

pub fn restore_after_unconscious(
    files: Res<AnimationFiles>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    mut removed: RemovedComponents<NpcUnconsciousMarker>,
    mut npcs: Query<(&NpcModel, &mut AutoAnimSequencer), Without<NpcCorpseMarker>>,
) {
    let _perf = perf_debug!();
    for entity in removed.read() {
        let Ok((model, mut sequencer)) = npcs.get_mut(entity) else {
            continue;
        };
        let Some(current) = handle_animation_name(sequencer.current_animation()) else {
            request_standing_idle(&mut sequencer);
            continue;
        };
        let Some(scheme) = model.animation_scheme.as_deref() else {
            continue;
        };
        let transition = match current {
            "S_WOUNDED" => Some("T_WOUNDED_2_STAND"),
            "S_WOUNDEDB" => Some("T_WOUNDEDB_2_STAND"),
            _ => None,
        };
        if let Some(transition) = transition
            && files.0.contains(&animation_file_name(scheme, transition))
        {
            let path = get_animation_path(scheme, transition);
            sequencer.queue_animation(handles.get_animation_handle(&asset_server, &path), true);
            // Play the get-up first, the standing idle follows when it ends.
            sequencer.state = SequencerState::Desired;
            sequencer.desired = Some(DesiredAnimation::Stand);
            sequencer.force_change = false;
            continue;
        }
        request_standing_idle(&mut sequencer);
    }
}

/// Requests the standing idle without cutting the current animation. Used when
/// a wake-up has no get-up transition to play.
fn request_standing_idle(sequencer: &mut AutoAnimSequencer) {
    sequencer.state = SequencerState::Desired;
    sequencer.desired = Some(DesiredAnimation::Stand);
    sequencer.force_change = false;
}

fn handle_animation_name(handle: &Handle<AnimationData>) -> Option<&str> {
    let path = Handle::path(handle)?;
    animation_name_from_path(path.path())
}

pub(crate) fn is_wounded_animation(name: &str) -> bool {
    is_wounded_transition(name) || is_wounded_pose(name)
}

/// `T_STAND_2_WOUNDED` style animation: the npc is still falling to the lying
/// pose.
pub(crate) fn is_wounded_transition(name: &str) -> bool {
    WOUNDED_TRANSITIONS.contains(&name)
}

/// `S_WOUNDED` style animation: the npc lies down.
pub(crate) fn is_wounded_pose(name: &str) -> bool {
    WOUNDED_POSES.contains(&name)
}

fn set_unconscious_desired(sequencer: &mut AutoAnimSequencer) {
    if sequencer.state == SequencerState::Unconscious
        && sequencer.desired == Some(DesiredAnimation::Unconscious)
        && !sequencer.force_change
    {
        return;
    }
    sequencer.state = SequencerState::Unconscious;
    sequencer.desired = Some(DesiredAnimation::Unconscious);
    sequencer.force_change = false;
}
