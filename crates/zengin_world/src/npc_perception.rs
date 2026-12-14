//! Engine side of npc perception: runtime flows that hand sensible enemies to
//! the script perception callbacks registered with `Npc_PercEnable`.
//!
//! Only npcs with a visual (`AnimationController`, i.e. near the player) have a
//! flow and get their sight cache refreshed, matching the engine's `AiNormal`
//! process policy.

use std::collections::BTreeSet;

use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::prelude::*;

use crate::AnimationController;
use crate::AppState;
use crate::GameNpc;
use crate::NpcCorpseMarker;
use crate::NpcScriptStats;
use crate::NpcUnconsciousMarker;
use crate::PlayerCharacter;
use crate::STATIC_OBJECT;
use crate::animation::AnimationGroundSound;
use crate::common::{DEFAULT_SIGHT_RANGE_METERS, to_world_units};
use crate::instance_index::InstanceIndexUpdated;

use crate::messages::PassivePerception;
use crate::sim_bridge::ScriptChangesApplied;
use daedalus_typed::PERC_ASSESSQUIETSOUND;
use dev_util::perf_debug;
use zengin_protocol::{InstanceId, NpcObjectId};
use zengin_protocol::{PerceptionFacts, Tick};

pub struct NpcPerceptionPlugin;

impl Plugin for NpcPerceptionPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(NpcAutoTalkOptions { enabled: true });
        app.init_resource::<PerceptionFactsCache>();
        app.add_message::<VisibilityRefresh>();
        app.add_systems(
            Update,
            (
                seed_npc_perception_flows,
                cancel_stale_perception_flows,
                dispatch_player_footstep_perceptions,
                dispatch_passive_perceptions.after(ScriptChangesApplied),
            )
                .chain()
                .run_if(in_state(AppState::InGame)),
        );
        // Facts stay current in every state, matching the old visibility answer
        // policy, so a flow never reads a stale set just because the game left
        // `InGame`.
        app.add_systems(
            Update,
            (publish_perception_facts, refresh_perception_on_events)
                .chain()
                .after(ScriptChangesApplied)
                .after(InstanceIndexUpdated)
                .run_if(crate::sim_port::sim_port_ready),
        );
    }
}

/// Requests a rebuild of every active observer's cached sight set, for events
/// that happen between perception scans.
#[derive(Message)]
pub struct VisibilityRefresh;

/// Runtime toggle of the `PERC_ASSESSPLAYER` dispatch, changed in the debug UI.
/// Disabled by default because npc started dialogs interrupt development.
#[derive(Resource, Default)]
pub struct NpcAutoTalkOptions {
    pub enabled: bool,
}

/// Runtime task running the perception loop of an npc.
#[derive(Component)]
struct PerceptionFlowMarker;

/// Height of the observer eye above the npc root (feet), in meters.
const NPC_EYE_HEIGHT: f32 = 1.6;
/// Height of the target body center above its root, in meters.
const NPC_BODY_CENTER_HEIGHT: f32 = 0.9;

/// Sight-cache snapshot accumulated by the ECS publisher.
#[derive(Resource, Default)]
struct PerceptionFactsCache(PerceptionFacts);

/// Observers refreshed per frame by the periodic publisher. The event-driven
/// refresh covers all observers when something invalidates sight.
const PERCEPTION_OBSERVER_BUDGET: usize = 8;
/// Minimum time between periodic fact snapshots. Event-driven refreshes publish
/// immediately.
const PERCEPTION_PUBLISH_INTERVAL_SECS: f32 = 0.1;

fn next_tick(tick: Tick) -> Tick {
    Tick::new(tick.value().saturating_add(1))
}

/// NPC entities the sight publisher considers, corpse and child entities
/// excluded.
type SightNpcQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static GameNpc,
        &'static GlobalTransform,
        &'static NpcScriptStats,
    ),
    (
        Without<NpcCorpseMarker>,
        Without<NpcUnconsciousMarker>,
        Without<ChildOf>,
    ),
>;

/// Active observers, a subset of [`SightNpcQuery`].
type SightObserverQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GameNpc,
        &'static GlobalTransform,
        &'static NpcScriptStats,
    ),
    (
        With<AnimationController>,
        Without<ChildOf>,
        Without<NpcCorpseMarker>,
        Without<NpcUnconsciousMarker>,
    ),
