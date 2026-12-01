use super::*;
use crate::script::worker::ScriptCallWorker;

/// Mirrors the used mob onto the npc body state reported to the scripts.
pub(super) fn sync_npc_body_state(
    worker: Option<Res<ScriptCallWorker>>,
    added: Query<(&GameNpc, &NpcMobUse), Added<NpcMobUse>>,
    mut removed: RemovedComponents<NpcMobUse>,
    npcs: Query<(&GameNpc, Option<&NpcMobUse>, Option<&NpcItemUse>)>,
) {
    let perf = perf_debug!();
    let Some(worker) = worker else {
        return;
    };
    for entity in removed.read() {
        perf.increment_tag("removed", 1);
        // Despawned npcs keep no script state, and a switched mob still has its
        // component here and is handled below.
        let Ok((npc, current, item_use)) = npcs.get(entity) else {
            perf.increment_tag("removed_missing", 1);
            continue;
        };
        if current.is_some() {
            perf.increment_tag("removed_switched", 1);
            continue;
        }
        let instance = npc.instance_id();
        // An item pose keeps its body state; only a plain npc returns to stand.
        if item_use.is_some() {
            perf.increment_tag("removed_item_use", 1);
            worker.run(move |script| script.set_npc_body_state(instance, Some(BS_ITEMINTERACT)));
            continue;
        }
        debug!("npc({instance}) body state cleared");
        worker.run(move |script| script.set_npc_body_state(instance, None));
    }
    for (npc, mob_use) in &added {
        perf.increment_tag("added", 1);
        let instance = npc.instance_id();
        let scheme = mob_use.scheme.clone();
        worker.run(move |script| {
            let body_state = script.scheme_body_state(scheme.as_str());
            debug!(
                "npc({instance}) body state({body_state}) for mob({})",
                scheme.as_str()
            );
            script.set_npc_body_state(instance, Some(body_state));
        });
    }
}

/// Applies the `Wld_SetMobRoutine` states of the current time to the nearby mobs.
#[allow(clippy::type_complexity)]
pub(super) fn apply_mob_routines(
    gothic_script: Option<Res<ScriptResource>>,
    game_time: Res<GameTime>,
    mut mobs: Query<(&mut MobPose, &MobBase), With<GameMob>>,
    newly_spawned: Query<(), Added<GameMob>>,
    mut last_minutes: Local<Option<u32>>,
) {
    let perf = perf_debug!();
    let Some(gothic_script) = gothic_script else {
        return;
    };
    let minutes = game_time.minutes_of_day();
    // The schedule only changes per in-game minute. Mobs that just spawned
    // still need the current state applied even when the minute is unchanged.
    if *last_minutes == Some(minutes) && newly_spawned.is_empty() {
        return;
    }
    *last_minutes = Some(minutes);
    let routines = {
        let script = gothic_script.lock_script();
        let routines = &script.get_loaded_state().mob_routines;
        if routines.is_empty() {
            return;
        }
        routines.clone()
    };
    perf.increment_tag("routines", routines.len() as u64);
    let mut states: Vec<(String, i32)> = Vec::new();
    for routine in &routines {
        if states
            .iter()
            .any(|(scheme, _)| scheme.eq_ignore_ascii_case(&routine.mob_name))
        {
            continue;
        }
        states.push((routine.mob_name.clone(), 0));
    }
    for (scheme, state) in &mut states {
        *state = routine_state_at(&routines, scheme, minutes).unwrap_or(0);
    }
    perf.increment_tag("states", states.len() as u64);
    for (mut pose, base) in &mut mobs {
        perf.increment_tag("mobs", 1);
        // Mobs without a schedule keep the state the interaction gave them.
        let Some((_, state)) = states
            .iter()
            .find(|(scheme, _)| scheme.eq_ignore_ascii_case(&pose.scheme))
        else {
            continue;
        };
        if pose.state == *state {
            continue;
        }
        perf.increment_tag("changed", 1);
        debug!(
            "mob({}) scheme({}) routine state {} -> {state}",
            base.focus_name, pose.scheme, pose.state
        );
        pose.state = *state;
    }
}

/// State of the last schedule entry at or before `minutes`, the last entry when
/// every entry is still ahead, matching the engine `MobStates` semantics.
pub(super) fn routine_state_at(
    routines: &[MobRoutineEntry],
    scheme: &str,
    minutes: u32,
) -> Option<i32> {
    let mut active: Option<(u32, i32)> = None;
    let mut latest: Option<(u32, i32)> = None;
    for routine in routines {
        if !routine.mob_name.eq_ignore_ascii_case(scheme) {
            continue;
        }
        let at = (routine.hour.max(0) as u32) * 60 + routine.minute.max(0) as u32;
        if latest.is_none_or(|(latest_at, _)| at >= latest_at) {
            latest = Some((at, routine.state));
        }
        if at <= minutes && active.is_none_or(|(active_at, _)| at >= active_at) {
            active = Some((at, routine.state));
        }
    }
    active.or(latest).map(|(_, state)| state)
}

