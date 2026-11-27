use std::f32::consts::PI;

use avian3d::prelude::{Collider, CollisionLayers, LinearVelocity};
use bevy::ecs::query::Has;

use crate::GameNpc;
use crate::PlayerCharacter;
use crate::common::get_animation_path;
use crate::gameplay::character::{
    CharacterMovementSettings, GroundDetection, NPC_PHYSICS_CENTER_ABOVE_ROOT, NPC_PHYSICS_LENGTH,
    NPC_PHYSICS_RADIUS, NpcPhysicsMarker,
};
use crate::gameplay::distance::{ClassifyDistance, DistanceFar, DistanceNear};
use crate::gameplay::objects::{NpcBodyRootOffset, NpcModel};
use crate::interaction::selection::spawn_npc_selection_collider;
use crate::npc_routines::NpcWeaponSlots;
use crate::resources::{
    CachedAssetHandles, NPC_BODY, ZenGinModelComponent, create_skinned_mesh_data,
    despawn_visual_when_far_resource,
};
use crate::visual::model::ZenGinModel;
use crate::{AnimationController, AnimationData, AutoAnimSequencer, NpcAnimations};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use dev_util::perf_debug;
use dev_util::warn_once;

#[derive(Default)]
pub struct NpcVisualSpawnPlugin;

impl Plugin for NpcVisualSpawnPlugin {
    fn build(&self, app: &mut App) {
        // The controller has to be on the entity before the visual spawn, the
        // spawn query requires it.
        app.add_systems(Update, add_npc_animation_components.before(spawn_npcs));
        app.add_systems(Update, spawn_npcs);

        app.add_systems(Update, add_classify_distance);
        app.add_systems(
            Last,
            despawn_visual_when_far.after(despawn_visual_when_far_resource),
        );
    }
}

// const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-T_YES.MAN";
// const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-S_WALKL.MAN";
// const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-S_WALKWL.MAN";
// const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-S_WASH.MAN";
const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-S_FIRE_VICTIM.MAN";

// const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-S_WATCHFIGHT.MAN";
// const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-S_RUN.MAN";
// const EXAMPLE_ANIMATION: &str = "zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS-S_RUNL.MAN";

#[derive(Component, Default)]
struct NpcVisualSpawnedMarker {}

/// Gives every npc that entered the near distance its animation controller and
/// locomotion sequencer, so gameplay systems can drive npc animation without
/// checking for the components. The visual skeleton may still be loading; the
/// controller starts on the animation the visual spawn would start on.
#[allow(clippy::type_complexity)]
fn add_npc_animation_components(
    mut commands: Commands,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    npcs: Query<
        (Entity, &GameNpc, &NpcModel, &NpcAnimations),
        (
            With<DistanceNear>,
            Or<(Without<AnimationController>, Without<AutoAnimSequencer>)>,
        ),
    >,
) {
    let _perf = perf_debug!();
    for (entity, npc, model, animations) in &npcs {
        let animation = initial_animation_path(npc, model, animations);
        let handle = handles.get_animation_handle(&asset_server, &animation);
        commands
            .entity(entity)
            .insert_if_new(AnimationController::new(handle))
            .insert_if_new(AutoAnimSequencer::default());
    }
}

/// Animation an npc starts on: the configured one, otherwise the standing
/// animation of the model scheme (e.g. a wolf stands in `WOLF-S_FISTRUN`).
fn initial_animation_path(npc: &GameNpc, model: &NpcModel, animations: &NpcAnimations) -> String {
    animations
        .animation
        .clone()
        .or_else(|| {
            let scheme = model.animation_scheme.as_deref()?;
            let stand = model.stand_animation.as_deref()?;
            Some(get_animation_path(scheme, stand))
        })
        .unwrap_or_else(|| {
            warn_once!(
                "NPC({}), body({}) doesn't have idle animation",
                npc.instance_id(),
                &model.body_model
            );
            EXAMPLE_ANIMATION.to_string()
        })
}

