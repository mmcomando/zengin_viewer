//! World entity residency: manages which far-away world entities exist.
//!
//! Every managed entity carries [`StreamingProxy`]. The manager despawns an
//! entity when its significance exceeds the despawn threshold, using
//! [`SavedObject`] as the storage format, and recreates it from that object when
//! it becomes significant again.

use std::collections::HashMap;

use bevy::camera::primitives::Aabb;
use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use dev_util::{
    ResidencyConfig, ResidencyHandle, ResidencyManager, ResidencyRequest, ResidencySet,
    ResidencyState, RoughPositionXZ, StreamingProxy, TierConfig, ViewpointPosition, tick_residency,
};

use crate::AppState;
use crate::movers::{MoverInstance, MoverManager};
use crate::save::format::SavedObject;
use crate::world_spawn::SpawnFromSavedObject;
use crate::{
    GameChest, GameItem, GameNpc, MobBase, NpcCorpseMarker, NpcOverlay, PlayerCharacter,
    ResidencyBoost, ResidencyMovingMarker, StaticMesh, WorldVisualId,
};

pub(crate) struct ResidencyPlugin;

impl Plugin for ResidencyPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ResidencyManager::new(residency_config()));
        app.init_resource::<ViewpointPosition>();
        app.init_resource::<LoadSpawnViewpoint>();
        app.init_resource::<ResidencyCache>();
        app.init_resource::<EntityResidencyHandles>();
        app.configure_sets(
            Update,
            (ResidencySet::UpdatePositions, ResidencySet::Tick).chain(),
        );
        app.add_systems(
            Update,
            (
                sync_added_proxies.before(ResidencySet::Tick),
                sync_radius.before(ResidencySet::Tick),
                sync_residency_boost.before(ResidencySet::Tick),
                cleanup_despawned_entities.before(ResidencySet::Tick),
                unmanage_corpses.before(ResidencySet::Tick),
                update_and_sync_moving_positions.in_set(ResidencySet::UpdatePositions),
            )
                .run_if(world_active),
        );
        app.add_systems(
            Update,
            update_viewpoint
                .before(ResidencySet::Tick)
                .run_if(world_active),
        );
        app.add_systems(
            Update,
            (
                tick_residency.in_set(ResidencySet::Tick),
                apply_residency_requests.after(ResidencySet::Tick),
            )
                .run_if(in_state(AppState::InGame)),
        );
    }
}

/// Saved objects of entities the residency manager despawned, and of entities
/// whose spawn has not completed yet.
#[derive(Resource, Default)]
pub(crate) struct ResidencyCache(pub(crate) HashMap<ResidencyHandle, SavedObject>);

#[derive(SystemParam)]
pub(crate) struct ResidencySpawnParams<'w> {
    pub(crate) manager: ResMut<'w, ResidencyManager>,
    pub(crate) cache: ResMut<'w, ResidencyCache>,
    pub(crate) viewpoint: Res<'w, ViewpointPosition>,
    pub(crate) load_viewpoint: Res<'w, LoadSpawnViewpoint>,
    pub(crate) position_filter: Res<'w, crate::SpawnPositionFilter>,
}

/// Registration viewpoint during a world load, when the player/camera may not
/// exist yet.
#[derive(Resource, Default)]
pub(crate) enum LoadSpawnViewpoint {
    #[default]
    Current,
    /// `None` records that no load origin exists, so spawns are present.
    Load { origin: Option<ViewpointPosition> },
}

/// Outcome of registering a saved object before its entity exists. `Stored`
/// still exposes the handle, so state that outlives the entity (movers) can
/// keep tracking its position.
pub(crate) enum RegisteredSpawn {
    Spawn(ResidencyHandle),
    Stored(ResidencyHandle),
    Rejected,
}

