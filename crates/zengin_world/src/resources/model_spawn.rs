//! Spawning of zengin model visuals: the [`ZenGinModelComponent`] marker,
//! collision layers and the systems turning a model handle into mesh child
//! entities.

use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex};

use avian3d::prelude::*;
use bevy::camera::primitives::{Aabb, MeshAabb};
use bevy::camera::visibility::NoAutoAabb;
use bevy::light::NotShadowCaster;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;

use crate::resources::handles::CachedAssetHandles;
use crate::rooms::RoomName;
use crate::visual::model::ZenGinModel;
use crate::{
    AnimatedJoint, AnimationController, AnimationData, AnimationState, BoneAnimationData,
    FrameState,
};
use dev_util::perf_debug;
use dev_util::warn_once;

pub const STATIC_OBJECT: u32 = 1 << 1;
pub const DYNAMIC_OBJECT: u32 = 1 << 2;
/// Collision layer of colliders that only exist for spatial queries (selection),
/// they collide with nothing.
pub const SELECTABLE: u32 = 1 << 3;
/// Collision layer of the npc hit volumes, used by flying arrows (sensors) to
/// detect hits on npcs.
pub const NPC_BODY: u32 = 1 << 4;
/// Collision layer of arrow sensors.
pub const ARROW: u32 = 1 << 5;
/// Collision layer of waypoint sphere colliders, used only by nearest-waypoint
/// spatial queries, they collide with nothing.
pub const WAYPOINT: u32 = 1 << 6;

/// Margin added to a static culling [`Aabb`] of a skinned mesh, in meters, so
/// animated limbs are not culled near the screen edge.
pub const SKINNED_MESH_BOUNDS_MARGIN: f32 = 2.0;

/// Models whose bounding sphere radius is below this (in meters) skip the
/// shadow pass, to reduce number of objects drawing shadows.
const NO_SHADOW_CASTER_MODEL_RADIUS: f32 = 0.2;

/// Adding this component will spawn child entities with 3d meshes contained in `model_handle`
#[derive(Component, Default)]
pub struct ZenGinModelComponent {
    pub model_handle: Handle<ZenGinModel>,
    pub override_texture: Option<String>,
    /// Replaces the model-embedded `_V0` texture tag with `_V<variant>`.
    pub texture_variation: Option<i32>,
    pub convex_colider: bool,
    pub trimesh_collider: bool,
    pub bones_data: Option<SkinnedMesh>,
    /// Animation played by the skeleton the model is turned into, `None` for a
    /// skeleton frozen in its bind pose.
    pub animation_handle: Option<Handle<AnimationData>>,
}

/// Check only entities which were not handled previously
#[derive(Component, Default)]
pub struct ZenGinModelComponentLoaded {}

pub fn run_convert_zengin_model_to_entities(
    query: Query<&ZenGinModelComponent, Without<ZenGinModelComponentLoaded>>,
) -> bool {
    query.iter().next().is_some()
}

