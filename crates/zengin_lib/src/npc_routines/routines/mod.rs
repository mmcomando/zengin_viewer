//! Waypoint routines: active routine entries, their waypoint targets, routine
//! state execution and `AI_GoToWP` path following.

mod animation;
mod look_at;
mod path;

pub use animation::{
    has_animation, queue_named_animation, queue_root_motion_animation, queue_stand_animation,
};
pub use look_at::{NpcLookAt, apply_look_at, apply_turn_to_npc};
pub use path::{NpcPath, NpcWalkMode, move_along_path};

use std::collections::HashMap;
use std::sync::PoisonError;

use bevy::prelude::*;

use crate::AutoAnimSequencer;
use crate::GameNpc;
use crate::NpcCorpseMarker;
use crate::gameplay::game_time::GameTime;
use crate::npc_actions::NpcItemUse;
use crate::npc_flow::NpcFlowStateMarker;
use crate::script::component::ScriptResource;
use crate::script::state::{RoutineEntry, ScriptFreePoint};
use crate::waypoint_graph::Spots;
use dev_util::perf_debug;

/// Waypoint transforms of the loaded world. Spots take precedence over way points,
/// same lookup order as the initial npc placement.
#[derive(Resource, Default)]
pub struct WayPoints {
    pub points: HashMap<String, Transform>,
}

/// Matches the body offset applied when npcs are placed at world load.
pub const NPC_BODY_Y_OFFSET: f32 = -0.5;

#[derive(Resource, Default)]
pub struct NpcRoutineCheckState {
    last_checked_minute: Option<u32>,
}

/// Refreshes the active routine entry of already activated npcs on every in-game
/// minute change. Only npcs that already carry a [`RoutineEntry`] component are
/// touched; adding and removing the component is driven by the script bridge.
pub fn update_npc_routine_entries(
    mut check_state: ResMut<NpcRoutineCheckState>,
    game_time: Res<GameTime>,
    mut npcs: Query<(&GameNpc, &mut RoutineEntry), Without<ChildOf>>,
) {
    let _perf = perf_debug!();
    let minutes = game_time.minutes_of_day();
    if check_state.last_checked_minute == Some(minutes) {
        return;
    }
    check_state.last_checked_minute = Some(minutes);

    for (npc, mut entry) in &mut npcs {
        let Some(active) = npc
            .handle()
            .runtime()
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get_routine_entry(minutes)
            .cloned()
        else {
            continue;
        };
        if *entry == active {
            continue;
        }
        *entry = active;
    }
}

/// Publishes the world spots (freepoints) for the freepoint host functions.
pub fn sync_script_freepoints(
    gothic_script: Option<Res<ScriptResource>>,
    spots: Res<Spots>,
    mut initialized: Local<bool>,
) {
    let _perf = perf_debug!();
    if *initialized && !spots.is_changed() {
        return;
    }
    let Some(gothic_script) = gothic_script else {
        return;
    };
    if spots.0.is_empty() {
        return;
    }
    let freepoints: Vec<ScriptFreePoint> = spots
        .0
        .iter()
        .map(|(name, tr)| ScriptFreePoint {
            name: name.clone(),
            position: tr.translation,
        })
        .collect();
    debug!("published {} freepoints", freepoints.len());
    gothic_script.lock_script().set_freepoints(freepoints);
    *initialized = true;
}

/// Frees the freepoint of an npc whose routine state changed or ended.
pub fn release_npc_freepoints(
    gothic_script: Res<ScriptResource>,
    changed: Query<&GameNpc, Changed<NpcFlowStateMarker>>,
    mut removed: RemovedComponents<NpcFlowStateMarker>,
    npcs: Query<&GameNpc>,
) {
    let _perf = perf_debug!();
    let mut removed_entities: Vec<Entity> = removed.read().collect();
    if changed.is_empty() && removed_entities.is_empty() {
        return;
    }
    let mut script = gothic_script.lock_script();
    for npc in &changed {
        script.release_freepoint(npc.instance_id());
    }
    for entity in removed_entities.drain(..) {
        let Ok(npc) = npcs.get(entity) else {
            continue;
        };
        script.release_freepoint(npc.instance_id());
    }
}

/// Restores the standing idle when a routine state starts or ends. A state that
/// requests no animation leaves the npc standing; requested animations arrive
/// through the script bridge.
#[allow(clippy::type_complexity)]
pub fn restore_routine_stand(
    mut commands: Commands,
    mut removed: RemovedComponents<NpcFlowStateMarker>,
    mut changed: Query<
        (Entity, &mut AutoAnimSequencer),
        (
            Changed<NpcFlowStateMarker>,
            With<NpcFlowStateMarker>,
            Without<NpcCorpseMarker>,
        ),
    >,
    mut removed_npcs: Query<
        &mut AutoAnimSequencer,
        (Without<NpcFlowStateMarker>, Without<NpcCorpseMarker>),
    >,
) {
    let _perf = perf_debug!();
    for (entity, mut sequencer) in &mut changed {
        // A new routine state drops the previous item pose (`Npc::clearState`
        // does `putState(0,0)`), the standing idle follows below.
        commands.entity(entity).remove::<NpcItemUse>();
        queue_stand_animation(&mut sequencer);
    }
    for entity in removed.read() {
        let Ok(mut sequencer) = removed_npcs.get_mut(entity) else {
            // Despawned npcs drop their item pose with the entity.
            continue;
        };
        commands.entity(entity).remove::<NpcItemUse>();
        queue_stand_animation(&mut sequencer);
    }
}

/// Standing body state animation fallback, `S_RUN` is the human idle.
pub const STANDING_ANIMATION: &str = "S_RUN";
