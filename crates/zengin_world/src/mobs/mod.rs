//! Interactive mob registry and mesh attachment-point extraction.

use std::collections::HashMap;

use avian3d::prelude::{Collider, CollisionLayers};
use bevy::camera::primitives::Aabb;
use bevy::prelude::*;

use crate::GameChest;
use crate::GameMob;
use crate::GameNpc;
use crate::MobBase;
use crate::MobPose;
use crate::common::{animation_file_name, get_animation_path};
use crate::gameplay::game_time::GameTime;
use crate::interaction::selection::HitColliderOwner;
use crate::npc_actions::NpcItemUse;
use crate::npc_routines::AnimationFiles;
use crate::resources::CachedAssetHandles;
use crate::resources::{SELECTABLE, ZenGinModelComponent, ZenGinModelComponentLoaded};
use crate::sim_bridge::SimConnection;
use daedalus_typed::BS_ITEMINTERACT;

use crate::visual::model::ZenGinModel;
use crate::{AnimationController, AnimationData, AnimationEnds, animation_name_from_path};
use dev_util::perf_debug;
use zengin_protocol::StringCanon;
use zengin_protocol::{MobRoutine, MobSnapshot, SimControl};

mod colliders;
mod positions;
mod routines;

use colliders::add_mob_selection_colliders;
use positions::extract_mob_positions;
#[cfg(test)]
use positions::mob_positions;
pub use routines::mob_state_animation;
#[cfg(test)]
use routines::routine_state_at;
use routines::{
    advance_mob_state_transition, apply_mob_animations, apply_mob_routines, sync_npc_body_state,
    sync_script_mobs,
};

/// Lower bound of a mob selection collider half extent, in meters, so tiny
/// vobs stay selectable.
const MIN_MOB_COLLIDER_HALF_EXTENT: f32 = 0.2;

/// Time-of-day mob states registered by the world script, mirrored from the sim
/// at world load so applying them never needs the script mutex.
#[derive(Resource, Default)]
pub struct MobSchedule(pub Vec<MobRoutine>);

pub struct MobsPlugin;

impl Plugin for MobsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MobRegistry>();
        app.add_systems(
            Update,
            (
                index_added_mobs,
                unindex_removed_mobs,
                extract_mob_positions,
                release_despawned_mob_uses,
                sync_npc_body_state,
                apply_mob_routines,
                apply_mob_animations,
                advance_mob_state_transition,
                sync_script_mobs,
                add_mob_selection_colliders,
            ),
        );
    }
}

/// Runtime index of interactive mobs by their `AI_UseMob` scheme.
#[derive(Resource, Default, Debug)]
pub struct MobRegistry {
    by_scheme: HashMap<String, Vec<Entity>>,
}

impl MobRegistry {
    pub fn insert(&mut self, scheme: String, entity: Entity) {
        self.by_scheme.entry(scheme).or_default().push(entity);
    }

    pub fn remove_entity(&mut self, entity: Entity) {
        self.by_scheme.retain(|_, entities| {
            entities.retain(|mob| *mob != entity);
            !entities.is_empty()
        });
    }

    pub fn mobs(&self, scheme: &str) -> &[Entity] {
        self.by_scheme.get(scheme).map_or(&[], Vec::as_slice)
    }

    #[allow(dead_code)] // consumed by the mob use action
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[Entity])> {
        self.by_scheme
            .iter()
            .map(|(scheme, mobs)| (scheme.as_str(), mobs.as_slice()))
    }
}

/// Npc currently attached to a mob interaction point.
#[derive(Component, Debug, Clone)]
pub struct NpcMobUse {
    pub mob: Entity,
    pub scheme: StringCanon,
    /// Mob state the npc uses the mob in.
    pub state: i32,
    /// `FRONT`/`BACK` of the attachment point, if it has one.
    pub position_tag: Option<String>,
    /// Skeleton-local offset aligning the mob-relative pose animation with the
    /// entity standing at the `ZS_POS*` attachment point. During the entering
    /// transition it is applied only when that transition is authored in the
    /// anchored space.
    pub pose_offset: Vec3,
    /// Whether the skeleton must cancel the pose animation's horizontal root
    /// translation. Set for standing work poses, which keep the actor on its
    /// `ZS_POS*` stand point; `false` for seated/lying poses, which keep the
    /// pose root and anchor the body at the mob origin, and for
    /// non-interruptable mob use, whose root is authored body displacement.
    pub cancel_root_translation: bool,
}

/// Npc entity occupying a mob interaction point.
#[derive(Component, Debug, Clone, Copy)]
pub struct MobOccupant(pub Entity);

/// Model of a mob whose vob has `showVisual = false`. It is loaded only to
/// read its `ZS_POS*` attachment nodes and never turned into mesh entities.
#[derive(Component, Debug, Clone)]
pub struct MobHiddenModel(pub Handle<ZenGinModel>);

/// Animation currently applied to a mob for its state.
#[derive(Component, Debug, Clone)]
pub struct MobAnimation {
    /// Visual file stem, the `<STEM>` of the `<STEM>-S_S<n>.MAN` set.
    pub stem: String,
    /// State the animation handle of the model belongs to.
    pub state: i32,
}

/// Transition playing before the loop of `to` is queued.
#[derive(Component, Debug, Clone)]
struct MobStateTransition {
    /// Short animation name, e.g. `T_S1_2_S0`.
    expected: String,
    to: i32,
}

