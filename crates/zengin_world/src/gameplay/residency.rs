//! World entity residency: manages which far-away world entities exist.
//!
//! Every managed entity carries [`StreamingProxy`]. The manager despawns an
//! entity when its significance exceeds the despawn threshold, using
//! [`SavedObject`] as the storage format, and recreates it from that object when
//! it becomes significant again.

use std::collections::HashMap;

use bevy::camera::primitives::Aabb;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use dev_util::{
    ResidencyConfig, ResidencyHandle, ResidencyManager, ResidencyRequest, ResidencySet,
    ResidencyState, RoughPositionXZ, StreamingProxy, TierConfig, ViewpointPosition, tick_residency,
};

use crate::AppState;
use crate::save::format::SavedObject;
use crate::world_spawn::SpawnFromSavedObject;
use crate::{
    GameChest, GameItem, GameNpc, MobBase, NpcCorpseMarker, NpcOverlay, PlayerCharacter,
    ResidencyBoost, ResidencyManagedMarker, ResidencyMovingMarker, StaticMesh, WorldVisualId,
};

pub(crate) struct ResidencyPlugin;

impl Plugin for ResidencyPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ResidencyManager::new(residency_config()));
        app.init_resource::<ViewpointPosition>();
        app.init_resource::<ResidencyCache>();
        app.init_resource::<EntityResidencyHandles>();
        app.configure_sets(
            Update,
            (ResidencySet::UpdatePositions, ResidencySet::Tick).chain(),
        );
        app.add_systems(
            Update,
            (
                register_managed_entities.before(ResidencySet::UpdatePositions),
                sync_added_proxies,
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
            (
                update_viewpoint.before(ResidencySet::Tick),
                tick_residency.in_set(ResidencySet::Tick),
                apply_residency_requests.after(ResidencySet::Tick),
            )
                .run_if(in_state(AppState::InGame)),
        );
    }
}

/// Saved objects of entities the residency manager despawned.
#[derive(Resource, Default)]
pub(crate) struct ResidencyCache(pub(crate) HashMap<ResidencyHandle, SavedObject>);

impl ResidencyCache {
    pub(crate) fn objects(&self) -> impl Iterator<Item = &SavedObject> {
        self.0.values()
    }
}

/// Handle of every entity that currently carries a [`StreamingProxy`].
#[derive(Resource, Default)]
pub(crate) struct EntityResidencyHandles(pub(crate) EntityHashMap<ResidencyHandle>);

fn residency_config() -> ResidencyConfig {
    let despawn_significance = 250.0;
    let spawn_significance = despawn_significance - 20.0;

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

#[allow(clippy::type_complexity)]
fn register_managed_entities(
    mut commands: Commands,
    mut manager: ResMut<ResidencyManager>,
    new: Query<
        (Entity, &Transform, Option<&Aabb>, Option<&ResidencyBoost>),
        (Added<ResidencyManagedMarker>, Without<StreamingProxy>),
    >,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, transform, aabb, boost) in &new {
        let position = RoughPositionXZ::from_world(transform.translation);
        let handle = manager.add_present(position);
        if let Some(aabb) = aabb {
            manager.set_radius(handle, aabb_radius(aabb, transform));
        }
        if let Some(boost) = boost {
            manager.set_boost(handle, boost.0);
        }
        commands
            .entity(entity)
            .insert((StreamingProxy::new(handle), position));
    }
}

fn sync_added_proxies(
    mut handles: ResMut<EntityResidencyHandles>,
    added: Query<(Entity, &StreamingProxy), Added<StreamingProxy>>,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, proxy) in &added {
        handles.0.insert(entity, proxy.handle);
    }
}

#[allow(clippy::type_complexity)]
fn sync_radius(
    mut manager: ResMut<ResidencyManager>,
    changed: Query<
        (&StreamingProxy, &Aabb, &Transform),
        Or<(Added<Aabb>, Changed<Aabb>, Added<StreamingProxy>)>,
    >,
) {
    let _perf = dev_util::perf_debug!();
    for (proxy, aabb, transform) in &changed {
        manager.set_radius(proxy.handle, aabb_radius(aabb, transform));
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
    mut removed: RemovedComponents<StreamingProxy>,
    mut manager: ResMut<ResidencyManager>,
    mut cache: ResMut<ResidencyCache>,
    mut handles: ResMut<EntityResidencyHandles>,
) {
    let _perf = dev_util::perf_debug!();
    for entity in removed.read() {
        let Some(handle) = handles.0.remove(&entity) else {
            continue;
        };
        if manager.state(handle) == Some(ResidencyState::Present) {
            manager.remove(handle);
            cache.0.remove(&handle);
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
    cameras: Query<&Transform, With<Camera3d>>,
    players: Query<&Transform, With<PlayerCharacter>>,
    mut viewpoint: ResMut<ViewpointPosition>,
) {
    let _perf = dev_util::perf_debug!();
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
            ResidencyRequest::Despawn(handle) => {
                let Some(entity) = entities.get(&handle).copied() else {
                    warn!("Residency despawn for handle without an entity");
                    manager.remove(handle);
                    cache.0.remove(&handle);
                    continue;
                };
                let Ok((transform, player, npc, overlay, item, chest, base, static_mesh, visual)) =
                    saveable.get(entity)
                else {
                    manager.remove(handle);
                    cache.0.remove(&handle);
                    continue;
                };
                if player.is_some() {
                    warn!("Residency tried to despawn the player");
                    manager.remove(handle);
                    continue;
                }
                let Some(object) = SavedObject::from_components(
                    transform,
                    player,
                    npc,
                    overlay,
                    item,
                    chest,
                    base,
                    static_mesh,
                    visual.copied(),
                ) else {
                    warn!("Residency despawn found no saveable components");
                    manager.remove(handle);
                    commands.entity(entity).try_despawn();
                    continue;
                };
                cache.0.insert(handle, object);
                commands.entity(entity).try_despawn();
            }
            ResidencyRequest::Spawn(handle) => {
                let Some(object) = cache.0.remove(&handle) else {
                    warn!("Residency spawn has no stored object");
                    manager.remove(handle);
                    continue;
                };
                spawns.write(SpawnFromSavedObject {
                    object,
                    residency: Some(handle),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
