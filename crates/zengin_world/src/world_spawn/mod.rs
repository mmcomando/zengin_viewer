//! Spawn messages for the entities produced by the world Zen load: the world
//! mesh, static vob models, mob vobs (interactive and containers) and movers.
//! The loader resolves one [`VobPrototype`] per spawnable vob and keeps them in
//! [`VobPrototypes`]; the systems here turn a prototype into ECS entities.

use std::collections::{BTreeMap, HashMap};

use avian3d::prelude::*;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::GameScriptReadyMarker;
use crate::messages::SpawnItem;
use crate::mobs::{MobAnimation, MobHiddenModel, mob_state_animation};
use crate::movers::GameMover;
use crate::npc_routines::AnimationFiles;
use crate::resources::{CachedAssetHandles, SELECTABLE, ZenGinModelComponent};
use crate::save::format::SavedObject;
use crate::sim_bridge::ScriptChangesApplied;
use crate::visual::model::ZenGinModel;
use crate::{GameChest, GameMob, MobBase, MobPose};
use crate::{StaticMesh, WorldMesh};
use dev_util::ResidencyHandle;
use dev_util::external_messages::{ExternalMessageAppExt, ExternalMessageSender};
use dev_util::perf_debug;
use zen_kit_rs::misc::MoverBehavior;
use zengin_protocol::{InstanceId, ItemSymbolId};

use std::collections::VecDeque;
use std::f32::consts::PI;

use crate::PlayerCharacter;
use crate::change_level::ChangeLevelTriggers;
use crate::common::get_full_texture_path;
use crate::gameplay::character::{
    CharacterCollisions, CharacterController, CharacterMovementSettings, GroundDetection,
    PLAYER_MODEL_ROOT_TO_CAPSULE_CENTER,
};
use crate::gameplay::game_time::GameTime;
use crate::gameplay::objects::NpcModel;

use crate::loaders::asset_paths::{
    mesh_body_path, mesh_model_path, normalize_mesh_name, resolve_stand_animation,
};
use crate::messages::SpawnNpc;
use crate::movers::PendingWorldStartTriggers;
use crate::npc_routines::{NpcRoutineSchedule, RoutineEntry, WayPoints};
use crate::resources::NamedModels;
use crate::save::format::{SaveGame, SavedChest, SavedNpc, SavedObjectBuilder};
use crate::visual::world::load_zengin_world_data;
use crate::waypoint_graph::{Spots, WaypointGraph, spawn_waypoint_entities};
use crate::{DisplayName, GameItem, GameNpc, MusicZones, NpcOverlay, NpcScriptStats, ZenginVfs};
use crate::{NpcAnimations, PlayerMeleeCombo};
use dev_util::warn_once;
use input_core::Options;
use zengin_protocol::StringCanon;

mod spawn;
mod systems;
mod world_visual;

pub(crate) use world_visual::{
    DecalMaterialKey, WorldVisual, WorldVisualAssets, WorldVisualPlugin, WorldVisualSpawner,
    WorldVisualTemplates,
};

pub(crate) use spawn::SpawnPlayer;
pub use spawn::{
    CurrentWorld, NpcSpawnNameFilter, PendingWorldSpawns, SpawnWorld, load_world_prototypes,
    spawn_debug_decal,
};
pub(crate) use spawn::{
    request_item_spawns, request_npc_spawns, send_player_spawn_request, spawn_from_saved_objects,
    spawn_item_entities, spawn_npc_entities, spawn_player_entities, spawn_world,
};
#[cfg(test)]
use spawn::{saved_object_from_prototype, saved_object_transform, send_saved_prototype};
use systems::{
    spawn_mobs, spawn_movers, spawn_static_models, spawn_world_mesh, sync_script_containers,
};

pub struct WorldSpawnPlugin;

