//! Bridges changes produced inside the script vm to the ECS. The script appends
//! change records to its state, `send_script_changes` drains them into Bevy
//! messages and the matching `apply_*` systems turn them into component changes
//! on the affected entities.

use std::sync::Arc;

use bevy::prelude::*;

use crate::script::bevy_messages::ScriptMessages;
use crate::script::component::{ScriptResource, ScriptSymbolName};
use crate::script::control::{ScriptControlInbox, handle_sim_control};
use crate::script::messages::{
    EquipmentHandles, ItemChanged, ItemEntitiesChanged, JournalChange, NpcChanged,
    NpcEntitiesChanged,
};
use crate::script::output::{BevyScriptOutput, ScriptOutputHandle, ScriptOutputResource};
use crate::script::worker::ScriptCallWorker;
use dev_util::external_messages::{ExternalMessageAppExt, pump_external_messages};
use dev_util::perf_debug;
use dev_util::warn_once;
use zengin_protocol::InstanceId;
use zengin_sim::state::{
    OverlayRequest, ScriptSignals, TALENTS_MAX, WeaponClass, WeaponKind, WeaponMode,
};
use zengin_sim::{ItemHandle, JournalAction, JournalSection, JournalStatus, NpcHandle};
use zengin_world::messages::{
    AlignToWpChange, AnimationChange, AttackChange, ChapterIntro, ClearAiQueueChange, DialogClose,
    DialogOutputChange, DodgeChange, FinishingMoveChange, FleeChange, GotoChange, GotoFpChange,
    GotoNpcChange, InventoryGain, NpcFlowMessage, OverlayChange, PassivePerception, PrintLine,
    ProcessInfosChange, RefreshJournalTopics, ScreenMessage, ScriptNpcDeath, ScriptSound,
    SetGameTime, ShowDocument, StandUpChange, StartStateChange, SvmLine, TurnToNpcChange,
    UseItemStateChange, UseMobChange, WaitChange,
};
use zengin_world::{
    AppState, GameItem, GameLogEntry, GameNpc, ItemData, ItemObjectId, NpcScriptStats, NpcStats,
    PlayerCharacter, WorldSpawnMessages,
};
use zengin_world::{GameTime, PendingScriptTriggers, VobTrigger, VobUntrigger, advance_game_time};
use zengin_world::{InstanceIndex, InstanceIndexUpdated};
use zengin_world::{
    NpcArmorItem, NpcArmorVisual, NpcEquippedWeapon, NpcHealth, NpcLookAt, NpcOverlay,
    NpcRoutineSchedule, NpcTalentOverlay, NpcUnconsciousMarker, NpcWalkMode, NpcWeaponMode,
    overlay_scheme, talent_overlay,
};
use zengin_world::{
    ScriptChangesApplied, ScriptOutputFlush, SimConnection, SimEffects, pump_sim_effects,
};

pub struct ScriptBridgePlugin;