/// Animation of a mob in `state`, `None` when the mob has no such animation file.
pub fn mob_state_animation(
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
    stem: &str,
    state: i32,
) -> Option<Handle<AnimationData>> {
    let animation = format!("S_S{state}");
    if !files.0.contains(&animation_file_name(stem, &animation)) {
        return None;
    }
    Some(handles.get_animation_handle(asset_server, &get_animation_path(stem, &animation)))
}

/// Transition `<STEM>-T_S<from>_2_S<to>.MAN`, if the archive has it.
fn mob_transition_animation(
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
    stem: &str,
    from: i32,
    to: i32,
) -> Option<(String, Handle<AnimationData>)> {
    let animation = format!("T_S{from}_2_S{to}");
    if !files.0.contains(&animation_file_name(stem, &animation)) {
        return None;
    }
    let handle = handles.get_animation_handle(asset_server, &get_animation_path(stem, &animation));
    Some((animation, handle))
}

/// Plays the state transition then the `<STEM>-S_S<n>.MAN` loop of the mob state.
#[allow(clippy::type_complexity, clippy::cognitive_complexity)]
pub(super) fn apply_mob_animations(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    animation_files: Option<Res<AnimationFiles>>,
    mut handles: ResMut<CachedAssetHandles>,
    mut mobs: Query<(
        Entity,
        &MobPose,
        &MobBase,
        &mut MobAnimation,
        &mut ZenGinModelComponent,
        Option<&mut AnimationController>,
    )>,
) {
    let _perf = perf_debug!();
    let Some(animation_files) = animation_files else {
        return;
    };
    for (entity, pose, base, mut animation, mut component, controller) in &mut mobs {
        if animation.state == pose.state {
            continue;
        }
        let from = animation.state;
        let state = pose.state;
        animation.state = state;

        if controller.is_some()
            && let Some((transition, handle)) = mob_transition_animation(
                &animation_files,
                &mut handles,
                &asset_server,
                &animation.stem,
                from,
                state,
            )
        {
            component.animation_handle = Some(handle.clone());
            if let Some(mut controller) = controller {
                controller.queue_next(handle, true);
                commands.entity(entity).insert(MobStateTransition {
                    expected: transition.clone(),
                    to: state,
                });
            }
            debug!(
                "mob({}) transition({transition}) stem({})",
                base.focus_name, animation.stem
            );
            continue;
        }

        commands.entity(entity).remove::<MobStateTransition>();
        let Some(handle) = mob_state_animation(
            &animation_files,
            &mut handles,
            &asset_server,
            &animation.stem,
            state,
        ) else {
            debug!(
                "mob({}) has no animation for state({state})",
                base.focus_name
            );
            continue;
        };
        component.animation_handle = Some(handle.clone());
        if let Some(mut controller) = controller {
            controller.queue_next(handle, true);
        }
        debug!(
            "mob({}) animation state({state}) stem({})",
            base.focus_name, animation.stem
        );
    }
}

/// Queues the state loop once the transition of a mob state change ends.
pub(super) fn advance_mob_state_transition(
    mut commands: Commands,
    mut ends: MessageReader<AnimationEnds>,
    files: Res<AnimationFiles>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    mut mobs: Query<(
        &MobAnimation,
        &MobStateTransition,
        Option<&mut AnimationController>,
    )>,
) {
    let _perf = perf_debug!();
    for end in ends.read() {
        let Ok((animation, transition, controller)) = mobs.get_mut(end.who) else {
            continue;
        };
        let Some(path) = Handle::path(&end.what_animation) else {
            continue;
        };
        let Some(ended) = animation_name_from_path(path.path()) else {
            continue;
        };
        if ended != transition.expected {
            continue;
        }
        if let Some(mut controller) = controller
            && let Some(handle) = mob_state_animation(
                &files,
                &mut handles,
                &asset_server,
                &animation.stem,
                transition.to,
            )
        {
            controller.queue_next(handle, true);
        }
        commands.entity(end.who).remove::<MobStateTransition>();
    }
}

/// Publishes the mob table for `Wld_IsMobAvailable`/`Wld_GetMobState`.
pub(super) fn sync_script_mobs(
    gothic_script: Option<Res<ScriptResource>>,
    mobs: Query<(&MobPose, &GlobalTransform, Option<&MobOccupant>), With<GameMob>>,
    mut initialized: Local<bool>,
    added_occupancy: Query<(), Added<MobOccupant>>,
    changed_mobs: Query<(), Changed<MobPose>>,
    mut removed_occupancy: RemovedComponents<MobOccupant>,
) {
    let _perf = perf_debug!();
    let occupancy_removed = removed_occupancy.read().count() > 0;
    let dirty = !*initialized
        || occupancy_removed
        || !added_occupancy.is_empty()
        || !changed_mobs.is_empty();
    if !dirty {
        return;
    }
    let Some(gothic_script) = gothic_script else {
        return;
    };
    let snapshot = mobs
        .iter()
        .map(|(pose, mob_tr, occupant)| {
            (
                pose.scheme.to_lowercase(),
                ScriptMob {
                    position: mob_tr.translation(),
                    occupied: occupant.is_some(),
                    state: pose.state,
                },
            )
        })
        .collect();
    gothic_script.lock_script().set_mobs(snapshot);
    *initialized = true;
}
