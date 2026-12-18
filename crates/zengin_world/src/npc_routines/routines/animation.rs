use bevy::prelude::*;

use crate::common::{animation_file_name, choose_animation_scheme, get_animation_path};
use crate::gameplay::objects::NpcModel;
use crate::npc_routines::overlay::{AnimationFiles, NpcOverlay};
use crate::resources::CachedAssetHandles;
use crate::{
    AnimationData, AutoAnimSequencer, DesiredAnimation, SetDesiredAnimation,
    animation_name_from_path,
};

/// Queues an animation resolved through the npc scheme and its overlay.
pub fn queue_named_animation(
    sequencer: &mut AutoAnimSequencer,
    model: &NpcModel,
    overlay: Option<&NpcOverlay>,
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
    animation: &str,
) {
    let Some(scheme) = model.animation_scheme.as_deref() else {
        return;
    };
    let overlay = overlay.and_then(|overlay| overlay.0.as_deref());
    let scheme = choose_animation_scheme(scheme, overlay, animation, &files.0);
    let path = get_animation_path(scheme, animation);
    sequencer.queue_animation(handles.get_animation_handle(asset_server, &path), true);
}

/// True when the npc scheme (or its overlay scheme) has `animation` in the
/// compiled anim archive. Scripts request animations unconditionally, not every
/// scheme ships every variant (e.g. `SHADOW` has no `T_PERCEPTION`).
pub fn has_animation(
    model: &NpcModel,
    overlay: Option<&NpcOverlay>,
    files: &AnimationFiles,
    animation: &str,
) -> bool {
    let Some(base) = model.animation_scheme.as_deref() else {
        return false;
    };
    let overlay = overlay.and_then(|overlay| overlay.0.as_deref());
    let scheme = choose_animation_scheme(base, overlay, animation, &files.0);
    files.0.contains(&animation_file_name(scheme, animation))
}

/// Switches the npc back to its standing idle after a path.
pub fn queue_stand_animation(sequencer: &mut AutoAnimSequencer) {
    sequencer.set_desired_now(DesiredAnimation::Stand);
}

/// Queues the standing idle unless a knockdown owns the npc animation. The
/// knockout interrupts the action it ended; forcing the stand here would get
/// the npc up before its wounded animation plays.
pub fn queue_stand_unless_wounded(sequencer: &mut AutoAnimSequencer) {
    if is_wounded_animation_state(sequencer) {
        return;
    }
    queue_stand_animation(sequencer);
}

pub(super) fn is_wounded_animation_state(sequencer: &AutoAnimSequencer) -> bool {
    let is_wounded = |handle: &Handle<AnimationData>| {
        let Some(path) = Handle::path(handle) else {
            return false;
        };
        animation_name_from_path(path.path())
            .is_some_and(crate::animation::unconscious::is_wounded_animation)
    };
    is_wounded(sequencer.current_animation())
        || sequencer.planned_animation().is_some_and(is_wounded)
}

/// Enables root motion and requests `animation`, which is re-issued every frame
/// with `force_change` so animations that are still loading are not skipped.
pub fn queue_root_motion_animation(
    desired: &mut MessageWriter<SetDesiredAnimation>,
    entity: Entity,
    sequencer: &mut AutoAnimSequencer,
    animation: DesiredAnimation,
    direction: Option<Vec3>,
) {
    // The sequencer outlives a single action, so root motion has to be
    // re-enabled every time the npc starts moving again.
    sequencer.set_root_motion(true);
    desired.write(SetDesiredAnimation {
        who: entity,
        animation,
        force_change: true,
        direction,
    });
}