impl Plugin for ScriptBridgePlugin {
    fn build(&self, app: &mut App) {
        // The world loader and the script share one `SpawnFromSavedObject`
        // queue; the ECS inbox is keyed by message type, so a second
        // `add_external_message` would orphan this sender.
        let spawn_objects = app.world().resource::<WorldSpawnMessages>().objects.clone();
        let (effects_out, effects_in) = zengin_protocol::effect_channel();
        let (control, control_in) = zengin_protocol::control_channel();
        app.insert_resource(SimConnection::new(effects_out, effects_in, control));
        app.insert_resource(ScriptControlInbox::new(control_in));
        app.add_systems(First, handle_sim_control);
        app.add_message::<SimEffects>();
        let messages = ScriptMessages {
            align_to_wp: app.add_external_message::<AlignToWpChange>(),
            overlay: app.add_external_message::<OverlayChange>(),
            goto: app.add_external_message::<GotoChange>(),
            goto_fp: app.add_external_message::<GotoFpChange>(),
            goto_npc: app.add_external_message::<GotoNpcChange>(),
            attack: app.add_external_message::<AttackChange>(),
            finishing_move: app.add_external_message::<FinishingMoveChange>(),
            dialog_output: app.add_external_message::<DialogOutputChange>(),
            turn_to_npc: app.add_external_message::<TurnToNpcChange>(),
            process_infos: app.add_external_message::<ProcessInfosChange>(),
            animation: app.add_external_message::<AnimationChange>(),
            start_state: app.add_external_message::<StartStateChange>(),
            use_mob: app.add_external_message::<UseMobChange>(),
            use_item_state: app.add_external_message::<UseItemStateChange>(),
            wait: app.add_external_message::<WaitChange>(),
            stand_up: app.add_external_message::<StandUpChange>(),
            dodge: app.add_external_message::<DodgeChange>(),
            flee: app.add_external_message::<FleeChange>(),
            clear_ai_queue: app.add_external_message::<ClearAiQueueChange>(),
            spawn_objects,
            inventory_gains: app.add_external_message::<InventoryGain>(),
            screen_messages: app.add_external_message::<ScreenMessage>(),
            print_lines: app.add_external_message::<PrintLine>(),
            sounds: app.add_external_message::<ScriptSound>(),
            svm: app.add_external_message::<SvmLine>(),
            passive_perception: app.add_external_message::<PassivePerception>(),
            journal_changes: app.add_external_message::<JournalChange>(),
            refresh_journal_topics: app.add_external_message::<RefreshJournalTopics>(),
            show_document: app.add_external_message::<ShowDocument>(),
            vob_triggers: app.add_external_message_unpumped::<VobTrigger>(),
            vob_untriggers: app.add_external_message_unpumped::<VobUntrigger>(),
            game_time: app.add_external_message::<SetGameTime>(),
            npc_deaths: app.add_external_message::<ScriptNpcDeath>(),

            npc_flow: app.add_external_message::<NpcFlowMessage>(),

            signals: ScriptSignals::default(),
        };
        app.insert_resource(ScriptOutputResource(ScriptOutputHandle::new(Arc::new(
            BevyScriptOutput::new(messages.clone()),
        ))));
        app.insert_resource(messages);

        app.add_message::<NpcChanged>();
        app.add_message::<NpcEntitiesChanged>();
        app.add_message::<ItemChanged>();
        app.add_message::<ItemEntitiesChanged>();
        app.add_message::<DialogClose>();
        app.add_message::<ChapterIntro>();
        app.add_systems(
            Update,
            (
                pump_external_messages::<AlignToWpChange>,
                pump_external_messages::<GotoChange>,
                pump_external_messages::<GotoFpChange>,
                pump_external_messages::<GotoNpcChange>,
                pump_external_messages::<AttackChange>,
                pump_external_messages::<DialogOutputChange>,
                pump_external_messages::<TurnToNpcChange>,
                pump_external_messages::<UseMobChange>,
                pump_external_messages::<UseItemStateChange>,
                pump_external_messages::<ShowDocument>,
                pump_script_triggers,
                pump_external_messages::<WaitChange>,
                pump_external_messages::<StandUpChange>,
                pump_external_messages::<DodgeChange>,
                pump_external_messages::<FleeChange>,
            )
                .in_set(ScriptOutputFlush),
        );
        app.add_systems(
            Update,
            (
                sync_script_clock,
                apply_script_requests,
                send_npc_changes,
                expand_npc_changes,
                send_item_changes,
                expand_item_changes,
                log_inventory_gains,
                log_print_lines,
                log_journal_changes,
                forward_chapter_intro,
                sync_npc_routine_entry,
                sync_npc_look_at,
                sync_npc_weapon_mode,
                sync_npc_walk_mode,
                sync_npc_equipped_weapon,
                sync_npc_armor,
                sync_npc_health,
                sync_npc_talent_overlay,
                apply_overlay_changes,
                seed_npc_components_on_add,
            )
                .chain()
                .in_set(ScriptChangesApplied)
                .after(advance_game_time)
                .after(InstanceIndexUpdated)
                .run_if(in_state(AppState::InGame)),
        );
        // Runs outside `InGame` too: the world load waits for its
        // `SimEffect::WorldLoaded` reply on the loading screen.
        app.add_systems(
            Update,
            pump_sim_effects
                .in_set(ScriptChangesApplied)
                .after(advance_game_time)
                .after(InstanceIndexUpdated),
        );
        app.add_systems(
            Update,
            sync_npc_knocked_out
                .in_set(ScriptChangesApplied)
                .after(expand_npc_changes)
                .after(advance_game_time)
                .after(InstanceIndexUpdated)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            sync_npc_script_stats
                .in_set(ScriptChangesApplied)
                .after(expand_npc_changes)
                .after(InstanceIndexUpdated)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            (
                seed_item_data_on_add,
                sync_item_data.after(expand_item_changes),
                sync_npc_stats.after(expand_npc_changes),
            )
                .in_set(ScriptChangesApplied)
                .after(InstanceIndexUpdated)
                .run_if(in_state(AppState::InGame)),
        );
    }
}