#[allow(clippy::type_complexity)]
#[allow(clippy::too_many_arguments)]
pub fn convert_zengin_model_to_entities(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
    models: ResMut<Assets<ZenGinModel>>,
    animations: Res<Assets<AnimationData>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut material_handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    mut skinned_mesh_inverse_bindposes_assets: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    query: Query<(Entity, &ZenGinModelComponent), Without<ZenGinModelComponentLoaded>>,
) {
    let _perf = perf_debug!();
    for (entity_id, model_component) in query.iter() {
        let handle = &model_component.model_handle;
        let Some(model) = models.get(handle) else {
            continue;
        };
        // Only models which build their own skeleton wait for the animation, a
        // supplied `bones_data` already carries one.
        let animation_data = match (
            &model_component.animation_handle,
            &model_component.bones_data,
        ) {
            (Some(animation_handle), None) => {
                let Some(animation_data) = animations.get(animation_handle) else {
                    continue;
                };
                Some(animation_data)
            }
            _ => None,
        };
        let main_entity_id = commands.entity(entity_id).id();
        {
            let mut main_entity = commands.entity(entity_id);
            main_entity.try_insert(ZenGinModelComponentLoaded::default());
        }

        // Models like BSFIRE_OC.MDM have their visual partially as soft skin
        // mesh. Bevy can't render skinned meshes without SkinnedMesh component,
        // so for static objects spawn a skeleton frozen in bind pose.
        let has_skinned = model.sub_meshes.iter().any(|el| el.is_skinned);
        let mut bones_data = model_component.bones_data.clone();
        if has_skinned && bones_data.is_none() && !model.nodes.is_empty() {
            bones_data = create_skinned_mesh_data(
                &mut commands,
                &mut material_handles,
                &mut skinned_mesh_inverse_bindposes_assets,
                handle,
                entity_id,
                model,
                animation_data,
            );
            if animation_data.is_some()
                && let Some(animation_handle) = &model_component.animation_handle
            {
                commands
                    .entity(entity_id)
                    .try_insert(AnimationController::new(animation_handle.clone()));
            }
        }

        let model_aabb = model
            .sub_meshes
            .iter()
            .filter_map(|sub_mesh| {
                sub_mesh
                    .mesh
                    .get_aabb()
                    .map(|aabb| transform_aabb(&aabb, &sub_mesh.transform))
            })
            .fold(
                Aabb::from_min_max(Vec3::ONE * -1.0, Vec3::ONE),
                |aabb, sub_aabb| {
                    Aabb::from_min_max(
                        sub_aabb.min().min(aabb.min()).into(),
                        sub_aabb.max().max(aabb.max()).into(),
                    )
                },
            );
        let model_bounds = model
            .sub_meshes
            .iter()
            .filter_map(|sub_mesh| {
                sub_mesh
                    .mesh
                    .get_aabb()
                    .map(|aabb| transform_aabb(&aabb, &sub_mesh.transform))
            })
            .fold(None, |acc: Option<Aabb>, sub_aabb| {
                Some(acc.map_or(sub_aabb, |aabb| {
                    Aabb::from_min_max(
                        sub_aabb.min().min(aabb.min()).into(),
                        sub_aabb.max().max(aabb.max()).into(),
                    )
                }))
            });
        let casts_shadow =
            model_bounds.is_none_or(|aabb| aabb_radius(&aabb) >= NO_SHADOW_CASTER_MODEL_RADIUS);
        // Skinned poses can leave the bind-pose bounds. A static, expanded box
        // avoids Bevy recomputing skinned bounds from all joints every frame.
        let skinned_aabb = Aabb::from_min_max(
            Vec3::from(model_aabb.min()) - Vec3::splat(SKINNED_MESH_BOUNDS_MARGIN),
            Vec3::from(model_aabb.max()) + Vec3::splat(SKINNED_MESH_BOUNDS_MARGIN),
        );
        for (sub_mesh_index, sub_mesh) in model.sub_meshes.iter().enumerate() {
            if sub_mesh.is_skinned && bones_data.is_none() {
                warn_once!(
                    "Skinned object without hierarchy nodes is not rendered, model({})",
                    model.node_names.first().map_or(String::new(), Clone::clone)
                );
                continue;
            }

            let varied_texture = model_component
                .texture_variation
                .filter(|variant| *variant != 0 && model_component.override_texture.is_none())
                .map(|variant| texture_with_variation(&sub_mesh.texture, variant));
            let texture = if let Some(texture) = &model_component.override_texture {
                texture.as_str()
            } else {
                varied_texture.as_deref().unwrap_or(&sub_mesh.texture)
            };
            let material_handle = material_handles.get_material_handle_full(
                &asset_server,
                &mut materials,
                texture,
                sub_mesh.material.clone(),
            );

            let mesh_handle =
                material_handles.get_model_mesh_handle(&mut meshes, model, handle, sub_mesh_index);
            let needs_collider = sub_mesh.collides
                && (model_component.convex_colider || model_component.trimesh_collider);
            let collider = needs_collider
                .then(|| material_handles.get_trimesh_collider(&meshes, &mesh_handle))
                .flatten();

            let mut sub_entity = commands.spawn((
                sub_mesh.transform,
                Mesh3d(mesh_handle),
                MeshMaterial3d(material_handle),
            ));

            if !casts_shadow {
                sub_entity.insert(NotShadowCaster);
            }

            if let Some(collider) = collider {
                sub_entity.insert((
                    RigidBody::Static,
                    collider,
                    CollisionLayers::from_bits(STATIC_OBJECT, DYNAMIC_OBJECT),
                ));
                if let Some(room) = &sub_mesh.room {
                    sub_entity.insert(RoomName(Arc::from(room.as_str())));
                }
            } else if needs_collider {
                warn_once!(
                    "Failed to build trimesh collider for model({})",
                    model.node_names.first().map_or("", String::as_str)
                );
            }

            if sub_mesh.is_skinned
                && let Some(skinned_mesh) = bones_data.clone()
            {
                sub_entity.insert(skinned_mesh);
                // A skinned mesh renders at `joint_global * inverse_bind * vertex`,
                // and the bind poses carry the hierarchy root translation, so the
                // visible mesh sits `-root_translation` from the baked vertices.
                // Skinning ignores this entity's transform, but the collider and
                // the culling box do not, so offset them into the rendered space.
                sub_entity.insert(Transform::from_translation(-model.root_translation));
                // The bounds are static, so `calculate_bounds` must not replace
                // the expanded box with the bind-pose one.
                sub_entity.insert((skinned_aabb, NoAutoAabb));
            }

            let sub_entity = sub_entity.id();
            attach_child_or_despawn(&mut commands, main_entity_id, sub_entity);
        }
        {
            let mut main_entity = commands.entity(entity_id);
            main_entity.try_insert(model_aabb);
        }
    }
}