>;

/// Publishes a staggered sight-cache update to the sim.
fn publish_perception_facts(
    spatial_query: SpatialQuery,
    port: Res<crate::sim_port::SimPort>,
    time: Res<Time>,
    mut cache: ResMut<PerceptionFactsCache>,
    mut cursor: Local<usize>,
    mut publish_in: Local<f32>,
    observers: SightObserverQuery,
    npcs: SightNpcQuery,
) {
    let _perf = perf_debug!();
    *publish_in += time.delta_secs();
    if *publish_in < PERCEPTION_PUBLISH_INTERVAL_SECS {
        return;
    }
    *publish_in = 0.0;
    let entities: Vec<Entity> = observers.iter().map(|(entity, ..)| entity).collect();
    if entities.is_empty() {
        return;
    }
    let budget = PERCEPTION_OBSERVER_BUDGET.min(entities.len());
    for offset in 0..budget {
        let position = (*cursor + offset) % entities.len();
        update_perception_cache(
            &mut cache.0,
            entities[position],
            &observers,
            &npcs,
            &spatial_query,
        );
    }
    *cursor = (*cursor + budget) % entities.len();
    cache.0.tick = next_tick(cache.0.tick);
    port.send(crate::sim_port::SimRequest::PublishPerception(
        cache.0.clone(),
    ));
}

/// Rebuilds every active observer's sight set immediately when an event can
/// have changed what it sees: a `VisibilityRefresh` or a perception broadcast.
/// Quiet sounds are excluded, they only report noise and would make every
/// footstep rebuild the sight cache of every observer.
fn refresh_perception_on_events(
    mut requests: MessageReader<VisibilityRefresh>,
    mut broadcasts: MessageReader<PassivePerception>,
    spatial_query: SpatialQuery,
    port: Res<crate::sim_port::SimPort>,
    mut cache: ResMut<PerceptionFactsCache>,
    observers: SightObserverQuery,
    npcs: SightNpcQuery,
) {
    let _perf = perf_debug!();
    let invalidated = requests.read().count() > 0;
    let broadcast = broadcasts
        .read()
        .any(|broadcast| broadcast.perception != PERC_ASSESSQUIETSOUND);
    if !invalidated && !broadcast {
        return;
    }
    for (entity, ..) in &observers {
        update_perception_cache(&mut cache.0, entity, &observers, &npcs, &spatial_query);
    }
    cache.0.tick = next_tick(cache.0.tick);
    port.send(crate::sim_port::SimRequest::PublishPerception(
        cache.0.clone(),
    ));
}

fn update_perception_cache(
    facts: &mut PerceptionFacts,
    observer_entity: Entity,
    observers: &SightObserverQuery,
    npcs: &SightNpcQuery,
    spatial_query: &SpatialQuery,
) {
    let Ok((_, observer, observer_tr, stats)) = observers.get(observer_entity) else {
        return;
    };
    let Some(key) = NpcObjectId::from_instance(observer.instance_id()) else {
        return;
    };
    let seen = compute_seen(
        observer.instance_id(),
        observer_tr.translation(),
        stats.senses_range,
        npcs,
        spatial_query,
    );
    facts.seen.insert(key, seen);
}

/// Computes the sight set of `observer` against every known npc entity.
fn compute_seen(
    observer: InstanceId,
    position: Vec3,
    senses_range: f32,
    npcs: &SightNpcQuery,
    spatial_query: &SpatialQuery,
) -> Vec<NpcObjectId> {
    let range = to_world_units(senses_range);
    let range = if range > 0.0 {
        range
    } else {
        DEFAULT_SIGHT_RANGE_METERS
    };
    let range_squared = range * range;
    let mut seen = BTreeSet::new();
    for (candidate, candidate_tr, _) in npcs {
        if candidate.instance_id() == observer {
            continue;
        }
        let candidate_position = candidate_tr.translation();
        if (candidate_position - position).length_squared() > range_squared {
            continue;
        }
        if sight_blocked(spatial_query, position, candidate_position) {
            continue;
        }
        if let Some(key) = NpcObjectId::from_instance(candidate.instance_id()) {
            seen.insert(key);
        }
    }
    seen.into_iter().collect()
}