/// Exposes the running clock to the script host (`Wld_GetDay` and the refuse
/// talk deadline).
fn sync_script_clock(
    time: Res<Time>,
    game_time: Res<GameTime>,
    gothic_script: Res<ScriptResource>,
) {
    let _perf = perf_debug!();
    let clock = gothic_script.clock();
    clock.set_game_day(game_time.day.saturating_sub(1));
    clock.set_game_minutes_of_day(game_time.minutes_of_day());
    clock.set_world_seconds(time.elapsed_secs_f64());
}

/// Forwards `wld_sendtrigger`/`wld_senduntrigger` outputs. Before `InGame` the
/// trigger entities do not exist and the message buffers rotate every frame, so
/// the events are kept until the world is playable.
fn pump_script_triggers(
    messages: Res<ScriptMessages>,
    state: Res<State<AppState>>,
    mut pending: ResMut<PendingScriptTriggers>,
    mut triggers: MessageWriter<VobTrigger>,
    mut untriggers: MessageWriter<VobUntrigger>,
) {
    let in_game = *state.get() == AppState::InGame;
    if in_game {
        for event in pending.triggers.drain(..) {
            triggers.write(event);
        }
        for event in pending.untriggers.drain(..) {
            untriggers.write(event);
        }
    }
    for event in messages.vob_triggers.take() {
        if in_game {
            triggers.write(event);
        } else {
            pending.triggers.push(event);
        }
    }
    for event in messages.vob_untriggers.take() {
        if in_game {
            untriggers.write(event);
        } else {
            pending.untriggers.push(event);
        }
    }
}

/// Applies the script requests that cannot be a plain message: closing the
/// dialog flips a flag and `Npc_ExchangeRoutine` has to call back into the vm.
///
/// `Npc_ExchangeRoutine` cannot run its `Rtn_*` function from inside the host
/// import (wasmtime traps on re-entrancy), so it is resolved on the worker: the
/// function refills the npc's routine entries.
fn apply_script_requests(
    mut dialog_close: MessageWriter<DialogClose>,
    gothic_script: Res<ScriptResource>,
    worker: Res<ScriptCallWorker>,
    messages: Res<ScriptMessages>,
) {
    let _perf = perf_debug!();
    let close_requested = messages.signals.take_close_dialog();
    let exchanges_requested = messages.signals.take_routine_exchanges();
    if !close_requested && !exchanges_requested {
        return;
    }
    let (close, exchanges) = {
        let mut script = gothic_script.lock_script();
        (script.take_close_dialog(), script.drain_routine_exchanges())
    };
    if close {
        dialog_close.write(DialogClose);
    }
    for exchange in exchanges {
        worker.run(move |script| {
            script.exchange_routine(exchange.instance_id, &exchange.routine_name);
        });
    }
}

/// Drains npc data edits recorded by the script and forwards them as messages.
fn send_npc_changes(
    mut changed: MessageWriter<NpcChanged>,
    gothic_script: Res<ScriptResource>,
    messages: Res<ScriptMessages>,
) {
    let _perf = perf_debug!();
    if !messages.signals.take_npc_changed() {
        return;
    }
    let mut script = gothic_script.lock_script();
    let changed_ids = script.drain_npc_changes();
    if changed_ids.is_empty() {
        return;
    }
    let drained: Vec<NpcChanged> = changed_ids
        .into_iter()
        .filter_map(|instance_id| {
            let handle = script.npc_handle(instance_id)?;
            let equipment = equipment_handles(&mut script, instance_id);
            Some(NpcChanged {
                instance_id,
                handle,
                equipment,
            })
        })
        .collect();
    drop(script);
    for change in drained {
        changed.write(change);
    }
}

fn equipment_handles(
    script: &mut zengin_sim::manager::ScriptManager,
    instance: InstanceId,
) -> EquipmentHandles {
    let (melee, ranged, armor) = {
        let Some(state) = script.npc_state(instance) else {
            return EquipmentHandles::default();
        };
        (
            state.equipment.melee,
            state.equipment.ranged,
            state.equipment.armor,
        )
    };
    let mut unresolved = false;
    EquipmentHandles {
        melee: resolve_equipment_item(script, melee, &mut unresolved),
        ranged: resolve_equipment_item(script, ranged, &mut unresolved),
        armor: resolve_equipment_item(script, armor, &mut unresolved),
        unresolved,
    }
}

fn resolve_equipment_item(
    script: &mut zengin_sim::manager::ScriptManager,
    item: Option<ItemObjectId>,
    unresolved: &mut bool,
) -> Option<ItemHandle> {
    let item = item?;
    let handle = script.item_handle(item.instance());
    if handle.is_none() {
        *unresolved = true;
    }
    handle
}