impl Plugin for WorldSpawnPlugin {
    fn build(&self, app: &mut App) {
        let messages = WorldSpawnMessages {
            world_mesh: app.add_external_message::<SpawnWorldMesh>(),
            static_models: app.add_external_message::<SpawnStaticModel>(),
            mobs: app.add_external_message::<SpawnMob>(),
            movers: app.add_external_message::<SpawnMover>(),
            items: app.add_external_message::<SpawnItem>(),
            objects: app.add_external_message::<SpawnFromSavedObject>(),
        };
        app.insert_resource(messages);
        app.init_resource::<SpawnPositionFilter>();
        app.init_resource::<VobPrototypes>();
        app.init_resource::<ItemSymbolIds>();
        app.init_resource::<ItemTypeVisuals>();
        app.init_resource::<MobFocusNames>();
        app.init_resource::<WorldMenuText>();
        app.init_resource::<crate::npc_actions::MobBodyStates>();
        app.init_resource::<spawn::PendingItemSpawns>();
        app.init_resource::<spawn::PendingNpcSpawns>();
        app.init_resource::<spawn::PendingPlayerSpawns>();
        app.init_resource::<spawn::PendingWorldLoad>();
        app.add_systems(
            Update,
            spawn::apply_world_loaded
                .after(ScriptChangesApplied)
                .run_if(resource_exists::<GameScriptReadyMarker>),
        );
        app.add_systems(
            Update,
            (
                spawn_world_mesh,
                spawn_static_models,
                spawn_mobs,
                sync_script_containers,
                spawn_movers,
            )
                .chain()
                .after(ScriptChangesApplied)
                .run_if(resource_exists::<GameScriptReadyMarker>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
    }
}

/// World mesh geometry of the freshly loaded world.
#[derive(Debug, Message)]
pub struct SpawnWorldMesh {
    pub model: ZenGinModel,
}

/// Static vob visual placed at its world transform.
#[derive(Debug, Default, Clone, Message)]
pub struct SpawnStaticModel {
    /// Index of the vob in the ZEN archive.
    pub vob_id: u32,
    pub tr: Transform,
    pub archetype: String,
    pub collides: bool,
    /// Bounding radius in meters from the vob definition.
    pub radius: f32,
    /// Set when the object is restored by the residency manager.
    pub residency: Option<ResidencyHandle>,
}

/// Mob vob placed at its world transform, interactive or a container.
#[derive(Debug, Clone, Message)]
pub struct SpawnMob {
    /// Fields shared by every `oCMob` vob.
    pub base: MobBase,
    pub tr: Transform,
    /// Mesh asset path, empty when the vob has no visual.
    pub archetype: String,
    /// The vob has `showVisual = false`: load the model only for its `ZS_POS*`
    /// attachment nodes, without rendering it.
    pub visual_hidden: bool,
    pub collides: bool,
    /// Bounding radius in meters from the vob definition.
    pub radius: f32,
    /// `AI_UseMob` / player animation scheme derived from the visual stem.
    pub scheme: String,
    /// Visual file stem, the `<STEM>` of the vob's own animation set.
    pub visual_stem: String,
    /// Number of interaction states (`stateNum`).
    pub state_num: i32,
    pub kind: MobSpawnKind,
    /// Set when the object is restored by the residency manager.
    pub residency: Option<ResidencyHandle>,
}

/// Kind-specific data of a spawned mob vob.
#[derive(Debug, Clone)]
pub enum MobSpawnKind {
    /// `oCMobInter` family, driven by `AI_UseMob`.
    Interactive(InteractiveSpawn),
    /// `oCMobContainer` with its remaining loot.
    Container(ContainerSpawn),
}

/// Interaction data of an `oCMobInter` vob.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Default, Clone)]
pub struct InteractiveSpawn {
    /// Script item instance required to use the mob, empty when none.
    pub use_with_item: String,
    /// Script function called when the mob changes state, empty when none.
    pub on_state_func: String,
    /// Script condition gating use of the mob, empty when none.
    pub condition_func: String,
    pub rewind: bool,
    /// Script name of the vob notified (`triggerTarget`) when the mob is used.
    pub trigger_target: String,
    /// Switch-like vob: using it toggles the state and ends automatically.
    pub auto_end: bool,
    /// Door: the player uses it from where they stand instead of snapping to
    /// the attachment point.
    pub no_move: bool,
}

/// Loot and lock data of an `oCMobContainer` vob.
#[derive(Debug, Default, Clone)]
pub struct ContainerSpawn {
    pub items: Vec<(ItemSymbolId, i32)>,
    pub locked: bool,
    /// Script instance name of the unlocking item.
    pub key: String,
    /// `R`/`L` per lockpick step, empty when the lock cannot be picked.
    pub pick_string: String,
    /// Restored from a save, `false` for a fresh chest.
    pub cracked: bool,
}

/// Moving trigger vob (`zCMover`).
#[derive(Debug, Clone, Message)]
pub struct SpawnMover {
    /// Index of the vob in the ZEN archive.
    pub vob_id: u32,
    pub tr: Transform,
    /// Mesh asset path, empty when the vob has no visual.
    pub archetype: String,
    pub collides: bool,
    /// Vob name the trigger events are addressed to.
    pub name: String,
    /// Absolute keyframe poses, keyframe 0 first.
    pub keyframes: Vec<Transform>,
    /// Movement speed in meters per second.
    pub speed: f32,
    pub start_enabled: bool,
    /// `zCMover.moverBehavior`, decides the reaction to a trigger.
    pub behavior: MoverBehavior,
}

/// Bounding radius in meters assumed when an object's size is unavailable
/// before its entity loads.
pub(crate) const RESIDENCY_FALLBACK_RADIUS: f32 = 1.0;
/// Bounding radius in meters assumed for particle effects and PFX controllers.
pub(crate) const PARTICLE_RESIDENCY_RADIUS: f32 = 1.0;

/// Queue handles the world load uses to spawn its entities.
#[derive(Resource)]
pub struct WorldSpawnMessages {
    pub world_mesh: ExternalMessageSender<SpawnWorldMesh>,
    pub static_models: ExternalMessageSender<SpawnStaticModel>,
    pub mobs: ExternalMessageSender<SpawnMob>,
    pub movers: ExternalMessageSender<SpawnMover>,
    pub items: ExternalMessageSender<SpawnItem>,
    pub objects: ExternalMessageSender<SpawnFromSavedObject>,
}

impl WorldSpawnMessages {
    /// Drops the spawns a world load queued but the pump has not forwarded yet.
    pub fn clear(&self) {
        self.world_mesh.clear();
        self.static_models.clear();
        self.mobs.clear();
        self.movers.clear();
        self.items.clear();
        self.objects.clear();
    }
}

/// Requests spawning the entities described by a [`SavedObject`]. World load,
/// script inserts and runtime spawns all go through this message.
#[derive(Message, Debug, Clone)]
pub struct SpawnFromSavedObject {
    pub object: SavedObject,
    /// Set when the object is restored by the residency manager.
    pub residency: Option<ResidencyHandle>,
}

/// Pre-resolved spawn data of one world vob. Re-spawning it needs only its
/// archive id instead of the full descriptor.
#[derive(Debug, Clone)]
pub enum VobPrototype {
    Static(SpawnStaticModel),
    Mob(SpawnMob),
    Mover(SpawnMover),
    Item(SpawnItem),
}

/// Item instance symbol ids the ZEN loader resolves item vobs with. Computed
/// once when the game script loads, so the world load never locks the script
/// for them.
#[derive(Resource, Default, Debug)]
pub struct ItemSymbolIds(pub HashMap<String, ItemSymbolId>);

/// Item type visuals published by the sim at world load, keyed by symbol name
/// and by materialized item type object. Lets the held-item systems resolve
/// visuals without the script mutex.
#[derive(Resource, Default, Debug)]
pub struct ItemTypeVisuals {
    pub by_name: HashMap<String, InstanceId>,
    pub by_object: HashMap<InstanceId, String>,
}

/// Focus display names resolved by the sim at world load, keyed by raw focus.
#[derive(Resource, Default, Debug)]
pub struct MobFocusNames(pub HashMap<String, String>);

/// Menu text arrays read from the script at world load, used by the status
/// screen without the script mutex.
#[derive(Resource, Default, Debug, Clone)]
pub struct WorldMenuText {
    pub guilds: Vec<String>,
    pub talent_titles: Vec<String>,
    pub talent_skills: Vec<String>,
}

/// Mirrors the world facts a script run publishes into the ECS resources that
/// gameplay reads without the script lock. Shared by the sim world-load reply
/// and the debug `RunWorldScripts` command so both paths agree.
pub fn publish_world_facts(
    commands: &mut Commands,
    mob_routines: &[zengin_protocol::MobRoutine],
    item_visuals: &[zengin_protocol::ItemVisual],
    mob_body_states: &[zengin_protocol::MobBodyState],
) {
    commands.insert_resource(crate::mobs::MobSchedule(mob_routines.to_vec()));
    commands.insert_resource(ItemTypeVisuals {
        by_name: item_visuals
            .iter()
            .map(|item| (item.name.clone(), item.object))
            .collect(),
        by_object: item_visuals
            .iter()
            .map(|item| (item.object, item.visual.clone()))
            .collect(),
    });
    commands.insert_resource(crate::npc_actions::MobBodyStates(
        mob_body_states
            .iter()
            .map(|body| (body.scheme.clone(), body.state))
            .collect(),
    ));
}

/// Spawn prototypes of the currently loaded world, keyed by the vob id in the
/// ZEN archive.
#[derive(Resource, Debug, Default)]
pub struct VobPrototypes {
    by_id: BTreeMap<u32, VobPrototype>,
    names: HashMap<String, u32>,
}

impl VobPrototypes {
    pub fn new(by_id: BTreeMap<u32, VobPrototype>, names: HashMap<String, u32>) -> Self {
        Self { by_id, names }
    }

    pub fn get(&self, vob_id: u32) -> Option<&VobPrototype> {
        self.by_id.get(&vob_id)
    }

    pub fn id_by_name(&self, name: &str) -> Option<u32> {
        self.names.get(&name.to_lowercase()).copied()
    }

    /// Archive id of the first prototype whose visual model (archetype file
    /// stem) matches `visual`, for the unnamed world vobs.
    pub fn id_by_visual(&self, visual: &str) -> Option<u32> {
        self.by_id.iter().find_map(|(id, prototype)| {
            let archetype = match prototype {
                VobPrototype::Static(spawn) => &spawn.archetype,
                VobPrototype::Mob(spawn) => &spawn.archetype,
                VobPrototype::Mover(spawn) => &spawn.archetype,
                VobPrototype::Item(_) => return None,
            };
            let stem = std::path::Path::new(archetype).file_stem()?.to_str()?;
            stem.eq_ignore_ascii_case(visual).then_some(*id)
        })
    }

    pub fn values(&self) -> impl Iterator<Item = &VobPrototype> {
        self.by_id.values()
    }

    /// Distinct non-empty focus names of the world's interactive mobs.
    pub fn mob_focus_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for prototype in self.by_id.values() {
            let VobPrototype::Mob(spawn) = prototype else {
                continue;
            };
            let focus = spawn.base.focus_name.as_str();
            if focus.is_empty() || names.iter().any(|name| name == focus) {
                continue;
            }
            names.push(focus.to_string());
        }
        names
    }
}

/// Circle in world space (meters) used by [`SpawnPositionFilter`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SpawnPoint {
    pub center: Vec3,
    /// Radius in world units.
    pub radius: f32,
}

