//! Npc hit reactions: interrupting the current animation with the
//! `T_GOTHIT` one-shot and restoring it afterwards.

use bevy::prelude::*;

use crate::gameplay::objects::NpcModel;
use crate::{
    AnimationFiles, CachedAssetHandles, NpcOverlay, animation_file_name, choose_animation_scheme,
    get_animation_path, is_melee_attack_animation, is_move_back_animation, is_parade_animation,
};

use super::{AnimationData, AnimationEnds, AutoAnimSequencer, DesiredAnimation, SequencerState};
use crate::{NpcCorpseMarker, NpcUnconsciousMarker};
use dev_util::perf_debug;
use zengin_protocol::{WeaponClass, WeaponMode};

/// Npc currently playing the `T_GOTHIT` hit reaction; carries the animation
/// handle to resume when the reaction one-shot ends.
#[derive(Component)]
pub struct NpcHitReaction {
    resume: Handle<AnimationData>,
    /// Sequencer state before the reaction, restored when it ends.
    resume_state: SequencerState,
    /// The reaction animation itself, to detect a reaction that another
    /// animation interrupted (the end message never arrives then).
    reaction: Handle<AnimationData>,
    /// The interrupted animation was an attack action step, so the attacker
    /// skips it instead of replaying it.
    pub(crate) interrupted_step: bool,
}

impl NpcHitReaction {
    /// Whether the reaction is still playing or queued on `sequencer`.
    pub(crate) fn is_playing(&self, sequencer: &AutoAnimSequencer) -> bool {
        sequencer.current_animation() == &self.reaction
            || sequencer.planned_animation() == Some(&self.reaction)
    }
}

/// Interrupts the npc animation with the `T_GOTHIT` hit reaction one-shot,
/// remembering the pose to resume when it ends. An interrupted attack step
/// (swing, parry or jump-back) resumes the armed standing idle instead of
/// replaying it from its first frame. A no-op while a reaction is already
/// playing (no flinch stacking).
#[allow(clippy::too_many_arguments)]
pub fn play_hit_reaction(
    commands: &mut Commands,
    npc: Entity,
    npc_model: &NpcModel,
    overlay: Option<&NpcOverlay>,
    mut sequencer: Option<Mut<'_, AutoAnimSequencer>>,
    reaction: Option<&NpcHitReaction>,
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
    // The hit cancels the running action (the finishing move), so the reaction
    // resumes the standing idle instead of the interrupted animation.
    cancels_action: bool,
    // Weapon state of the hit target, for resolving its armed standing idle.
    weapon_mode: Option<WeaponMode>,
    melee_class: Option<WeaponClass>,
) {
    let Some(sequencer) = sequencer.as_deref_mut() else {
        return;
    };
    let Some(base_scheme) = npc_model.animation_scheme.as_deref() else {
        return;
    };
    // Base scheme reaction: the weapon overlays have no own `T_GOTHIT`
    let overlay = overlay.and_then(|overlay| overlay.0.as_deref());
    let scheme = choose_animation_scheme(base_scheme, overlay, "T_GOTHIT", &files.0);
    // Only humans and stone guardians ship a hit reaction; the engine plays
    // nothing for the other schemes instead of failing to load a missing file.
    if !files.0.contains(&animation_file_name(scheme, "T_GOTHIT")) {
        return;
    }
    // A reaction still playing (or queued) ignores the new hit, no flinch
    // stacking. A reaction that another animation interrupted never ends, so
    // it is replaced instead of blocking every later hit.
    if let Some(reaction) = reaction
        && reaction.is_playing(sequencer)
    {
        return;
    }
    let current_animation = sequencer.current_animation().clone();
    let interrupted_attack = is_melee_attack_animation(&current_animation);
    let interrupted_step = interrupted_attack
        || is_parade_animation(&current_animation)
        || is_move_back_animation(&current_animation);
    let resume = if interrupted_step {
        armed_stand_animation(
            npc_model,
            overlay,
            weapon_mode,
            melee_class,
            files,
            handles,
            asset_server,
        )
        .or_else(|| standing_animation(npc_model, overlay, files, handles, asset_server))
        .unwrap_or(current_animation)
    } else if cancels_action {
        standing_animation(npc_model, overlay, files, handles, asset_server)
            .unwrap_or(current_animation)
    } else {
        current_animation
    };
    let resume_state = if sequencer.state == SequencerState::HitReaction {
        reaction.map_or(SequencerState::Desired, |reaction| reaction.resume_state)
    } else {
        sequencer.state
    };
    let path = get_animation_path(scheme, "T_GOTHIT");
    let reaction_animation = handles.get_animation_handle(asset_server, &path);
    sequencer.state = SequencerState::HitReaction;
    sequencer.queue_animation(reaction_animation.clone(), true);
    // The npc can be despawned before this applies (killed by another hit the
    // same frame), a reaction on a corpse is pointless
    commands.entity(npc).try_insert(NpcHitReaction {
        resume,
        resume_state,
        reaction: reaction_animation,
        interrupted_step,
    });
}