/// Resolves the entities carrying a changed npc instance.
fn expand_npc_changes(
    mut changes: MessageReader<NpcChanged>,
    mut entities_changed: MessageWriter<NpcEntitiesChanged>,
    index: Res<InstanceIndex>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let entities = index.npcs(change.instance_id);
        if entities.is_empty() {
            continue;
        }
        entities_changed.write(NpcEntitiesChanged {
            handle: change.handle.clone(),
            equipment: change.equipment.clone(),
            entities: entities.to_vec(),
        });
    }
}

/// Drains item data edits recorded by the script and forwards them as messages.
fn send_item_changes(
    mut changed: MessageWriter<ItemChanged>,
    gothic_script: Res<ScriptResource>,
    messages: Res<ScriptMessages>,
) {
    let _perf = perf_debug!();
    if !messages.signals.take_item_changed() {
        return;
    }
    let mut script = gothic_script.lock_script();
    let changed_ids = script.drain_item_changes();
    if changed_ids.is_empty() {
        return;
    }
    for instance_id in changed_ids {
        // Resolve the typed members into the runtime strings the consumers read.
        script.refresh_item_runtime(instance_id);
        if let Some(handle) = script.item_handle(instance_id) {
            changed.write(ItemChanged {
                instance_id,
                handle,
            });
        }
    }
}

/// Resolves the entities carrying a changed item instance.
fn expand_item_changes(
    mut changes: MessageReader<ItemChanged>,
    mut entities_changed: MessageWriter<ItemEntitiesChanged>,
    index: Res<InstanceIndex>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let entities = index.items(change.instance_id);
        if entities.is_empty() {
            continue;
        }
        entities_changed.write(ItemEntitiesChanged {
            handle: change.handle.clone(),
            entities: entities.to_vec(),
        });
    }
}

/// Forwards the chapter splash the script requested as an ECS message.
fn forward_chapter_intro(
    mut chapter_intro: MessageWriter<ChapterIntro>,
    gothic_script: Res<ScriptResource>,
    messages: Res<ScriptMessages>,
) {
    let _perf = perf_debug!();
    if !messages.signals.take_chapter_intro() {
        return;
    }
    let mut script = gothic_script.lock_script();
    if let Some(intro) = script.drain_chapter_intro() {
        chapter_intro.write(ChapterIntro {
            title: intro.title,
            subtitle: intro.subtitle,
            texture: intro.texture,
            sound: intro.sound,
            time_ms: intro.time_ms,
        });
    }
}

/// Shows the items the player's inventory gained through the script in the
/// bottom-left game log.
fn log_inventory_gains(
    mut gains: MessageReader<InventoryGain>,
    mut game_log: MessageWriter<GameLogEntry>,
) {
    let _perf = perf_debug!();
    if gains.is_empty() {
        return;
    }
    for gain in gains.read() {
        let name = if gain.display_name.is_empty() {
            gain.item.instance().value().to_string()
        } else {
            gain.display_name.clone()
        };
        game_log.write(GameLogEntry {
            text: format!("{name} x{}", gain.count),
        });
        info!(
            "Player({}) received item({}) x{}",
            gain.npc.value(),
            name,
            gain.count
        );
    }
}

fn log_print_lines(mut lines: MessageReader<PrintLine>, mut game_log: MessageWriter<GameLogEntry>) {
    let _perf = perf_debug!();
    for line in lines.read() {
        game_log.write(GameLogEntry {
            text: line.text.clone(),
        });
    }
}

/// Shows the journal (quest log) changes the script made in the bottom-left
/// game log.
fn log_journal_changes(
    mut changes: MessageReader<JournalChange>,
    mut game_log: MessageWriter<GameLogEntry>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let action = match &change.action {
            JournalAction::Created { section } => format!(
                "created, section {}",
                match section {
                    JournalSection::Mission => "mission",
                    JournalSection::Note => "note",
                }
            ),
            JournalAction::Status(status) => format!(
                "status {}",
                match status {
                    JournalStatus::Running => "running",
                    JournalStatus::Success => "success",
                    JournalStatus::Failed => "failed",
                    JournalStatus::Obsolete => "obsolete",
                }
            ),
            JournalAction::Entry(entry) => format!("entry: {entry}"),
        };
        game_log.write(GameLogEntry {
            text: format!("Journal: {} — {action}", change.topic),
        });
    }
}

