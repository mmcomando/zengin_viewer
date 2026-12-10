//! Npc hit reactions: interrupting the current animation with the
//! `T_GOTHIT` one-shot and restoring it afterwards.

use bevy::prelude::*;

use crate::gameplay::objects::NpcModel;
use crate::{
    AnimationFiles, CachedAssetHandles, NpcOverlay, animation_file_name, choose_animation_scheme,
    get_animation_path,
};

use super::{AnimationController, AnimationData, AnimationEnds};
use crate::{NpcCorpseMarker, NpcUnconsciousMarker};
use dev_util::perf_debug;

/// Npc currently playing the `T_GOTHIT` hit reaction; carries the animation
/// handle to resume when the reaction one-shot ends.
#[derive(Component)]
pub struct NpcHitReaction {
    resume: Handle<AnimationData>,
}

/// Interrupts the npc animation with the `T_GOTHIT` hit reaction one-shot,
/// remembering the currently played animation to resume when it ends. A
/// no-op while a reaction is already playing (no flinch stacking).
#[allow(clippy::too_many_arguments)]
pub fn play_hit_reaction(
    commands: &mut Commands,
    npc: Entity,
    npc_model: &NpcModel,
    overlay: Option<&NpcOverlay>,
    controller: Option<Mut<'_, AnimationController>>,
    reaction: Option<&NpcHitReaction>,
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
) {
    if reaction.is_some() {
        return;
    }
    let Some(mut controller) = controller else {
        return;
    };
    let Some(scheme) = npc_model.animation_scheme.as_deref() else {
        return;
    };
    // Base scheme reaction: the weapon overlays have no own `T_GOTHIT`
    let overlay = overlay.and_then(|overlay| overlay.0.as_deref());
    let scheme = choose_animation_scheme(scheme, overlay, "T_GOTHIT", &files.0);
    // Only humans and stone guardians ship a hit reaction; the engine plays
    // nothing for the other schemes instead of failing to load a missing file.
    if !files.0.contains(&animation_file_name(scheme, "T_GOTHIT")) {
        return;
    }
    let path = get_animation_path(scheme, "T_GOTHIT");
    let resume = controller.current().clone();
    controller.queue_next(handles.get_animation_handle(asset_server, &path), true);
    // The npc can be despawned before this applies (killed by another hit the
    // same frame), a reaction on a corpse is pointless
    commands.entity(npc).try_insert(NpcHitReaction { resume });
}

/// Restores the interrupted animation when the `T_GOTHIT` hit reaction of an
/// npc ends (see [`play_hit_reaction`]). Without a matching end (the reaction
/// switch was dropped, e.g. the animation asset was still loading) the next
/// end of any animation clears the stale flag.
#[allow(clippy::type_complexity)]
pub fn npc_hit_reaction_end(
    mut ends: MessageReader<AnimationEnds>,
    mut commands: Commands,
    mut npcs: Query<(
        Entity,
        &NpcHitReaction,
        &mut AnimationController,
        Has<NpcUnconsciousMarker>,
        Has<NpcCorpseMarker>,
    )>,
) {
    let _perf = perf_debug!();
    for end in ends.read() {
        let Ok((entity, reaction, mut controller, unconscious, corpse)) = npcs.get_mut(end.who)
        else {
            continue;
        };
        // A knocked-out npc keeps its wounded transition: restoring the pre-hit
        // pose would stand it up before the knockdown plays. A corpse has its
        // death animation queued instead.
        if !unconscious && !corpse {
            controller.queue_next(reaction.resume.clone(), true);
        }
        // Silenced: the npc can be despawned before this applies (died the
        // same frame), removing the reaction from a corpse is pointless
        commands.queue_silenced(move |world: &mut World| {
            if let Ok(mut entity) = world.get_entity_mut(entity) {
                entity.remove::<NpcHitReaction>();
            }
        });
    }
}