#[allow(clippy::type_complexity)]
fn spawn_npcs(
    models: ResMut<Assets<ZenGinModel>>,
    animations: ResMut<Assets<AnimationData>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
    mut handles_map: ResMut<CachedAssetHandles>,
    mut query: Query<
        (
            Entity,
            &NpcModel,
            &AnimationController,
            Has<PlayerCharacter>,
        ),
        (With<DistanceNear>, Without<NpcVisualSpawnedMarker>),
    >,
    mut skinned_mesh_inverse_bindposes_assets: ResMut<Assets<SkinnedMeshInverseBindposes>>,
) {
    let _perf = perf_debug!();
    for (entity_id, npc_model, controller, is_player) in &mut query {
        let body_handle = handles_map.get_model_handle(
            &asset_server,
            &npc_model.body_model,
            npc_model.hierarchy.as_deref(),
        );

        if asset_server.load_state(body_handle.id()).is_failed() {
            let mut entity = commands.entity(entity_id);
            entity.insert(NpcVisualSpawnedMarker::default());
            spawn_npc_selection_collider(&mut commands, entity_id);
            continue;
        }

        let Some(model_data) = models.get(&body_handle) else {
            continue;
        };
        // The skeleton starts on whatever animation the controller is on, so a
        // visual respawn resumes the animation playback state instead of
        // resetting it to the spawn animation.
        let Some(animation_data) = animations.get(controller.current()) else {
            continue;
        };

        {
            let mut entity = commands.entity(entity_id);
            entity.insert(NpcVisualSpawnedMarker::default());
            spawn_npc_selection_collider(&mut commands, entity_id);
        }

        let bones_data = create_skinned_mesh_data(
            &mut commands,
            &mut handles_map,
            &mut skinned_mesh_inverse_bindposes_assets,
            &body_handle,
            entity_id,
            model_data,
            Some(animation_data),
        );

        if let Some(fatness) = npc_model.model_fatness {
            apply_torso_fatness(&mut commands, model_data, bones_data.as_ref(), fatness);
        }

        // Record the engine weapon slot nodes (sheathed and drawn positions)
        // so the weapon system can attach/move the equipped weapons later.
        if let Some(bones) = bones_data.as_ref() {
            let find = |name: &str| {
                model_data
                    .node_names
                    .iter()
                    .position(|node| node == name)
                    .and_then(|index| bones.joints.get(index))
                    .copied()
            };
            let slots = NpcWeaponSlots {
                hand: find("ZS_RIGHTHAND"),
                left_hand: find("ZS_LEFTHAND"),
                sword: find("ZS_SWORD"),
                longsword: find("ZS_LONGSWORD"),
                bow: find("ZS_BOW"),
                crossbow: find("ZS_CROSSBOW"),
            };
            if slots.hand.is_some()
                || slots.left_hand.is_some()
                || slots.sword.is_some()
                || slots.longsword.is_some()
                || slots.bow.is_some()
                || slots.crossbow.is_some()
            {
                commands.entity(entity_id).insert(slots);
            }
        }

        // A re-spawned visual (e.g. after the far-distance despawn) keeps its
        // controller: the skeleton is built from the controller animation, so
        // playback resumes where it stopped instead of resetting to the spawn
        // animation.
        let model_root_offset = model_data.root_translation.y;
        commands
            .entity(entity_id)
            .insert(NpcBodyRootOffset(model_root_offset));
        // The player is swept by its own character controller; npcs get a
        // kinematic body that `move_and_slide` sweeps from the root motion.
        if !is_player {
            // Npc feet sit at the entity origin, so the capsule bottom is at
            // the origin too. Do not offset by the model root here.
            let collider_center = Vec3::Y * NPC_PHYSICS_CENTER_ABOVE_ROOT;
            commands.entity(entity_id).insert((
                NpcPhysicsMarker,
                Collider::compound(vec![(
                    collider_center,
                    Quat::IDENTITY,
                    Collider::capsule(NPC_PHYSICS_RADIUS, NPC_PHYSICS_LENGTH),
                )]),
                // Gravity falls the body onto the terrain; the ground cast uses
                // a slightly smaller capsule like the player's.
                CharacterMovementSettings {
                    damping: 0.0,
                    acceleration: 0.0,
                    jump_impulse: 0.0,
                    ..default()
                },
                GroundDetection {
                    max_angle: PI / 3.0,
                    max_distance: 0.2,
                },
                // The body is only ever used through `move_and_slide`'s spatial
                // queries, which read the membership bits. Colliding with nothing
                // keeps Avian from generating contact pairs for every npc.
                CollisionLayers::from_bits(NPC_BODY, 0),
                LinearVelocity::default(),
            ));
        }
        let head_node_index = model_data
            .node_names
            .iter()
            .position(|el| el == "BIP01 HEAD");

        if let Some(head_model) = &npc_model.head_model {
            let tr = Transform::IDENTITY;

            let head_entity_id = if let Some(bones_data) = &bones_data
                && let Some(head_node_index) = head_node_index
            {
                bones_data.joints[head_node_index]
            } else {
                entity_id
            };

            let mut entity = commands.entity(head_entity_id);

            entity.with_child((
                Visibility::default(),
                ZenGinModelComponent {
                    model_handle: handles_map.get_model_handle(&asset_server, head_model, None),
                    override_texture: npc_model.head_texture.clone(),
                    ..default()
                },
                tr,
            ));
        }
        let tr = Transform::IDENTITY;

        let body = commands.spawn((
            Visibility::default(),
            ZenGinModelComponent {
                model_handle: body_handle.clone(),
                override_texture: npc_model.body_texture.clone(),
                bones_data: bones_data.clone(),
                ..default()
            },
            tr,
            crate::npc_routines::NpcBodyMarker,
        ));
        let body = body.id();
        commands.entity(entity_id).add_child(body);
    }
}

fn add_classify_distance(mut commands: Commands, query: Query<Entity, Added<GameNpc>>) {
    let _perf = perf_debug!();
    for entity_id in query {
        commands
            .entity(entity_id)
            .insert(ClassifyDistance::default());
    }
}

/// Fattens the torso by scaling the spine joint. Skinned meshes are deformed by
/// their joints, so a joint has to be scaled (scaling the mesh entity cancels
/// out against the joint matrices). Bone-local axes are not world axes, so the
/// scale is uniform.
fn apply_torso_fatness(
    commands: &mut Commands,
    model: &ZenGinModel,
    bones: Option<&SkinnedMesh>,
    fatness: f32,
) {
    let Some(bones) = bones else {
        return;
    };
    let Some(index) = model
        .node_names
        .iter()
        .position(|name| name == "BIP01 SPINE")
    else {
        return;
    };
    let Some(joint) = bones.joints.get(index) else {
        return;
    };
    let scale = (1.0 + fatness * 0.1).max(0.1);
    let mut tr = model.nodes[index];
    tr.scale = Vec3::splat(scale);
    commands.entity(*joint).insert(tr);
}

fn despawn_visual_when_far(
    mut commands: Commands,
    q_parent: Query<Entity, (With<DistanceFar>, With<NpcVisualSpawnedMarker>)>,
) {
    let _perf = perf_debug!();
    for entity_id in q_parent.iter() {
        let mut main_entity = commands.entity(entity_id);
        main_entity.remove::<NpcVisualSpawnedMarker>();
        main_entity.despawn_children();
    }
}