/// Registers `object` with the residency manager and keeps it cached until its
/// entity appears or it is stored.
pub(crate) fn register_saved_object(
    manager: &mut ResidencyManager,
    cache: &mut ResidencyCache,
    mut object: SavedObject,
    position: RoughPositionXZ,
    radius: f32,
    boost: f32,
    viewpoint: Option<RoughPositionXZ>,
) -> RegisteredSpawn {
    let Some(registration) = manager.register(position, radius, boost, viewpoint) else {
        warn!("Invalid residency bounds radius({radius}) boost({boost}) for saved object");
        return RegisteredSpawn::Rejected;
    };
    object.radius = Some(radius);
    object.residency_boost = Some(boost);
    cache.0.insert(registration.handle, object);
    match registration.state {
        ResidencyState::Present => RegisteredSpawn::Spawn(registration.handle),
        ResidencyState::Stored => RegisteredSpawn::Stored(registration.handle),
    }
}

/// Removes a registered handle and its cached object after a spawn failure.
pub(crate) fn abort_registered_spawn(
    manager: &mut ResidencyManager,
    cache: &mut ResidencyCache,
    handle: ResidencyHandle,
) {
    manager.remove(handle);
    cache.0.remove(&handle);
}

impl ResidencyCache {
    /// Stored objects paired with their handle, so callers can skip entries
    /// whose entity already exists.
    pub(crate) fn objects_with_handles(
        &self,
    ) -> impl Iterator<Item = (ResidencyHandle, &SavedObject)> {
        self.0.iter().map(|(handle, object)| (*handle, object))
    }
}

/// Handle of every entity that currently carries a [`StreamingProxy`].
#[derive(Resource, Default)]
pub(crate) struct EntityResidencyHandles(pub(crate) EntityHashMap<ResidencyHandle>);

/// Marks entities whose [`StreamingProxy`] has been registered with the manager.
/// The added-proxy query then only matches newly spawned archetypes instead of
/// scanning every managed entity each frame.
#[derive(Component)]
struct StreamingProxySynced;

/// Marks entities whose AABB-based radius has been sent to the manager, keeping
/// the radius query off the static world entities each frame.
#[derive(Component)]
struct ResidencyRadiusSynced;

pub(crate) const RESIDENCY_DESPAWN_SIGNIFICANCE: f32 = 250.0;
pub(crate) const RESIDENCY_SPAWN_SIGNIFICANCE: f32 = RESIDENCY_DESPAWN_SIGNIFICANCE - 20.0;

fn residency_config() -> ResidencyConfig {
    let despawn_significance = RESIDENCY_DESPAWN_SIGNIFICANCE;
    let spawn_significance = RESIDENCY_SPAWN_SIGNIFICANCE;

    ResidencyConfig {
        despawn_significance,
        spawn_significance,
        tier_hysteresis: 0.05,
        tiers: vec![
            // Low significance (near or large), reaching the despawn threshold
            // needs a large significance change, so poll it less often.
            TierConfig {
                max_significance: despawn_significance * 0.5,
                period_frames: 64,
            },
            // Approaching the spawn threshold: poll it more often than the lowest tier.
            TierConfig {
                max_significance: despawn_significance * 0.8,
                period_frames: 32,
            },
            // Contains the spawn/despawn hysteresis window, so this tier sees
            // the most spawn/despawn decisions and is polled most often.
            TierConfig {
                max_significance: despawn_significance * 1.2,
                period_frames: 16,
            },
            // Already beyond the despawn threshold.
            TierConfig {
                max_significance: despawn_significance * 2.0,
                period_frames: 128,
            },
            // Far beyond the despawn threshold, poll it least often.
            TierConfig {
                max_significance: f32::INFINITY,
                period_frames: 256,
            },
        ],
    }
}

fn world_active(state: Res<State<AppState>>) -> bool {
    matches!(state.get(), AppState::LoadScreen | AppState::InGame)
}

/// Refreshes positions only for entities whose transform can change after spawn.
/// Static world entities keep the position registered at spawn.
#[allow(clippy::type_complexity)]
fn update_and_sync_moving_positions(
    mut query: Query<
        (&StreamingProxy, &Transform, &mut RoughPositionXZ),
        (
            With<ResidencyMovingMarker>,
            Or<(Changed<Transform>, Added<StreamingProxy>)>,
        ),
    >,
    mut manager: ResMut<ResidencyManager>,
) {
    let _perf = dev_util::perf_debug!();
    for (proxy, transform, mut position) in &mut query {
        let next = RoughPositionXZ::from_world(transform.translation);
        if *position == next {
            continue;
        }
        *position = next;
        manager.set_position(proxy.handle, next);
    }
}