/// Refreshes the active routine entry on the entities of a changed npc. The
/// entry is derived from the current minute, the same way the minute-change
/// seeder does it.
fn sync_npc_routine_entry(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    game_time: Res<GameTime>,
    npcs: Query<&zengin_world::RoutineEntry>,
) {
    let _perf = perf_debug!();
    let minutes = game_time.minutes_of_day();
    for change in changes.read() {
        let (active, schedule) = {
            let runtime = change
                .handle
                .runtime()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                runtime.get_routine_entry(minutes).cloned(),
                NpcRoutineSchedule(runtime.routine.entries.clone()),
            )
        };
        for &entity in &change.entities {
            commands.entity(entity).try_insert(schedule.clone());
            let current = npcs.get(entity).ok();
            let needs_update = match (&active, current) {
                (Some(active), Some(current)) => active != &current.0,
                (None, None) => false,
                _ => true,
            };
            if !needs_update {
                continue;
            }
            set_routine_entry(&mut commands, entity, active.as_ref());
        }
    }
}

/// Inserts the active routine entry on the entity, or removes the component when
/// the instance has no routine entry active. Index tracked entities may have
/// been despawned earlier in the same frame, so the commands must not panic on
/// despawned entities.
fn set_routine_entry(
    commands: &mut Commands,
    entity: Entity,
    active: Option<&zengin_sim::state::RoutineEntry>,
) {
    match active {
        Some(active) => {
            commands
                .entity(entity)
                .try_insert(zengin_world::RoutineEntry(active.clone()));
        }
        None => {
            commands
                .entity(entity)
                .try_remove::<zengin_world::RoutineEntry>();
        }
    }
}

/// Refreshes the look-at target of the entities of a changed npc.
fn sync_npc_look_at(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    index: Res<InstanceIndex>,
    npcs: Query<&NpcLookAt>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let target = change
            .handle
            .runtime()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .live
            .look_at
            .and_then(|id| index.npcs(id).first().copied());
        for &entity in &change.entities {
            if npcs.get(entity).ok().map(|look_at| look_at.0) == target {
                continue;
            }
            set_look_at(&mut commands, entity, target);
        }
    }
}

/// Inserts the look-at target entity on the entity, or removes the component
/// when the npc looks at nothing.
fn set_look_at(commands: &mut Commands, entity: Entity, target: Option<Entity>) {
    match target {
        Some(target) => {
            commands.entity(entity).try_insert(NpcLookAt(target));
        }
        None => {
            commands.entity(entity).try_remove::<NpcLookAt>();
        }
    }
}

/// Refreshes the weapon mode component of the entities of a changed npc.
fn sync_npc_weapon_mode(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<&NpcWeaponMode>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let mode = change
            .handle
            .runtime()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .equipment
            .weapon_mode;
        for &entity in &change.entities {
            if npcs.get(entity).ok().map(|current| current.0) == mode {
                continue;
            }
            set_weapon_mode(&mut commands, entity, mode);
        }
    }
}

/// Refreshes the walk mode component of the entities of a changed npc.
fn sync_npc_walk_mode(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<&NpcWalkMode>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let mode = change
            .handle
            .runtime()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .live
            .walk_mode;
        for &entity in &change.entities {
            if npcs.get(entity).is_ok_and(|current| current.0 == mode) {
                continue;
            }
            commands.entity(entity).try_insert(NpcWalkMode(mode));
        }
    }
}

/// Inserts the weapon mode on the entity, or removes the component when the npc
/// has no weapon mode.
fn set_weapon_mode(commands: &mut Commands, entity: Entity, mode: Option<WeaponMode>) {
    match mode {
        Some(mode) => {
            commands.entity(entity).try_insert(NpcWeaponMode(mode));
        }
        None => {
            commands.entity(entity).try_remove::<NpcWeaponMode>();
        }
    }
}

/// Refreshes the equipped weapons component of the entities of a changed npc.
/// Mirrors the item runtime data onto newly spawned item entities.
fn seed_item_data_on_add(
    mut commands: Commands,
    items: Query<(Entity, &GameItem), Added<GameItem>>,
    gothic_script: Res<ScriptResource>,
) {
    let _perf = perf_debug!();
    for (entity, item) in &items {
        let script = gothic_script.lock_script();
        let Some(runtime) = script.item_state(item.instance_id()) else {
            continue;
        };
        commands
            .entity(entity)
            .try_insert(item_data_from_runtime(&runtime));
    }
}

/// Mirrors item changes onto the entities carrying the instance.
fn sync_item_data(
    mut commands: Commands,
    mut changes: MessageReader<ItemEntitiesChanged>,
    items: Query<&ItemData>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let data = item_data(change.handle.runtime());
        for &entity in &change.entities {
            if items.get(entity).ok() == Some(&data) {
                continue;
            }
            commands.entity(entity).try_insert(data.clone());
        }
    }
}

fn item_data(runtime: &std::sync::RwLock<zengin_sim::state::ItemRuntime>) -> ItemData {
    let runtime = runtime
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    item_data_from_runtime(&runtime)
}

