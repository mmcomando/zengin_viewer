//! Waypoint routines: active routine entries, their waypoint targets, routine
//! state execution and `AI_GoToWP` path following.

mod animation;
mod look_at;
mod path;

pub use animation::{
    has_animation, queue_named_animation, queue_root_motion_animation, queue_stand_animation,
    queue_stand_unless_wounded,
};
pub use look_at::{NpcLookAt, apply_look_at, apply_turn_to_npc};
pub use path::{NpcPath, NpcWalkMode, move_along_path};

use std::collections::HashMap;

use bevy::prelude::*;

use crate::AutoAnimSequencer;
use crate::GameNpc;
use crate::NpcCorpseMarker;
use crate::NpcUnconsciousMarker;
use crate::SimConnection;
use crate::animation::AnimationController;
use crate::gameplay::game_time::GameTime;
use crate::npc_actions::NpcItemUse;
use crate::npc_flow::NpcFlowStateMarker;
use crate::waypoint_graph::Spots;
use dev_util::perf_debug;
use zengin_protocol::RoutineEntry as ScriptRoutineEntry;
use zengin_protocol::{InstanceId, SimControl};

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

/// Full routine schedule of an npc, mirrored from the script runtime.
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct NpcRoutineSchedule(pub Vec<ScriptRoutineEntry>);

/// Active routine entry mirrored as an ECS component.
#[derive(Component, Debug, Clone, PartialEq, Deref, DerefMut)]
pub struct RoutineEntry(pub ScriptRoutineEntry);

impl NpcRoutineSchedule {
    /// Entry active at `minutes_of_day`, matching the engine selection.
    pub fn active(&self, minutes_of_day: u32) -> Option<&ScriptRoutineEntry> {
        let first = self.0.first()?;
        for entry in &self.0 {
            if entry.is_active_at(minutes_of_day) {
                return Some(entry);
            }
        }
        Some(first)
    }
}

/// Refreshes the active routine entry of already activated npcs on every in-game
/// minute change. Only npcs that already carry a [`RoutineEntry`] component are
/// touched; adding and removing the component is driven by the script bridge.
pub fn update_npc_routine_entries(
    mut check_state: ResMut<NpcRoutineCheckState>,
    game_time: Res<GameTime>,
    mut npcs: Query<(&NpcRoutineSchedule, &mut RoutineEntry), Without<ChildOf>>,
) {
    let _perf = perf_debug!();
    let minutes = game_time.minutes_of_day();
    if check_state.last_checked_minute == Some(minutes) {
        return;
    }
    check_state.last_checked_minute = Some(minutes);

    for (schedule, mut entry) in &mut npcs {
        let Some(active) = schedule.active(minutes) else {
            continue;
        };
        if entry.0 == *active {
            continue;
        }
        entry.0 = active.clone();
    }
}

/// Publishes the world spots (freepoints) for the freepoint host functions.
pub fn sync_script_freepoints(
    connection: Res<SimConnection>,
    spots: Res<Spots>,
    mut initialized: Local<bool>,
) {
    let _perf = perf_debug!();
    if *initialized && !spots.is_changed() {
        return;
    }
    if spots.0.is_empty() {
        return;
    }
    let points: Vec<(String, Vec3)> = spots
        .0
        .iter()
        .map(|(name, tr)| (name.clone(), tr.translation))
        .collect();
    if connection
        .send_control(SimControl::SetFreepoints { points })
        .is_err()
    {
        warn!("sim control stream is closed, freepoints not published");
    }
    *initialized = true;
}

/// Frees the freepoint of an npc whose routine state changed or ended.
pub fn release_npc_freepoints(
    connection: Res<SimConnection>,
    changed: Query<&GameNpc, Changed<NpcFlowStateMarker>>,
    mut removed: RemovedComponents<NpcFlowStateMarker>,
    npcs: Query<&GameNpc>,
) {
    let _perf = perf_debug!();
    let mut removed_entities: Vec<Entity> = removed.read().collect();
    if changed.is_empty() && removed_entities.is_empty() {
        return;
    }
    let mut instances: Vec<InstanceId> = changed.iter().map(GameNpc::instance_id).collect();
    for entity in removed_entities.drain(..) {
        let Ok(npc) = npcs.get(entity) else {
            continue;
        };
        instances.push(npc.instance_id());
    }
    if instances.is_empty() {
        return;
    }
    if connection
        .send_control(SimControl::ReleaseFreepoints { instances })
        .is_err()
    {
        warn!("sim control stream is closed, freepoints not released");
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
        (
            Entity,
            &NpcFlowStateMarker,
            &mut AutoAnimSequencer,
            Option<&AnimationController>,
        ),
        (
            Changed<NpcFlowStateMarker>,
            With<NpcFlowStateMarker>,
            Without<NpcCorpseMarker>,
            Without<NpcUnconsciousMarker>,
        ),
    >,
    mut removed_npcs: Query<
        (&mut AutoAnimSequencer, Option<&AnimationController>),
        (
            Without<NpcFlowStateMarker>,
            Without<NpcCorpseMarker>,
            Without<NpcUnconsciousMarker>,
        ),
    >,
) {
    let _perf = perf_debug!();
    for (entity, state, mut sequencer, controller) in &mut changed {
        // A new routine state drops the previous item pose (`Npc::clearState`
        // does `putState(0,0)`), the standing idle follows below. The knocked-out
        // state keeps its wounded animation instead of being cut to standing, and
        // a knockdown in progress is not cut either.
        commands.entity(entity).remove::<NpcItemUse>();
        if state.knocked_out || controller.is_some_and(animation::is_wounded_animation_state) {
            continue;
        }
        queue_stand_animation(&mut sequencer);
    }
    for entity in removed.read() {
        let Ok((mut sequencer, controller)) = removed_npcs.get_mut(entity) else {
            // Despawned npcs drop their item pose with the entity.
            continue;
        };
        commands.entity(entity).remove::<NpcItemUse>();
        if controller.is_some_and(animation::is_wounded_animation_state) {
            continue;
        }
        queue_stand_animation(&mut sequencer);
    }
}

/// Standing body state animation fallback, `S_RUN` is the human idle.
pub const STANDING_ANIMATION: &str = "S_RUN";
