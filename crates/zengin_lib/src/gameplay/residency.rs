//! World entity residency: manages which far-away world entities exist.
//!
//! Every managed entity carries [`StreamingProxy`]. The manager despawns an
//! entity when its significance exceeds the despawn threshold, using
//! [`SavedObject`] as the storage format, and recreates it from that object when
//! it becomes significant again.

use std::collections::HashMap;

use bevy::camera::primitives::Aabb;
use bevy::prelude::*;
use dev_util::{
    ResidencyConfig, ResidencyHandle, ResidencyManager, ResidencyRequest, ResidencySet,
    ResidencyState, RoughPositionXZ, StreamingProxy, TierConfig, ViewpointPosition,
    sync_position_changes, tick_residency, update_rough_positions,
};

use crate::AppState;
use crate::save::format::SavedObject;
use crate::world_spawn::SpawnFromSavedObject;
use crate::{
    GameChest, GameItem, GameNpc, MobBase, NpcCorpseMarker, NpcOverlay, PlayerCharacter,
    ResidencyManagedMarker, StaticMesh,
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
            (
                ResidencySet::UpdatePositions,
                ResidencySet::SyncPositions,
                ResidencySet::Tick,
            )
                .chain(),
        );
        app.add_systems(
            Update,
            (
                register_managed_entities.before(ResidencySet::UpdatePositions),
                sync_added_proxies,
                sync_radius.before(ResidencySet::SyncPositions),
                cleanup_despawned_entities.before(ResidencySet::Tick),
                unmanage_corpses.before(ResidencySet::Tick),
                update_rough_positions.in_set(ResidencySet::UpdatePositions),
                sync_position_changes.in_set(ResidencySet::SyncPositions),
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
pub(crate) struct EntityResidencyHandles(pub(crate) HashMap<Entity, ResidencyHandle>);

fn residency_config() -> ResidencyConfig {
    ResidencyConfig {
        despawn_significance: 200.0,
        spawn_significance: 180.0,
        tier_hysteresis: 0.05,
        tiers: vec![
            TierConfig {
                max_significance: 50.0,
                period_frames: 1,
            },
            TierConfig {
                max_significance: 120.0,
                period_frames: 4,
            },
            TierConfig {
                max_significance: 200.0,
                period_frames: 16,
            },
            TierConfig {
                max_significance: f32::INFINITY,
                period_frames: 64,
            },
        ],
        frame_budget: 0,
    }
}

fn world_active(state: Res<State<AppState>>) -> bool {
    matches!(state.get(), AppState::LoadScreen | AppState::InGame)
}

#[allow(clippy::type_complexity)]
fn register_managed_entities(
    mut commands: Commands,
    mut manager: ResMut<ResidencyManager>,
    new: Query<
        (Entity, &Transform, Option<&Aabb>),
        (Added<ResidencyManagedMarker>, Without<StreamingProxy>),
    >,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, transform, aabb) in &new {
        let position = RoughPositionXZ::from_world(transform.translation);
        let handle = manager.add_present(position);
        if let Some(aabb) = aabb {
            manager.set_radius(handle, aabb.max().length().max(0.1));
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
    changed: Query<(&StreamingProxy, &Aabb), Or<(Added<Aabb>, Changed<Aabb>)>>,
) {
    let _perf = dev_util::perf_debug!();
    for (proxy, aabb) in &changed {
        manager.set_radius(proxy.handle, aabb.max().length().max(0.1));
    }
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
                let Ok((transform, player, npc, overlay, item, chest, base, static_mesh)) =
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