fn item_data_from_runtime(runtime: &zengin_sim::state::ItemRuntime) -> ItemData {
    ItemData {
        name: runtime.name.clone(),
        visual: runtime.visual.clone(),
        visual_change: runtime.visual_change.clone(),
    }
}

/// Mirrors the script character-sheet values used by the stats menu.
fn sync_npc_stats(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<&NpcStats>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let stats = npc_stats_from_handle(&change.handle);
        for &entity in &change.entities {
            if npcs.get(entity).is_ok_and(|current| *current == stats) {
                continue;
            }
            commands.entity(entity).try_insert(stats.clone());
        }
    }
}

fn npc_stats_from_handle(handle: &NpcHandle) -> NpcStats {
    let typed = handle
        .typed()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let runtime = handle
        .runtime()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut talent_skills = [0; TALENTS_MAX];
    for (index, slot) in talent_skills.iter_mut().enumerate() {
        *slot = runtime.talents.skill(index as i32);
    }
    NpcStats {
        guild: typed.guild,
        level: typed.level,
        exp: typed.exp,
        exp_next: typed.exp_next,
        lp: typed.lp,
        protection: typed.protection,
        strength: typed.strength,
        dexterity: typed.dexterity,
        mana: typed.mana,
        mana_max: typed.mana_max,
        hitpoints: typed.hitpoints,
        hitpoints_max: typed.hitpoints_max,
        hitchance: typed.hitchance,
        talent_skills,
    }
}

/// Mirrors the script combat/perception values used by ECS decisions.
fn sync_npc_script_stats(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<&NpcScriptStats>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let stats = {
            let typed = change
                .handle
                .typed()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            NpcScriptStats {
                fight_tactic: typed.fight_tactic,
                senses_range: typed.senses_range as f32,
            }
        };
        for &entity in &change.entities {
            if npcs.get(entity).is_ok_and(|current| *current == stats) {
                continue;
            }
            commands.entity(entity).try_insert(stats);
        }
    }
}

fn sync_npc_equipped_weapon(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<&NpcEquippedWeapon>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        if change.equipment.unresolved {
            warn_once!("Equipped weapon item handle is not available yet");
            continue;
        }
        let equipped = equipped_weapon(&change.equipment);
        for &entity in &change.entities {
            let needs_update = match (&equipped, npcs.get(entity).ok()) {
                (Some(equipped), Some(current)) => equipped != current,
                (None, None) => false,
                _ => true,
            };
            if !needs_update {
                continue;
            }
            set_equipped_weapon(&mut commands, entity, equipped.clone());
        }
    }
}

fn equipped_weapon(equipment: &EquipmentHandles) -> Option<NpcEquippedWeapon> {
    let melee = equipment.melee.as_ref();
    let ranged = equipment.ranged.as_ref();
    if melee.is_none() && ranged.is_none() {
        return None;
    }
    let melee_class = melee.and_then(|handle| {
        let typed = handle
            .typed()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        WeaponClass::from_item_flags(typed.flags)
    });
    let ranged_kind = ranged
        .and_then(|handle| {
            let runtime = handle
                .runtime()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            WeaponKind::from_symbol_name(&runtime.name.to_lowercase())
        })
        .filter(|kind| *kind != WeaponKind::Melee);
    let melee_visual = melee.map(|handle| {
        handle
            .runtime()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .chosen_visual()
            .to_string()
    });
    let ranged_visual = ranged.map(|handle| {
        handle
            .runtime()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .chosen_visual()
            .to_string()
    });
    Some(NpcEquippedWeapon {
        melee: melee.map(ItemHandle::object_id),
        ranged: ranged.map(ItemHandle::object_id),
        melee_class,
        ranged_kind,
        melee_visual,
        ranged_visual,
    })
}

/// Refreshes the armor component of the entities of a changed npc.
fn sync_npc_armor(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<&NpcArmorItem>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        if change.equipment.unresolved {
            warn_once!("Armor item handle is not available yet");
            continue;
        }
        let armor = change.equipment.armor.as_ref();
        let armor_visual = armor.map(|handle| {
            handle
                .runtime()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .chosen_visual()
                .to_string()
        });
        let armor_id = armor.map(ItemHandle::object_id);
        for &entity in &change.entities {
            let current_id = npcs.get(entity).ok().and_then(|current| current.0);
            if current_id == armor_id {
                continue;
            }
            commands
                .entity(entity)
                .try_insert((NpcArmorItem(armor_id), NpcArmorVisual(armor_visual.clone())));
        }
    }
}