/// Standing idle handle of the npc scheme, the pose a canceled action falls
/// back to.
fn standing_animation(
    npc_model: &NpcModel,
    overlay: Option<&str>,
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
) -> Option<Handle<AnimationData>> {
    let base_scheme = npc_model.animation_scheme.as_deref()?;
    let stand = npc_model.stand_animation.as_deref()?;
    let scheme = choose_animation_scheme(base_scheme, overlay, stand, &files.0);
    let path = get_animation_path(scheme, stand);
    Some(handles.get_animation_handle(asset_server, &path))
}

/// Armed standing idle handle of the npc scheme, resolved from the weapon mode
/// instead of the scheme's default stand pose.
#[allow(clippy::too_many_arguments)]
fn armed_stand_animation(
    npc_model: &NpcModel,
    overlay: Option<&str>,
    weapon_mode: Option<WeaponMode>,
    melee_class: Option<WeaponClass>,
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
) -> Option<Handle<AnimationData>> {
    let base_scheme = npc_model.animation_scheme.as_deref()?;
    let weapon_mode = weapon_mode.unwrap_or(WeaponMode::Fists);
    for animation in DesiredAnimation::Stand.candidates(weapon_mode, melee_class) {
        let scheme = choose_animation_scheme(base_scheme, overlay, animation, &files.0);
        if !files.0.contains(&animation_file_name(scheme, animation)) {
            continue;
        }
        let path = get_animation_path(scheme, animation);
        return Some(handles.get_animation_handle(asset_server, &path));
    }
    None
}

/// Restores the interrupted animation when the npc's `T_GOTHIT` reaction ends
/// (see [`play_hit_reaction`]). Only the reaction's own end counts; a reaction
/// that another animation interrupted never ends and is replaced by the next
/// hit instead.
#[allow(clippy::type_complexity)]
pub fn npc_hit_reaction_end(
    mut ends: MessageReader<AnimationEnds>,
    mut commands: Commands,
    mut npcs: Query<(
        Entity,
        &NpcHitReaction,
        &mut AutoAnimSequencer,
        Has<NpcUnconsciousMarker>,
        Has<NpcCorpseMarker>,
    )>,
) {
    let _perf = perf_debug!();
    for end in ends.read() {
        let Ok((entity, reaction, mut sequencer, unconscious, corpse)) = npcs.get_mut(end.who)
        else {
            continue;
        };
        // Only the reaction's own end restores the interrupted animation; a
        // stale reaction left behind by an interruption must not fire on the
        // end of whatever animation replaced it.
        if end.what_animation != reaction.reaction {
            continue;
        }
        // A knocked-out npc keeps its wounded transition: restoring the pre-hit
        // pose would stand it up before the knockdown plays. A corpse has its
        // death animation queued instead.
        if !unconscious && !corpse {
            sequencer.state = reaction.resume_state;
            sequencer.force_change = false;
            sequencer.queue_animation(reaction.resume.clone(), true);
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