fn sync_added_proxies(
    mut commands: Commands,
    mut manager: ResMut<ResidencyManager>,
    mut cache: ResMut<ResidencyCache>,
    mut handles: ResMut<EntityResidencyHandles>,
    added: Query<(Entity, &StreamingProxy, &RoughPositionXZ), Without<StreamingProxySynced>>,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, proxy, position) in &added {
        commands.entity(entity).try_insert(StreamingProxySynced);
        handles.0.insert(entity, proxy.handle);
        match manager.state(proxy.handle) {
            // The entity exists, so it replaces its cached object.
            Some(ResidencyState::Present) => {
                if manager.position(proxy.handle) != Some(*position) {
                    manager.set_position(proxy.handle, *position);
                }
                cache.0.remove(&proxy.handle);
            }
            // A despawn overtook the spawn; the object stays stored.
            Some(ResidencyState::Stored) => {
                commands.entity(entity).try_despawn();
            }
            None => {
                warn!(
                    "Spawned entity with unknown residency handle {:?}",
                    proxy.handle
                );
                commands.entity(entity).try_despawn();
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn sync_radius(
    mut commands: Commands,
    mut manager: ResMut<ResidencyManager>,
    changed: Query<(Entity, &StreamingProxy, &Aabb, &Transform), Without<ResidencyRadiusSynced>>,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, proxy, aabb, transform) in &changed {
        manager.set_radius(proxy.handle, aabb_radius(aabb, transform));
        commands.entity(entity).try_insert(ResidencyRadiusSynced);
    }
}

#[allow(clippy::type_complexity)]
fn sync_residency_boost(
    mut manager: ResMut<ResidencyManager>,
    changed: Query<
        (&StreamingProxy, &ResidencyBoost),
        Or<(Added<StreamingProxy>, Changed<ResidencyBoost>)>,
    >,
) {
    let _perf = dev_util::perf_debug!();
    for (proxy, boost) in &changed {
        manager.set_boost(proxy.handle, boost.0);
    }
}

/// Radius of the smallest origin-centred sphere containing the scaled local AABB.
fn aabb_radius(aabb: &Aabb, transform: &Transform) -> f32 {
    let corner = aabb.min().abs().max(aabb.max().abs());
    (Vec3::from(corner) * transform.scale.abs())
        .length()
        .max(0.1)
}

fn cleanup_despawned_entities(
    mut commands: Commands,
    mut removed: RemovedComponents<StreamingProxy>,
    mut manager: ResMut<ResidencyManager>,
    mut cache: ResMut<ResidencyCache>,
    mut handles: ResMut<EntityResidencyHandles>,
    mut movers: ResMut<MoverManager>,
) {
    let _perf = dev_util::perf_debug!();
    for entity in removed.read() {
        commands
            .entity(entity)
            .try_remove::<StreamingProxySynced>()
            .try_remove::<ResidencyRadiusSynced>();
        let Some(handle) = handles.0.remove(&entity) else {
            continue;
        };
        if manager.state(handle) == Some(ResidencyState::Present) {
            manager.remove(handle);
            cache.0.remove(&handle);
            movers.detach_residency(handle);
        }
    }
}

fn unmanage_corpses(
    mut commands: Commands,
    mut manager: ResMut<ResidencyManager>,
    mut cache: ResMut<ResidencyCache>,
    corpses: Query<(Entity, &StreamingProxy), Added<NpcCorpseMarker>>,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, proxy) in &corpses {
        manager.remove(proxy.handle);
        cache.0.remove(&proxy.handle);
        commands.entity(entity).remove::<StreamingProxy>();
    }
}

fn update_viewpoint(
    state: Res<State<AppState>>,
    cameras: Query<&Transform, With<Camera3d>>,
    players: Query<&Transform, With<PlayerCharacter>>,
    mut viewpoint: ResMut<ViewpointPosition>,
    mut load_viewpoint: ResMut<LoadSpawnViewpoint>,
) {
    let _perf = dev_util::perf_debug!();
    if matches!(state.get(), AppState::LoadScreen)
        && let LoadSpawnViewpoint::Load { origin } = *load_viewpoint
    {
        if let Some(origin) = origin {
            viewpoint.0 = origin.0;
            return;
        }
    } else {
        *load_viewpoint = LoadSpawnViewpoint::Current;
    }
    let Some(transform) = cameras.iter().next().or_else(|| players.iter().next()) else {
        return;
    };
    viewpoint.0 = RoughPositionXZ::from_world(transform.translation);
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_residency_requests(
    mut manager: ResMut<ResidencyManager>,
    mut cache: ResMut<ResidencyCache>,
    mut spawns: MessageWriter<SpawnFromSavedObject>,
    mut commands: Commands,
    proxies: Query<(Entity, &StreamingProxy)>,
    saveable: Query<(
        &Transform,
        Option<&PlayerCharacter>,
        Option<&GameNpc>,
        Option<&NpcOverlay>,
        Option<&GameItem>,
        Option<&GameChest>,
        Option<&MobBase>,
        Option<&StaticMesh>,
        Option<&WorldVisualId>,
        Option<&MoverInstance>,
    )>,
) {
    let _perf = dev_util::perf_debug!();
    let requests = manager.take_requests();
    if requests.is_empty() {
        return;
    }
    let entities: HashMap<ResidencyHandle, Entity> = proxies
        .iter()
        .map(|(entity, proxy)| (proxy.handle, entity))
        .collect();

    for request in requests {
        match request {
            ResidencyRequest::Despawn(handle) => apply_despawn_request(
                handle,
                entities.get(&handle).copied(),
                &mut manager,
                &mut cache,
                &mut commands,
                &saveable,
            ),
            ResidencyRequest::Spawn(handle) => {
                apply_spawn_request(handle, &mut manager, &mut cache, &mut spawns);
            }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_despawn_request(
    handle: ResidencyHandle,
    entity: Option<Entity>,
    manager: &mut ResidencyManager,
    cache: &mut ResidencyCache,
    commands: &mut Commands,
    saveable: &Query<(
        &Transform,
        Option<&PlayerCharacter>,
        Option<&GameNpc>,
        Option<&NpcOverlay>,
        Option<&GameItem>,
        Option<&GameChest>,
        Option<&MobBase>,
        Option<&StaticMesh>,
        Option<&WorldVisualId>,
        Option<&MoverInstance>,
    )>,
) {
    let Some(entity) = entity else {
        if cache.0.contains_key(&handle) {
            // The spawn is still in flight, so the handle stays present and the
            // stored object is kept for it.
            manager.restore_present(handle);
        } else {
            warn!("Residency despawn for handle without an entity");
            manager.remove(handle);
            cache.0.remove(&handle);
        }
        return;
    };
    let Ok((transform, player, npc, overlay, item, chest, base, static_mesh, visual, mover)) =
        saveable.get(entity)
    else {
        manager.remove(handle);
        cache.0.remove(&handle);
        return;
    };
    if player.is_some() {
        warn!("Residency tried to despawn the player");
        manager.remove(handle);
        return;
    }
    let saved_transform = mover.map_or(*transform, |mover| mover.origin);
    let Some(object) = SavedObject::from_components(
        &saved_transform,
        player,
        npc,
        overlay,
        item,
        chest,
        base,
        static_mesh,
        visual.copied(),
        manager.radius(handle),
        manager.boost(handle),
    ) else {
        warn!("Residency despawn found no saveable components");
        manager.remove(handle);
        commands.entity(entity).try_despawn();
        return;
    };
    cache.0.insert(handle, object);
    commands.entity(entity).try_despawn();
}

fn apply_spawn_request(
    handle: ResidencyHandle,
    manager: &mut ResidencyManager,
    cache: &mut ResidencyCache,
    spawns: &mut MessageWriter<SpawnFromSavedObject>,
) {
    let Some(object) = cache.0.get(&handle) else {
        warn!("Residency spawn has no stored object");
        manager.remove(handle);
        return;
    };
    // The cached object stays until the entity appears, so a despawn during
    // the spawn cannot drop it.
    spawns.write(SpawnFromSavedObject {
        object: object.clone(),
        residency: Some(handle),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::format::SavedObjectBuilder;

    #[test]
    fn aabb_radius_uses_farthest_corner_and_scale() {
        let aabb = Aabb::from_min_max(Vec3::new(-2.0, -1.0, -1.0), Vec3::new(10.0, 1.0, 1.0));
        let radius = aabb_radius(&aabb, &Transform::default());
        assert!((radius - Vec3::new(10.0, 1.0, 1.0).length()).abs() < 1e-5);

        let scaled = aabb_radius(&aabb, &Transform::from_scale(Vec3::splat(2.0)));
        assert!((scaled - Vec3::new(20.0, 2.0, 2.0).length()).abs() < 1e-5);
    }

    #[test]
    fn aabb_radius_covers_a_negative_farthest_corner() {
        let aabb = Aabb::from_min_max(Vec3::new(-10.0, -1.0, -1.0), Vec3::new(2.0, 1.0, 1.0));
        let radius = aabb_radius(&aabb, &Transform::default());
        assert!((radius - Vec3::new(10.0, 1.0, 1.0).length()).abs() < 1e-5);
    }

    fn test_manager() -> ResidencyManager {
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

    fn test_object() -> SavedObject {
        SavedObjectBuilder::new(Transform::default()).build()
    }

    fn residency_app() -> App {
        let mut app = App::new();
        app.insert_resource(test_manager());
        app.init_resource::<ResidencyCache>();
        app.init_resource::<EntityResidencyHandles>();
        app.init_resource::<MoverManager>();
        app.add_message::<SpawnFromSavedObject>();
        app.add_systems(
            Update,
            (apply_residency_requests, sync_added_proxies, sync_radius),
        );
        app
    }

    fn cached(app: &App, handle: ResidencyHandle) -> bool {
        app.world()
            .resource::<ResidencyCache>()
            .0
            .contains_key(&handle)
    }

    #[test]
    fn registered_near_object_spawns_and_keeps_the_object_cached() {
        let mut manager = test_manager();
        let mut cache = ResidencyCache::default();

        let RegisteredSpawn::Spawn(handle) = register_saved_object(
            &mut manager,
            &mut cache,
            test_object(),
            RoughPositionXZ::new(0, 0),
            1.0,
            1.0,
            Some(RoughPositionXZ::new(0, 0)),
        ) else {
            panic!("near object should spawn");
        };

        assert_eq!(manager.state(handle), Some(ResidencyState::Present));
        assert_eq!(
            cache.0.get(&handle).and_then(|object| object.radius),
            Some(1.0)
        );
        assert_eq!(
            cache
                .0
                .get(&handle)
                .and_then(|object| object.residency_boost),
            Some(1.0)
        );
    }

    #[test]
    fn registered_far_object_starts_stored() {
        let mut manager = test_manager();
        let mut cache = ResidencyCache::default();

        let outcome = register_saved_object(
            &mut manager,
            &mut cache,
            test_object(),
            RoughPositionXZ::new(100, 0),
            1.0,
            1.0,
            Some(RoughPositionXZ::new(0, 0)),
        );

        assert!(matches!(outcome, RegisteredSpawn::Stored(_)));
        assert_eq!(cache.objects_with_handles().count(), 1);
        assert_eq!(manager.len(), 1);
    }

    #[test]
    fn aborting_a_registered_spawn_removes_its_handle_and_object() {
        let mut manager = test_manager();
        let mut cache = ResidencyCache::default();
        let RegisteredSpawn::Spawn(handle) = register_saved_object(
            &mut manager,
            &mut cache,
            test_object(),
            RoughPositionXZ::new(0, 0),
            1.0,
            1.0,
            Some(RoughPositionXZ::new(0, 0)),
        ) else {
            panic!("near object should spawn");
        };

        abort_registered_spawn(&mut manager, &mut cache, handle);

        assert_eq!(manager.state(handle), None);
        assert!(!cache.0.contains_key(&handle));
    }

    #[test]
    fn spawn_keeps_the_object_until_the_entity_appears() {
        let mut app = residency_app();
        let handle = app
            .world_mut()
            .resource_mut::<ResidencyManager>()
            .add_stored(RoughPositionXZ::new(0, 0));
        app.world_mut()
            .resource_mut::<ResidencyCache>()
            .0
            .insert(handle, test_object());
        app.world_mut()
            .resource_mut::<ResidencyManager>()
            .tick(RoughPositionXZ::new(0, 0));

        app.update();

        assert_eq!(
            app.world().resource::<ResidencyManager>().state(handle),
            Some(ResidencyState::Present)
        );
        assert!(cached(&app, handle));

        app.world_mut().spawn(StreamingProxy::new(handle));
        app.update();

        assert!(!cached(&app, handle));
    }

    #[test]
    fn despawn_without_an_entity_keeps_the_object_and_the_handle() {
        let mut app = residency_app();
        let handle = app
            .world_mut()
            .resource_mut::<ResidencyManager>()
            .add_present(RoughPositionXZ::new(100, 0));
        app.world_mut()
            .resource_mut::<ResidencyCache>()
            .0
            .insert(handle, test_object());
        app.world_mut()
            .resource_mut::<ResidencyManager>()
            .tick(RoughPositionXZ::new(0, 0));

        app.update();

        let manager = app.world().resource::<ResidencyManager>();
        assert_eq!(manager.state(handle), Some(ResidencyState::Present));
        assert!(cached(&app, handle));
    }

    #[test]
    fn item_aabb_sets_the_residency_radius_after_spawn() {
        let mut app = residency_app();
        let handle = app
            .world_mut()
            .resource_mut::<ResidencyManager>()
            .add_present(RoughPositionXZ::new(0, 0));
        app.world_mut()
            .resource_mut::<ResidencyManager>()
            .set_radius(handle, 1.0);
        let entity = app
            .world_mut()
            .spawn((
                StreamingProxy::new(handle),
                Transform::IDENTITY,
                RoughPositionXZ::new(0, 0),
                StaticMesh,
            ))
            .id();
        app.update();
        assert_eq!(
            app.world().resource::<ResidencyManager>().radius(handle),
            Some(1.0)
        );

        let aabb = Aabb::from_min_max(Vec3::splat(-3.0), Vec3::splat(3.0));
        app.world_mut().entity_mut(entity).insert(aabb);
        app.update();

        let expected = aabb_radius(&aabb, &Transform::IDENTITY);
        assert!(
            (app.world()
                .resource::<ResidencyManager>()
                .radius(handle)
                .expect("radius")
                - expected)
                .abs()
                < 1e-5
        );

        app.world_mut()
            .resource_mut::<ResidencyManager>()
            .tick(RoughPositionXZ::new(1000, 0));
        app.update();

        let cache = app.world().resource::<ResidencyCache>();
        let saved = cache.0.get(&handle).expect("cached object");
        assert_eq!(saved.radius, Some(expected));
        assert_eq!(saved.residency_boost, Some(1.0));
    }

    #[test]
    fn late_entity_of_a_stored_handle_is_despawned() {
        let mut app = residency_app();
        let handle = app
            .world_mut()
            .resource_mut::<ResidencyManager>()
            .add_stored(RoughPositionXZ::new(100, 0));
        app.world_mut()
            .resource_mut::<ResidencyCache>()
            .0
            .insert(handle, test_object());
        let entity = app.world_mut().spawn(StreamingProxy::new(handle)).id();

        app.update();

        assert!(app.world().get_entity(entity).is_err());
        assert!(cached(&app, handle));
        assert_eq!(
            app.world().resource::<ResidencyManager>().state(handle),
            Some(ResidencyState::Stored)
        );
    }
}
