//! Engine side of npc perception: runtime flows that hand sensible enemies to
//! the script perception callbacks registered with `Npc_PercEnable`.
//!
//! Only npcs with a visual (`AnimationController`, i.e. near the player) have a
//! flow and get their sight cache refreshed, matching the engine's `AiNormal`
//! process policy.

use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::prelude::*;

use crate::AnimationController;
use crate::AppState;
use crate::GameNpc;
use crate::STATIC_OBJECT;
use crate::script::async_runtime::{ScriptFlowRuntime, ScriptRuntimeContext, ScriptTaskId};
use crate::script::bridge::ScriptChangesApplied;
use crate::script::component::ScriptResource;
use crate::script::manager::ScriptManager;
use crate::script::state::{PassivePerception, VisibilityRequest};
use crate::script::symbol_id::InstanceId;
use crate::script::worker::ScriptCallError;
use dev_util::perf_debug;

pub struct NpcPerceptionPlugin;

impl Plugin for NpcPerceptionPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(NpcAutoTalkOptions { enabled: true });
        app.add_message::<VisibilityRefresh>();
        app.add_systems(
            Update,
            (
                refresh_visibility_on_events.after(ScriptChangesApplied),
                seed_npc_perception_flows,
                cancel_stale_perception_flows,
                dispatch_passive_perceptions.after(ScriptChangesApplied),
            )
                .chain()
                .run_if(in_state(AppState::InGame)),
        );
        // Answered in every state: a flow waiting for its sight cache must not
        // stall when the game leaves `InGame`.
        app.add_systems(
            Update,
            handle_visibility_requests
                .run_if(resource_exists::<ScriptFlowRuntime>)
                .run_if(resource_exists::<ScriptResource>),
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
struct PerceptionFlowMarker(ScriptTaskId);

/// First scan happens a moment after the visual appears, so the routine state
/// start hook had time to register its perception callbacks.
const INITIAL_PERCEPTION_DELAY_SECS: f64 = 1.0;
/// Lower bound of the scan cadence, protects against a zero `Npc_SetPercTime`.
const MIN_PERCEPTION_INTERVAL_SECS: f32 = 0.1;

/// Deterministic fraction of [`INITIAL_PERCEPTION_DELAY_SECS`] that shifts an
/// npc's first scan. Npcs given a visual in the same frame would otherwise run
/// `b_assessplayer` together on every interval tick, and the whole burst would
/// serialize on the script lock, stalling the ECS bridge systems.
fn perception_phase(instance: InstanceId) -> f64 {
    // Odd constant spreads sequential instance ids across the delay.
    let hash = (instance.value() as u32).wrapping_mul(0x9E37_79B9);
    f64::from(hash % 1_000) / 1_000.0 * INITIAL_PERCEPTION_DELAY_SECS
}

/// Height of the observer eye above the npc root (feet), in meters.
const NPC_EYE_HEIGHT: f32 = 1.6;
/// Height of the target body center above its root, in meters.
const NPC_BODY_CENTER_HEIGHT: f32 = 0.9;

/// Rebuilds the sight set of every active observer when an event between
/// perception scans can have changed what it sees. A perception broadcast is a
/// cue to re-check sight now.
fn refresh_visibility_on_events(
    mut requests: MessageReader<VisibilityRefresh>,
    mut broadcasts: MessageReader<PassivePerception>,
    gothic_script: Res<ScriptResource>,
    spatial_query: SpatialQuery,
    observers: Query<&GameNpc, (With<AnimationController>, Without<ChildOf>)>,
) {
    let _perf = perf_debug!();
    let invalidated = requests.read().count() > 0;
    let broadcast = broadcasts.read().count() > 0;
    if !invalidated && !broadcast {
        return;
    }
    let mut script = gothic_script.lock_script();
    for npc in &observers {
        refresh_visibility(&mut script, &spatial_query, npc.instance_id());
    }
}

#[allow(clippy::type_complexity)]
fn seed_npc_perception_flows(
    mut commands: Commands,
    worker: Option<Res<ScriptFlowRuntime>>,
    npcs: Query<
        (Entity, &GameNpc),
        (
            Added<AnimationController>,
            Without<ChildOf>,
            Without<PerceptionFlowMarker>,
        ),
    >,
) {
    let Some(worker) = worker else {
        return;
    };
    for (entity, npc) in &npcs {
        let id = worker.spawn_task(perception_flow(worker.context(), npc.instance_id()));
        commands.entity(entity).insert(PerceptionFlowMarker(id));
    }
}

fn cancel_stale_perception_flows(
    mut removed: RemovedComponents<AnimationController>,
    flows: Query<&PerceptionFlowMarker>,
    worker: Option<Res<ScriptFlowRuntime>>,
    mut commands: Commands,
) {
    let Some(worker) = worker else {
        return;
    };
    for entity in removed.read() {
        let Ok(flow) = flows.get(entity) else {
            continue;
        };
        worker.cancel_task(flow.0);
        commands.entity(entity).remove::<PerceptionFlowMarker>();
    }
}

/// Delivers `Npc_SendPassivePerc` broadcasts to the nearby npcs that have the
/// perception callback registered. Only animated (near player, `AiNormal`)
/// npcs receive broadcasts, matching the engine process policy.
fn dispatch_passive_perceptions(
    mut changes: MessageReader<PassivePerception>,
    gothic_script: Res<ScriptResource>,
    npcs: Query<&GameNpc, (With<AnimationController>, Without<ChildOf>)>,
) {
    let _perf = perf_debug!();
    if changes.is_empty() {
        return;
    }
    // Collect before locking, the reader borrow ends here.
    let changes: Vec<PassivePerception> = changes.read().copied().collect();
    let mut script = gothic_script.lock_script();
    for change in changes {
        for npc in &npcs {
            let receiver = npc.instance_id();
            if receiver == change.source {
                continue;
            }
            script.run_passive_perception(
                receiver,
                change.source,
                change.other,
                change.victim,
                change.perception,
            );
        }
    }
}

/// Answers the sight-cache rebuild requests of the runtime perception flows.
fn handle_visibility_requests(
    mut requests: MessageReader<VisibilityRequest>,
    worker: Option<Res<ScriptFlowRuntime>>,
    gothic_script: Res<ScriptResource>,
    spatial_query: SpatialQuery,
) {
    if requests.is_empty() {
        return;
    }
    let Some(worker) = worker else {
        return;
    };
    let instances: Vec<InstanceId> = requests.read().map(|request| request.instance).collect();
    let mut script = gothic_script.lock_script();
    for instance in instances {
        refresh_visibility(&mut script, &spatial_query, instance);
        worker.notify_visibility_ready(instance);
    }
}

async fn perception_flow(
    context: ScriptRuntimeContext,
    instance: InstanceId,
) -> Result<(), ScriptCallError> {
    context
        .sleep_real(INITIAL_PERCEPTION_DELAY_SECS + perception_phase(instance))
        .await;
    loop {
        if !context.is_perceiving(instance) {
            return Ok(());
        }
        context.request_visibility(instance);
        context.visibility_ready(instance).await;
        if !context.is_perceiving(instance) {
            return Ok(());
        }
        let interval = context
            .worker()
            .submit(move |script| script.perception_interval(instance))
            .await?;
        let auto_talk = context.auto_talk();
        context
            .worker()
            .submit(move |script| script.run_perception(instance, auto_talk))
            .await?;
        context
            .sleep_real(f64::from(interval.max(MIN_PERCEPTION_INTERVAL_SECS)))
            .await;
    }
}

fn refresh_visibility(script: &mut ScriptManager, spatial_query: &SpatialQuery, npc: InstanceId) {
    script.refresh_visibility(npc, &mut |observer, target| {
        sight_blocked(spatial_query, observer, target)
    });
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