/// Registers freshly spawned mobs under their `AI_UseMob` scheme.
fn index_added_mobs(
    mut registry: ResMut<MobRegistry>,
    added: Query<(Entity, &MobPose), Added<GameMob>>,
) {
    let _perf = perf_debug!();
    for (entity, pose) in &added {
        registry.insert(pose.scheme.clone(), entity);
    }
}

/// Drops despawned mobs from the scheme index.
fn unindex_removed_mobs(
    mut registry: ResMut<MobRegistry>,
    mut removed: RemovedComponents<GameMob>,
) {
    let _perf = perf_debug!();
    for entity in removed.read() {
        registry.remove_entity(entity);
    }
}

/// Releases mob points held by despawned npcs.
fn release_despawned_mob_uses(
    mut commands: Commands,
    mut removed: RemovedComponents<NpcMobUse>,
    mobs: Query<(Entity, &MobOccupant)>,
) {
    let _perf = perf_debug!();
    for npc in removed.read() {
        for (mob, occupant) in &mobs {
            if occupant.0 == npc {
                commands.entity(mob).remove::<MobOccupant>();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mob_positions_keep_zs_pos_nodes_in_model_space() {
        let front = Transform::from_xyz(1.0, 2.0, 3.0);
        let model = ZenGinModel {
            node_names: vec!["BIP01".to_string(), "ZS_POS0_FRONT".to_string()],
            final_tr: vec![Transform::IDENTITY, front],
            ..Default::default()
        };

        let positions = mob_positions(&model);

        assert_eq!(positions.len(), 1);
        assert_eq!(positions[0].name, "ZS_POS0_FRONT");
        assert_eq!(positions[0].transform, front);
    }

    #[test]
    fn mob_positions_remove_the_hierarchy_root_translation() {
        let root = Vec3::new(0.0, 0.0, 0.75);
        let model = ZenGinModel {
            node_names: vec!["BIP01".to_string(), "ZS_POS0".to_string()],
            final_tr: vec![Transform::IDENTITY, Transform::from_xyz(0.0, 0.977, 0.824)],
            root_translation: root,
            has_skinned_meshes: true,
            ..Default::default()
        };

        let positions = mob_positions(&model);

        assert_eq!(positions.len(), 1);
        assert_eq!(
            positions[0].transform.translation,
            Vec3::new(0.0, 0.977, 0.074)
        );
    }

    #[test]
    fn mob_positions_remove_the_root_translation_without_rendered_meshes() {
        // The hidden `REPAIR_PLANK` only ships a textureless attachment, so the
        // model has no skinned meshes; the bind-pose offset must be removed all
        // the same, or the actor floats one root height above the ground.
        let root = Vec3::new(0.0, 1.336, 0.55);
        let model = ZenGinModel {
            node_names: vec!["ZM_BOOK1".to_string(), "ZS_POS0".to_string()],
            final_tr: vec![Transform::IDENTITY, Transform::from_xyz(0.0, 0.971, -0.021)],
            root_translation: root,
            ..Default::default()
        };

        let positions = mob_positions(&model);

        assert_eq!(positions.len(), 1);
        let expected = Vec3::new(0.0, 0.971 - 1.336, -0.021 - 0.55);
        assert!(
            (positions[0].transform.translation - expected).length() < 1e-5,
            "got {:?}, expected {expected:?}",
            positions[0].transform.translation
        );
    }

    #[test]
    fn routine_state_uses_the_last_entry_at_or_before_the_minute() {
        let routines = [routine(5, 0, 0), routine(0, 0, 1), routine(20, 0, 1)];

        assert_eq!(routine_state_at(&routines, "FIREPLACE", 4 * 60), Some(1));
        assert_eq!(routine_state_at(&routines, "FIREPLACE", 10 * 60), Some(0));
        assert_eq!(routine_state_at(&routines, "fireplace", 21 * 60), Some(1));
    }

    #[test]
    fn mob_visual_gets_a_selection_collider() {
        let mut app = App::new();
        app.add_systems(Update, add_mob_selection_colliders);
        let (mob_component, pose) = test_mob("DOOR", "door_nw_normal_01");
        let mob = app
            .world_mut()
            .spawn((
                mob_component,
                pose,
                MobBase::default(),
                Aabb::from_min_max(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)),
                ZenGinModelComponentLoaded::default(),
            ))
            .id();

        app.update();

        let children = app.world().get::<Children>(mob).expect("collider child");
        assert_eq!(children.len(), 1);
        let collider = children[0];
        assert!(app.world().get::<Collider>(collider).is_some());
        // Selection resolves a collider hit back to the entity it belongs to.
        let owner = app
            .world()
            .get::<HitColliderOwner>(collider)
            .expect("collider owner");
        assert_eq!(owner.owner, mob);
    }

    fn test_mob(scheme: &str, stem: &str) -> (GameMob, MobPose) {
        (
            GameMob {
                use_with_item: String::new(),
                on_state_func: String::new(),
                condition_func: String::new(),
                rewind: false,
                trigger_target: String::new(),
                trigger_fired: false,
                auto_end: false,
            },
            MobPose {
                scheme: scheme.to_string(),
                visual_stem: stem.to_string(),
                state_num: 1,
                ..default()
            },
        )
    }

    fn routine(hour: i32, minute: i32, state: i32) -> MobRoutine {
        MobRoutine {
            hour,
            minute,
            mob: "FIREPLACE".to_string(),
            state,
        }
    }
}