/// Attaches a freshly spawned child, or despawns it when the parent was
/// despawned earlier in the frame.
fn attach_child_or_despawn(commands: &mut Commands, parent: Entity, child: Entity) {
    commands.queue_silenced(move |world: &mut World| {
        if let Ok(mut parent) = world.get_entity_mut(parent) {
            parent.add_child(child);
        } else if let Ok(child) = world.get_entity_mut(child) {
            child.despawn();
        }
    });
}

/// Replaces the model-embedded `_V0` texture variant tag, matching the engine's
/// `Mdl_SetVisualBody` texture variation lookup.
fn texture_with_variation(texture: &str, variant: i32) -> String {
    texture.replace("_V0", &format!("_V{variant}"))
}

/// Radius of the smallest origin-centred sphere containing the AABB.
fn aabb_radius(aabb: &Aabb) -> f32 {
    let corner = aabb.min().abs().max(aabb.max().abs());
    Vec3::from(corner).length()
}

/// Transforms a local mesh AABB into model space.
fn transform_aabb(aabb: &Aabb, transform: &Transform) -> Aabb {
    let center = transform.transform_point(Vec3::from(aabb.center));
    let half = Vec3::from(aabb.half_extents) * transform.scale.abs();
    let half = (Mat3::from_quat(transform.rotation).abs() * half).abs();
    Aabb::from_min_max(center - half, center + half)
}