/// Inserts the equipped weapons on the entity, or removes the component when
/// the npc has none equipped.
fn set_equipped_weapon(
    commands: &mut Commands,
    entity: Entity,
    equipped: Option<NpcEquippedWeapon>,
) {
    match equipped {
        Some(equipped) => {
            commands.entity(entity).try_insert(equipped);
        }
        None => {
            commands.entity(entity).try_remove::<NpcEquippedWeapon>();
        }
    }
}

/// Talent overlay of an npc handle, read on the bridge side so ECS systems do
/// not touch the handle.
pub(crate) fn talent_overlay_for_handle(handle: &NpcHandle) -> NpcTalentOverlay {
    let (one_hand, two_hand) = {
        let runtime = handle
            .runtime()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            runtime.talents.skill(daedalus_typed::TALENT_1H as i32),
            runtime.talents.skill(daedalus_typed::TALENT_2H as i32),
        )
    };
    talent_overlay(one_hand, two_hand)
}

/// Refreshes the weapon skill overlay of the player's entities. Npc combat
/// keeps its FAI driven swing variety, so only the player mirrors the talent.
fn sync_npc_talent_overlay(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    players: Query<&NpcTalentOverlay, With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let mut player_entities = change
            .entities
            .iter()
            .copied()
            .filter(|entity| players.contains(*entity));
        let Some(first) = player_entities.next() else {
            continue;
        };
        let overlay = talent_overlay_for_handle(&change.handle);
        for entity in std::iter::once(first).chain(player_entities) {
            let Ok(current) = players.get(entity) else {
                continue;
            };
            if *current == overlay {
                continue;
            }
            commands.entity(entity).try_insert(overlay.clone());
        }
    }
}

/// Refreshes the hitpoints component of the entities of a changed npc.
fn sync_npc_health(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<&NpcHealth>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let (hitpoints, hitpoints_max) = {
            let typed = change
                .handle
                .typed()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (typed.hitpoints, typed.hitpoints_max)
        };
        for &entity in &change.entities {
            let needs_update = npcs.get(entity).map_or(true, |current| {
                current.hitpoints != hitpoints || current.hitpoints_max != hitpoints_max
            });
            if !needs_update {
                continue;
            }
            commands
                .entity(entity)
                .try_insert(NpcHealth::new(hitpoints, hitpoints_max));
        }
    }
}

/// Adds or removes the unconscious marker from the entities of a changed npc.
fn sync_npc_knocked_out(
    mut commands: Commands,
    mut changes: MessageReader<NpcEntitiesChanged>,
    npcs: Query<Has<NpcUnconsciousMarker>>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let (knocked_out, dead) = {
            let runtime = change
                .handle
                .runtime()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (runtime.live.knocked_out, runtime.live.dead)
        };
        // A corpse drops the marker in the death handling together with the
        // corpse marker. Removing it here first would make
        // `restore_after_unconscious` stand it up on the way to the ground.
        if dead {
            continue;
        }
        for &entity in &change.entities {
            if npcs.get(entity) == Ok(knocked_out) {
                continue;
            }
            if knocked_out {
                commands.entity(entity).try_insert(NpcUnconsciousMarker);
            } else {
                commands.entity(entity).try_remove::<NpcUnconsciousMarker>();
            }
        }
    }
}

/// Applies overlay change requests to the entities carrying the affected
/// instance ids, writing the [`NpcOverlay`] component. The overlay symbol name
/// is resolved through the script vm, which is only safe outside a running
/// script, hence this runs in `Update`.
fn apply_overlay_changes(
    mut commands: Commands,
    mut changes: MessageReader<OverlayChange>,
    index: Res<InstanceIndex>,
    gothic_script: Res<ScriptResource>,
) {
    let _perf = perf_debug!();
    if changes.is_empty() {
        return;
    }

    let mut gothic_script = gothic_script.lock_script();
    for change in changes.read() {
        let scheme = match change.request {
            OverlayRequest::Apply(id) => gothic_script
                .get_name_by_id(id)
                .map(|name| overlay_scheme(&name)),
            OverlayRequest::Remove => None,
        };
        for entity in index.npcs(change.instance_id) {
            commands
                .entity(*entity)
                .try_insert(NpcOverlay(scheme.clone()));
        }
    }
}