#[allow(clippy::type_complexity)]
fn seed_npc_perception_flows(
    mut commands: Commands,
    port: Res<crate::sim_port::SimPort>,
    npcs: Query<
        (Entity, &GameNpc),
        (
            Added<AnimationController>,
            Without<ChildOf>,
            Without<PerceptionFlowMarker>,
        ),
    >,
) {
    for (entity, npc) in &npcs {
        commands.entity(entity).insert(PerceptionFlowMarker);
        port.send(crate::sim_port::SimRequest::StartPerceptionFlow {
            instance: npc.instance_id(),
        });
    }
}

fn cancel_stale_perception_flows(
    mut removed: RemovedComponents<AnimationController>,
    flows: Query<&PerceptionFlowMarker>,
    npcs: Query<&GameNpc>,
    port: Res<crate::sim_port::SimPort>,
    mut commands: Commands,
) {
    for entity in removed.read() {
        if flows.get(entity).is_err() {
            continue;
        }
        let Ok(npc) = npcs.get(entity) else {
            commands.entity(entity).remove::<PerceptionFlowMarker>();
            continue;
        };
        port.send(crate::sim_port::SimRequest::CancelPerceptionFlow {
            instance: npc.instance_id(),
        });
        commands.entity(entity).remove::<PerceptionFlowMarker>();
    }
}

/// Turns the player's footstep frames into `PERC_ASSESSQUIETSOUND` broadcasts.
/// Sleeping npcs wake through `b_mm_assessquietsound_sleep`, the engine's
/// footsteps-as-noise path.
fn dispatch_player_footstep_perceptions(
    mut sounds: MessageReader<AnimationGroundSound>,
    players: Query<&GameNpc, With<PlayerCharacter>>,
    mut broadcasts: MessageWriter<PassivePerception>,
) {
    if sounds.is_empty() {
        return;
    }
    let Ok(player) = players.single() else {
        return;
    };
    let player_id = player.instance_id();
    for sound in sounds.read() {
        if players.get(sound.who).is_err() {
            continue;
        }
        broadcasts.write(PassivePerception {
            source: player_id,
            other: player_id,
            victim: Some(player_id),
            perception: PERC_ASSESSQUIETSOUND,
        });
    }
}

/// Delivers `Npc_SendPassivePerc` broadcasts to the nearby npcs that have the
/// perception callback registered. Only animated (near player, `AiNormal`)
/// npcs receive broadcasts, matching the engine process policy.
fn dispatch_passive_perceptions(
    mut changes: MessageReader<PassivePerception>,
    port: Res<crate::sim_port::SimPort>,
    npcs: Query<&GameNpc, (With<AnimationController>, Without<ChildOf>)>,
) {
    let _perf = perf_debug!();
    if changes.is_empty() {
        return;
    }
    let receivers: Vec<InstanceId> = npcs.iter().map(GameNpc::instance_id).collect();
    for change in changes.read() {
        port.send(crate::sim_port::SimRequest::PassivePerception {
            receivers: receivers.clone(),
            source: change.source,
            other: change.other,
            victim: change.victim,
            perception: change.perception,
        });
    }
}

/// Whether static world geometry separates the two npc roots. Any clear line
/// from the observer eye to the target center or eye counts as visible.
fn sight_blocked(spatial_query: &SpatialQuery, observer: Vec3, target: Vec3) -> bool {
    let from = observer + Vec3::Y * NPC_EYE_HEIGHT;
    [NPC_BODY_CENTER_HEIGHT, NPC_EYE_HEIGHT]
        .into_iter()
        .all(|height| point_blocked(spatial_query, from, target + Vec3::Y * height))
}

fn point_blocked(spatial_query: &SpatialQuery, from: Vec3, to: Vec3) -> bool {
    let Some(direction) = Dir3::new(to - from).ok() else {
        return false;
    };
    spatial_query
        .cast_ray(
            from,
            direction,
            from.distance(to),
            true,
            &SpatialQueryFilter::from_mask(STATIC_OBJECT),
        )
        .is_some()
}