/// Restricts world content to the union of [`SpawnPoint`] circles. An empty
/// list allows every position.
#[derive(Resource, Default)]
pub struct SpawnPositionFilter(Vec<SpawnPoint>);

impl SpawnPositionFilter {
    pub fn add(&mut self, points: &[SpawnPoint]) {
        self.0.extend_from_slice(points);
    }

    pub fn allows(&self, position: Vec3) -> bool {
        if self.0.is_empty() {
            return true;
        }
        self.0
            .iter()
            .any(|point| position.distance_squared(point.center) <= point.radius * point.radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(center: Vec3, radius: f32) -> SpawnPoint {
        SpawnPoint { center, radius }
    }

    fn static_model(archetype: &str) -> SpawnStaticModel {
        SpawnStaticModel {
            vob_id: 1,
            tr: Transform::from_xyz(1.0, 2.0, 3.0),
            archetype: archetype.to_string(),
            collides: true,
            radius: 1.0,
            residency: None,
        }
    }

    #[test]
    fn prototypes_are_keyed_by_vob_id() {
        let prototypes = VobPrototypes::new(
            BTreeMap::from([
                (7, VobPrototype::Static(static_model("a"))),
                (
                    9,
                    VobPrototype::Item(SpawnItem {
                        instance_id: InstanceId::new(1).expect("instance id"),
                        transform: None,
                        residency: None,
                    }),
                ),
            ]),
            HashMap::new(),
        );

        assert!(matches!(prototypes.get(7), Some(VobPrototype::Static(_))));
        assert!(matches!(prototypes.get(9), Some(VobPrototype::Item(_))));
        assert!(prototypes.get(8).is_none());
    }

    #[test]
    fn empty_filter_allows_every_position() {
        let filter = SpawnPositionFilter::default();
        assert!(filter.allows(Vec3::new(1000.0, 0.0, 0.0)));
    }

    #[test]
    fn position_inside_any_point_is_allowed() {
        let mut filter = SpawnPositionFilter::default();
        filter.add(&[
            point(Vec3::ZERO, 10.0),
            point(Vec3::new(100.0, 0.0, 0.0), 5.0),
        ]);

        assert!(filter.allows(Vec3::new(3.0, 0.0, 0.0)));
        assert!(filter.allows(Vec3::new(100.0, 0.0, 0.0)));
        assert!(filter.allows(Vec3::new(95.0, 0.0, 0.0)));
        assert!(!filter.allows(Vec3::new(50.0, 0.0, 0.0)));
    }

    #[test]
    fn added_points_accumulate() {
        let mut filter = SpawnPositionFilter::default();
        filter.add(&[point(Vec3::ZERO, 10.0)]);
        filter.add(&[point(Vec3::new(100.0, 0.0, 0.0), 10.0)]);

        assert!(filter.allows(Vec3::new(100.0, 0.0, 0.0)));
    }

    use std::collections::HashMap;

    use super::spawn::send_or_store_object;
    use crate::MobBase;
    use crate::gameplay::residency::ResidencyCache;
    use crate::messages::SpawnItem;
    use crate::save::format::{SavedChest, SavedObject, SavedObjectBuilder, SavedSpawnAtPlace};
    use crate::{InstanceId, ItemSymbolId};
    use dev_util::{ResidencyConfig, ResidencyManager, TierConfig};

    fn residency_manager() -> ResidencyManager {
        ResidencyManager::new(ResidencyConfig {
            despawn_significance: 10.0,
            spawn_significance: 9.0,
            tier_hysteresis: 0.0,
            tiers: vec![TierConfig {
                max_significance: f32::INFINITY,
                period_frames: 1,
            }],
        })
    }

    #[test]
    fn far_world_load_objects_start_stored() {
        let spawns = empty_world_spawns();
        let mut manager = residency_manager();
        let mut cache = ResidencyCache::default();
        let transform = Transform::from_xyz(100.0, 0.0, 0.0);

        send_or_store_object(
            &mut manager,
            &mut cache,
            &spawns,
            saved_object(transform),
            transform,
            Vec3::ZERO,
        );

        assert_eq!(manager.len(), 1);
        assert!(spawns.objects.take().is_empty());
        assert_eq!(cache.objects_with_handles().count(), 1);
    }

    #[test]
    fn near_world_load_objects_use_the_normal_spawn_path() {
        let spawns = empty_world_spawns();
        let mut manager = residency_manager();
        let mut cache = ResidencyCache::default();
        let transform = Transform::from_xyz(1.0, 0.0, 0.0);

        send_or_store_object(
            &mut manager,
            &mut cache,
            &spawns,
            saved_object(transform),
            transform,
            Vec3::ZERO,
        );

        assert!(manager.is_empty());
        assert_eq!(spawns.objects.take().len(), 1);
        assert_eq!(cache.objects_with_handles().count(), 0);
    }

    #[test]
    fn empty_filter_allows_every_npc() {
        let filter = NpcSpawnNameFilter::default();
        assert!(filter.allows("vlk_449_lares", Some("Lares")));
    }

    #[test]
    fn filter_matches_symbol_or_display_name_substring() {
        let filter = filter_with(&["lares"]);
        assert!(filter.allows("vlk_449_lares", None));
        assert!(filter.allows("other", Some("Lares")));
        assert!(!filter.allows("vlk_449_milten", Some("Milten")));
    }

    #[test]
    fn added_filters_accumulate() {
        let mut filter = NpcSpawnNameFilter::default();
        filter.add(&["lares".to_string()]);
        filter.add(&["milten".to_string()]);
        assert!(filter.allows("vlk_449_lares", None));
        assert!(filter.allows("vlk_449_milten", None));
        assert!(!filter.allows("vlk_449_diego", None));
    }

    #[test]
    fn matching_is_case_insensitive() {
        let filter = filter_with(&["LaReS"]);
        assert!(filter.allows("vlk_449_lares", None));
        assert!(filter.allows("other", Some("Lares")));
    }

    fn filter_with(names: &[&str]) -> NpcSpawnNameFilter {
        let mut filter = NpcSpawnNameFilter::default();
        let names: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
        filter.add(&names);
        filter
    }

    fn saved_object(transform: Transform) -> SavedObject {
        SavedObjectBuilder::new(transform).build()
    }

    fn empty_world_spawns() -> WorldSpawnMessages {
        WorldSpawnMessages {
            world_mesh: default(),
            static_models: default(),
            mobs: default(),
            movers: default(),
            items: default(),
            objects: default(),
        }
    }

    #[test]
    fn saved_object_uses_spawn_at_place_over_transform() {
        let way_points = WayPoints {
            points: HashMap::from([("WP".to_string(), Transform::from_xyz(1.0, 2.0, 3.0))]),
        };
        let spots = Spots::default();
        let transform = Transform::from_xyz(9.0, 9.0, 9.0);
        let mut object = saved_object(transform);

        assert_eq!(
            saved_object_transform(&object, &way_points, &spots),
            Some(transform)
        );

        object.spawn_at_place = Some(SavedSpawnAtPlace {
            place: "WP".to_string(),
        });
        assert_eq!(
            saved_object_transform(&object, &way_points, &spots),
            Some(Transform::from_xyz(1.0, 2.0, 3.0))
        );

        object.spawn_at_place = Some(SavedSpawnAtPlace {
            place: "MISSING".to_string(),
        });
        assert!(saved_object_transform(&object, &way_points, &spots).is_none());
    }

    #[test]
    fn prototype_plan_matches_component_payloads() {
        let static_proto = VobPrototype::Static(SpawnStaticModel {
            vob_id: 4,
            tr: Transform::from_xyz(1.0, 2.0, 3.0),
            archetype: "mesh".to_string(),
            collides: true,
            radius: 1.0,
            residency: None,
        });
        let object = saved_object_from_prototype(&static_proto).expect("static plan");
        assert_eq!(object.transform, Transform::from_xyz(1.0, 2.0, 3.0));
        assert_eq!(object.mob_base.as_ref().map(|base| base.vob_id), Some(4));
        assert!(object.static_object.is_some());
        assert!(object.chest.is_none());

        let item = ItemSymbolId::new(3).expect("item id");
        let container = VobPrototype::Mob(SpawnMob {
            base: MobBase {
                vob_id: 7,
                vob_name: "CHEST".to_string(),
                focus_name: String::new(),
            },
            tr: Transform::IDENTITY,
            archetype: String::new(),
            visual_hidden: false,
            collides: false,
            radius: 1.0,
            scheme: "CHEST".to_string(),
            visual_stem: String::new(),
            state_num: 1,
            kind: MobSpawnKind::Container(ContainerSpawn {
                items: vec![(item, 2)],
                locked: true,
                key: "KEY".to_string(),
                pick_string: "LR".to_string(),
                cracked: false,
            }),
            residency: None,
        });
        let object = saved_object_from_prototype(&container).expect("chest plan");
        assert!(object.static_object.is_none());
        assert_eq!(object.mob_base.as_ref().map(|base| base.vob_id), Some(7));
        let chest = object.chest.as_ref().expect("chest payload");
        assert!(chest.locked);
        assert_eq!(chest.items, vec![(item, 2)]);
        assert!(!chest.cracked);
    }

    #[test]
    fn item_prototype_without_transform_is_not_planned() {
        let item = InstanceId::new(3).expect("item id");
        let prototype = VobPrototype::Item(SpawnItem {
            instance_id: item,
            transform: None,
            residency: None,
        });
        assert!(saved_object_from_prototype(&prototype).is_none());
    }

    #[test]
    fn saved_chest_overrides_container_prototype_state() {
        let spawns = empty_world_spawns();
        let prototype = VobPrototype::Mob(SpawnMob {
            base: MobBase {
                vob_id: 7,
                vob_name: "CHEST".to_string(),
                focus_name: String::new(),
            },
            tr: Transform::IDENTITY,
            archetype: String::new(),
            visual_hidden: false,
            collides: true,
            radius: 1.0,
            scheme: "CHEST".to_string(),
            visual_stem: String::new(),
            state_num: 1,
            kind: MobSpawnKind::Container(ContainerSpawn {
                items: Vec::new(),
                locked: true,
                key: "KEY".to_string(),
                pick_string: "LR".to_string(),
                cracked: false,
            }),
            residency: None,
        });
        let item = ItemSymbolId::new(3).expect("item id");
        let chest = SavedChest {
            locked: false,
            items: vec![(item, 2)],
            cracked: true,
        };

        let transform = Transform::from_xyz(1.0, 2.0, 3.0);
        send_saved_prototype(&spawns, &prototype, Some(&chest), transform, None);

        let mobs = spawns.mobs.take();
        assert_eq!(mobs.len(), 1);
        assert_eq!(mobs[0].tr, transform);
        let MobSpawnKind::Container(container) = &mobs[0].kind else {
            panic!("expected a container prototype");
        };
        assert!(!container.locked);
        assert!(container.cracked);
        assert_eq!(container.items, vec![(item, 2)]);
    }
}
