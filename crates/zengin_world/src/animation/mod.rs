pub(crate) mod animation_graph;
pub(crate) mod animation_triggers;
pub(crate) mod auto_anim_sequencer;
pub(crate) mod components;
pub(crate) mod controller;
pub(crate) mod corpse;
pub(crate) mod data;
pub(crate) mod hit_reaction;
pub(crate) mod locomotion;
pub(crate) mod player_melee_combo;
pub(crate) mod send_desired;
pub(crate) mod unconscious;

#[cfg(test)]
pub(crate) mod tests;

use bevy::prelude::*;

use crate::AppState;
use crate::NpcMobUse;
use crate::gameplay::character::{move_and_slide, movement};
use components::AnimationTrigger;
use locomotion::{compute_animations, update_animations};

pub use animation_graph::{AnimationGraph, AnimationIndex};
pub use animation_triggers::{
    AnimationTriggers, AnimationTriggersPlugin, animation_ident_from_path,
    animation_name_from_path, play_animation_sounds,
};
pub(crate) use auto_anim_sequencer::move_back_candidates;
pub use auto_anim_sequencer::{
    AutoAnimSequencer, AutoAnimSequencerSet, DesiredAnimation, MeleeAttackKind, SequencerState,
    SetDesiredAnimation, is_melee_attack_animation, is_move_back_animation, is_parade_animation,
    is_strafe_animation,
};
pub use components::{
    AnimatedJoint, AnimationEnds, AnimationGroundSound, AnimationSound, AnimationState,
    BoneAnimationData, FrameState, NpcAnimations,
};
pub use corpse::apply_corpse_animation;
pub use data::{AnimationData, AnimationSample};
pub use hit_reaction::{NpcHitReaction, npc_hit_reaction_end, play_hit_reaction};
pub use player_melee_combo::PlayerMeleeCombo;
pub use unconscious::{apply_unconscious_animation, restore_after_unconscious};

/// Root plugin of the animation module.
#[derive(Default)]
pub struct SkeletalAnimations;

#[allow(clippy::type_complexity)]
fn update_mob_pose_offset(
    skeletons: Query<
        (
            Entity,
            &AnimationState,
            Option<&NpcMobUse>,
            Option<&crate::npc_actions::MobUsePose>,
        ),
        Or<(With<NpcMobUse>, With<crate::npc_actions::MobUsePose>)>,
    >,
    mut removed_mob_use: RemovedComponents<NpcMobUse>,
    states: Query<&AnimationState>,
    controllers: Query<&AutoAnimSequencer>,
    bones: Query<&BoneAnimationData>,
    mut transition_offsets: Local<std::collections::HashMap<Entity, (Vec3, Vec3)>>,
) {
    for entity in removed_mob_use.read() {
        transition_offsets.remove(&entity);
        let Ok(state) = states.get(entity) else {
            continue;
        };
        let frame_state = &state.frame_state;
        frame_state
            .cancel_root_translation
            .store(false, std::sync::atomic::Ordering::Release);
        *frame_state
            .pose_offset
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Vec3::ZERO;
    }
    for (entity, state, mob_use, mob_use_pose) in &skeletons {
        let stored = mob_use.map_or(Vec3::ZERO, |mob_use| mob_use.pose_offset);
        // A seated/lying transition is authored from the `ZS_POS*` stand point
        // towards the seat; the held pose is authored around the mob origin.
        // Some transitions (the player's `T_BEDHIGH_FRONT_*`) already live in
        // the anchored space, so decide per transition from its first root.
        let offset = if let Some(entry) = mob_use_pose {
            transition_pose_offset(
                entity,
                entry,
                stored,
                &controllers,
                &bones,
                &mut transition_offsets,
            )
        } else {
            transition_offsets.remove(&entity);
            stored
        };
        let cancel_root = mob_use.is_some_and(|mob_use| mob_use.cancel_root_translation);
        state
            .frame_state
            .cancel_root_translation
            .store(cancel_root, std::sync::atomic::Ordering::Release);
        *state
            .frame_state
            .pose_offset
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = offset;
    }
}

/// Offset to fold into the entering transition. The transition must start at
/// the npc's entity/stand point, so apply the held-pose anchor only when it
/// brings the transition's first-frame root closer to zero.
fn transition_pose_offset(
    entity: Entity,
    entry: &crate::npc_actions::MobUsePose,
    stored: Vec3,
    controllers: &Query<&AutoAnimSequencer>,
    bones: &Query<&BoneAnimationData>,
    cache: &mut std::collections::HashMap<Entity, (Vec3, Vec3)>,
) -> Vec3 {
    let Some(path) = controllers
        .get(entity)
        .ok()
        .and_then(|sequencer| sequencer.current_animation().path())
    else {
        return Vec3::ZERO;
    };
    if !path.path().to_string_lossy().contains(entry.transition()) {
        return Vec3::ZERO;
    }
    if let Some((cached_stored, offset)) = cache.get(&entity)
        && *cached_stored == stored
    {
        return *offset;
    }
    let Some(root) = base_bone_first_root(entity, bones) else {
        return Vec3::ZERO;
    };
    let horizontal = |value: Vec3| value.x * value.x + value.z * value.z;
    let offset = if horizontal(root + stored) < horizontal(root) {
        stored
    } else {
        Vec3::ZERO
    };
    cache.insert(entity, (stored, offset));
    offset
}

fn base_bone_first_root(skeleton: Entity, bones: &Query<&BoneAnimationData>) -> Option<Vec3> {
    for bone in bones {
        if bone.skeleton != skeleton || !bone.is_base_pos_bone {
            continue;
        }
        let index = bone.bone_index?;
        return Some(bone.animation_data.get_bone_sample(0, index).position);
    }
    None
}

impl Plugin for SkeletalAnimations {
    fn build(&self, app: &mut App) {
        app.add_message::<AnimationEnds>();
        app.add_message::<AnimationTrigger>();
        app.add_message::<AnimationSound>();
        app.add_message::<AnimationGroundSound>();
        app.add_plugins(auto_anim_sequencer::AutoAnimSequencerPlugin);

        // Root movement is written as velocity before the character controller
        // sweeps it.
        app.add_systems(
            Update,
            (
                update_animations.after(movement).before(move_and_slide),
                update_mob_pose_offset,
                compute_animations,
            )
                .chain()
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(Update, play_animation_sounds.after(update_animations));
        // Runs after the sequencer systems so the corpse death animation is
        // queued last and is not replaced by a stale desired animation.
        app.add_systems(
            Update,
            (
                apply_corpse_animation,
                apply_unconscious_animation
                    .after(crate::npc_routines::routines::restore_routine_stand),
                restore_after_unconscious
                    .after(crate::npc_routines::routines::restore_routine_stand),
            )
                .after(AutoAnimSequencerSet)
                .run_if(in_state(AppState::InGame)),
        );
    }
}