/// Seeds all script driven npc components on newly spawned npcs. Change messages
/// are one-shot, a runtime spawned npc never sees the messages that were
/// produced before it existed, so it catches up from the current shared state.
fn seed_npc_components_on_add(
    mut commands: Commands,
    added_npcs: Query<(Entity, &GameNpc), Added<GameNpc>>,
    index: Res<InstanceIndex>,
    game_time: Res<GameTime>,
    gothic_script: Res<ScriptResource>,
) {
    let _perf = perf_debug!();
    if added_npcs.is_empty() {
        return;
    }

    let minutes = game_time.minutes_of_day();
    for (entity, npc) in &added_npcs {
        let Some(handle) = gothic_script.lock_script().npc_handle(npc.instance_id()) else {
            continue;
        };
        let (hitpoints, hitpoints_max) = {
            let typed = handle
                .typed()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (typed.hitpoints, typed.hitpoints_max)
        };
        commands
            .entity(entity)
            .try_insert(NpcHealth::new(hitpoints, hitpoints_max));
        commands
            .entity(entity)
            .try_insert(npc_stats_from_handle(&handle));

        {
            let instance = handle
                .runtime()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            set_routine_entry(&mut commands, entity, instance.get_routine_entry(minutes));
            let target = instance
                .live
                .look_at
                .and_then(|id| index.npcs(id).first().copied());
            set_look_at(&mut commands, entity, target);
            set_weapon_mode(&mut commands, entity, instance.equipment.weapon_mode);
            commands
                .entity(entity)
                .try_insert(NpcWalkMode(instance.live.walk_mode));
        }
        let (equipment, symbol_name) = {
            let mut script = gothic_script.lock_script();
            let symbol_name = script.instance_symbol_name(npc.instance_id());
            let equipment = equipment_handles(&mut script, npc.instance_id());
            (equipment, symbol_name)
        };
        if let Some(symbol_name) = symbol_name {
            commands
                .entity(entity)
                .try_insert(ScriptSymbolName(symbol_name));
        }
        if equipment.unresolved {
            warn_once!("Equipped item handle is not available yet");
        }
        let armor_id = equipment.armor.as_ref().map(ItemHandle::object_id);
        let armor_visual = equipment.armor.as_ref().map(|handle| {
            handle
                .runtime()
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .chosen_visual()
                .to_string()
        });
        commands
            .entity(entity)
            .try_insert((NpcArmorItem(armor_id), NpcArmorVisual(armor_visual)));
        let equipped = equipped_weapon(&equipment);
        set_equipped_weapon(&mut commands, entity, equipped);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, RwLock};

    use daedalus_typed::Item;

    use super::*;
    use zengin_protocol::InstanceId;
    use zengin_sim::state::ItemRuntime;

    #[derive(Resource)]
    struct TestGain(ItemObjectId);

    #[derive(Resource, Default)]
    struct CapturedLog(Vec<String>);

    fn send_gain(mut gains: MessageWriter<InventoryGain>, gain: Res<TestGain>) {
        gains.write(InventoryGain {
            npc: InstanceId::new(InstanceId::FIRST + 1).expect("npc id"),
            item: gain.0,
            count: 2,
            display_name: "Test item".to_string(),
        });
    }

    fn capture_log(mut entries: MessageReader<GameLogEntry>, mut captured: ResMut<CapturedLog>) {
        captured
            .0
            .extend(entries.read().map(|entry| entry.text.clone()));
    }

    #[test]
    fn inventory_gain_uses_the_item_display_name() {
        let mut app = App::new();
        app.add_message::<InventoryGain>();
        app.add_message::<GameLogEntry>();
        app.init_resource::<CapturedLog>();

        let instance = InstanceId::new(InstanceId::FIRST + 7).expect("instance id");
        let object = ItemObjectId::from_instance(instance).expect("object id");
        app.insert_resource(TestGain(object));
        app.add_systems(
            Update,
            (send_gain, log_inventory_gains, capture_log).chain(),
        );

        app.update();

        assert_eq!(
            app.world().resource::<CapturedLog>().0,
            ["Test item x2".to_string()]
        );
    }

    #[test]
    fn item_data_mirrors_the_runtime_visual() {
        let mut app = App::new();
        app.add_message::<ItemEntitiesChanged>();
        app.add_systems(Update, sync_item_data);

        let entity = app.world_mut().spawn_empty().id();
        let object = ItemObjectId::new(InstanceId::FIRST + 42).expect("object id");
        let handle = ItemHandle::new(
            object,
            Arc::new(RwLock::new(Item::default())),
            Arc::new(RwLock::new(ItemRuntime {
                name: "ITMI_TEST".to_string(),
                visual: "VISUAL".to_string(),
                visual_change: Some("VISUAL_CHANGE".to_string()),
                ..default()
            })),
        );
        app.world_mut()
            .resource_mut::<Messages<ItemEntitiesChanged>>()
            .write(ItemEntitiesChanged {
                handle,
                entities: vec![entity],
            });

        app.update();

        let data = app.world().get::<ItemData>(entity).expect("item data");
        assert_eq!(data.name, "ITMI_TEST");
        assert_eq!(data.chosen_visual(), "VISUAL_CHANGE");
    }
}