pub fn create_skinned_mesh_data(
    commands: &mut Commands,
    material_handles: &mut CachedAssetHandles,
    skinned_mesh_inverse_bindposes_assets: &mut Assets<SkinnedMeshInverseBindposes>,
    model_handle: &Handle<ZenGinModel>,
    skeleton_parent: Entity,
    model: &ZenGinModel,
    animation_data: Option<&AnimationData>,
) -> Option<SkinnedMesh> {
    let is_skinned = model.sub_meshes.iter().any(|el| el.is_skinned);
    if !is_skinned {
        return None;
    }

    // Find node with name BIP01
    let base_pos_index = model
        .node_names
        .iter()
        .position(|el| el == "BIP01")
        .unwrap_or(0);

    let animation_data = Arc::new(animation_data.cloned().unwrap_or(AnimationData::default()));

    let frame_state = Arc::new(FrameState {
        start_frame: AtomicU32::new(0),
        end_frame: AtomicU32::new(1),
        mul_1000: AtomicU32::new(0),
        needs_update: AtomicBool::new(true),
        root_motion: AtomicBool::new(false),
        cancel_root_translation: AtomicBool::new(false),
        pose_offset: Mutex::new(Vec3::ZERO),
    });

    let add_animation = animation_data.is_good_animations();

    if add_animation {
        commands.entity(skeleton_parent).try_insert(AnimationState {
            frame_state: frame_state.clone(),
            fps: animation_data.fps,
            frames_num: animation_data.frames_num as usize,
            time_us: AtomicU32::new(0),
            movement: animation_data.root_movement(base_pos_index),
            base_pos_node_index: base_pos_index,
        });
    }

    let joint_entities: Vec<_> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(index, el)| {
            let mut ent_cmd = commands.spawn((AnimatedJoint, *el, Visibility::Inherited));

            if add_animation {
                ent_cmd.insert(BoneAnimationData {
                    skeleton: skeleton_parent,
                    node_index: index,
                    is_base_pos_bone: index == base_pos_index,
                    bone_index: animation_data.get_index_for_bone(index),
                    animation_data: animation_data.clone(),
                    frame_state: frame_state.clone(),
                    applied_pose_offset: Mutex::new(Vec3::ZERO),
                });
            }

            ent_cmd.id()
        })
        .collect();

    for (index, ent) in joint_entities.iter().enumerate() {
        let parent = model.parents[index];
        if parent < 0 {
            attach_child_or_despawn(commands, skeleton_parent, *ent);
            continue;
        }
        attach_child_or_despawn(commands, joint_entities[parent as usize], *ent);
    }

    let inverse_bindposes = material_handles.get_inverse_bindposes_handle(
        skinned_mesh_inverse_bindposes_assets,
        model,
        model_handle,
    );
    assert!(!model.inverse_bindposes.is_empty());
    assert!(!joint_entities.is_empty());
    assert_eq!(joint_entities.len(), model.inverse_bindposes.len());
    return Some(SkinnedMesh {
        inverse_bindposes,
        joints: joint_entities,
    });
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    #[test]
    fn texture_variation_replaces_the_model_variant_tag() {
        assert_eq!(
            texture_with_variation(
                "zengin://_WORK/DATA/TEXTURES/_COMPILED/GOB_BODY_V0-C.TEX",
                2
            ),
            "zengin://_WORK/DATA/TEXTURES/_COMPILED/GOB_BODY_V2-C.TEX"
        );
        assert_eq!(
            texture_with_variation(
                "zengin://_WORK/DATA/TEXTURES/_COMPILED/HUM_BODY_NAKED_V0_C0-C.TEX",
                9
            ),
            "zengin://_WORK/DATA/TEXTURES/_COMPILED/HUM_BODY_NAKED_V9_C0-C.TEX"
        );
        assert_eq!(
            texture_with_variation("zengin://_WORK/DATA/TEXTURES/_COMPILED/SKE_BODY-C.TEX", 1),
            "zengin://_WORK/DATA/TEXTURES/_COMPILED/SKE_BODY-C.TEX"
        );
    }

    #[test]
    fn transform_aabb_applies_translation_and_scale() {
        let aabb = Aabb::from_min_max(Vec3::ONE * -1.0, Vec3::ONE);
        let transformed = transform_aabb(
            &aabb,
            &Transform::from_xyz(10.0, 0.0, 0.0).with_scale(Vec3::splat(2.0)),
        );

        assert!((Vec3::from(transformed.min()) - Vec3::new(8.0, -2.0, -2.0)).length() < 1e-5);
        assert!((Vec3::from(transformed.max()) - Vec3::new(12.0, 2.0, 2.0)).length() < 1e-5);
    }

    #[test]
    fn transform_aabb_rotates_extents() {
        let aabb = Aabb::from_min_max(Vec3::new(-1.0, -2.0, -3.0), Vec3::new(1.0, 2.0, 3.0));
        let transformed = transform_aabb(
            &aabb,
            &Transform::from_rotation(Quat::from_rotation_y(FRAC_PI_2)),
        );

        assert!((Vec3::from(transformed.min()) - Vec3::new(-3.0, -2.0, -1.0)).length() < 1e-5);
        assert!((Vec3::from(transformed.max()) - Vec3::new(3.0, 2.0, 1.0)).length() < 1e-5);
    }
}
