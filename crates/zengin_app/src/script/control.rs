//! App -> sim control port.
//!
//! Gameplay crosses the boundary as events and effects. Load, save, restart and
//! debug commands use the privileged [`SimControl`] stream instead. The
//! receiving half lives on the sim side, so the ECS never reaches the script
//! mutex for these operations; the handler here runs in `First`, before the
//! world systems that would observe the result.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use bevy::prelude::*;
use dev_util::{test_log, warn_unimplemented};
use zengin_protocol::{
    AttackKind, ControlReceiver, DebugCommand, HitEvent, ItemObjectId, ItemSpawnFacts, ItemVisual,
    MobBodyState, MobRoutine, NpcSpawnFacts, NpcSpawnRoutine, PlayerSpawnFacts, SimControl,
    SimEffect,
};

use crate::debug::{grant_debug_equipment, grant_test_items, seed_test_journal};
use crate::script::async_runtime::{ActionCommand, NpcEvent, ScriptFlowRuntime};
use crate::script::bevy_messages::ScriptMessages;
use crate::script::component::ScriptResource;
use zengin_protocol::InstanceId;
use zengin_sim::ScriptSnapshot;
use zengin_sim::StringCanon;
use zengin_sim::manager::ScriptManager;
use zengin_sim::state::{RoutineEntry, ScriptFreePoint, ScriptMob, WeaponKind};
use zengin_world::messages::{PrintLine, SetGameTime, UseMobChange};
use zengin_world::{
    NpcFlowRegistry, SavedObjectBuilder, SimConnection, SimPort, SimRequest, SpawnFromSavedObject,
};

/// Receiving half of the app -> sim control stream.
///
/// `std::sync::mpsc::Receiver` is not `Sync`, so it is wrapped for the resource.
#[derive(Resource)]
pub(crate) struct ScriptControlInbox(Mutex<ControlReceiver>);

impl ScriptControlInbox {
    /// Creates the sim-side inbox.
    pub(crate) fn new(receiver: ControlReceiver) -> Self {
        Self(Mutex::new(receiver))
    }

    fn drain(&self) -> Vec<SimControl> {
        let Ok(receiver) = self.0.lock() else {
            return Vec::new();
        };
        let mut commands = Vec::new();
        while let Ok(control) = receiver.try_recv() {
            commands.push(control);
        }
        commands
    }
}

/// Applies every queued control command once per frame.
#[allow(clippy::cognitive_complexity, clippy::too_many_arguments)]
pub(crate) fn handle_sim_control(
    inbox: Res<ScriptControlInbox>,
    connection: Res<SimConnection>,
    port: Res<SimPort>,
    scripts: Option<Res<ScriptResource>>,
    messages: Option<Res<ScriptMessages>>,
    flows: Option<Res<ScriptFlowRuntime>>,
    flow_registry: Option<Res<NpcFlowRegistry>>,
    mut game_time: MessageWriter<SetGameTime>,
    mut commands: Commands,
) {
    for control in inbox.drain() {
        match control {
            SimControl::SetGameTime { hour, minute } => {
                game_time.write(SetGameTime { hour, minute });
            }
            SimControl::RestartWorld => {
                // Running flows carry the previous world's instance ids, drop them
                // before the registry reallocates ids for the new world.
                if let Some(flows) = flows.as_deref() {
                    flows.reset_world();
                }
                if let Some(scripts) = scripts.as_deref() {
                    scripts.lock_script().restart_world_state();
                }
            }
            SimControl::LoadWorld {
                request,
                name,
                clean_spawn,
                restore,
                way_points,
                mob_focus_names,
            } => {
                let Some(scripts) = scripts.as_deref() else {
                    warn!("world load requested before the game script is loaded");
                    continue;
                };
                let mut script = scripts.lock_script();
                script.set_way_points(way_points.into_iter().collect());
                match restore {
                    Some(snapshot) => match ron::from_str::<ScriptSnapshot>(&snapshot) {
                        Ok(snapshot) => {
                            script.restore_world_from_save(&name, &snapshot);
                        }
                        Err(error) => {
                            warn!("failed to parse the script snapshot of world({name}): {error}");
                            continue;
                        }
                    },
                    None => script.load_world(&name, clean_spawn),
                }
                let has_player_instance = script.has_player_instance();
                let item_arrow_visual = arrow_visual(&mut script);
                let mob_routines = script
                    .get_loaded_state()
                    .mob_routines
                    .iter()
                    .map(|routine| MobRoutine {
                        mob: routine.mob_name.to_lowercase(),
                        hour: routine.hour,
                        minute: routine.minute,
                        state: routine.state,
                    })
                    .collect();
                let item_visuals = script
                    .item_type_visuals()
                    .into_iter()
                    .map(|(name, object, visual)| ItemVisual {
                        name,
                        object,
                        visual,
                    })
                    .collect();
                let mob_body_states = script
                    .mob_body_states()
                    .into_iter()
                    .map(|(scheme, state)| MobBodyState { scheme, state })
                    .collect();
                let mob_focus_names = mob_focus_names
                    .into_iter()
                    .map(|focus| {
                        let display = script.mob_focus_name(&focus);
                        (focus, display)
                    })
                    .collect();
                drop(script);
                if connection
                    .effect_sender()
                    .send(SimEffect::WorldLoaded {
                        request,
                        has_player_instance,
                        item_arrow_visual,
                        mob_routines,
                        item_visuals,
                        mob_body_states,
                        mob_focus_names,
                    })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping world load reply({request})");
                }
            }
            SimControl::Save { request, live_npcs } => {
                let Some(scripts) = scripts.as_deref() else {
                    warn!("save requested before the game script is loaded");
                    continue;
                };
                let (script_fingerprint, snapshot) = {
                    let script = scripts.lock_script();
                    let live: HashSet<i32> = live_npcs.iter().map(|npc| npc.value()).collect();
                    let mut snapshot = script.snapshot_save();
                    // A saved runtime without a live entity is a dead npc, mark
                    // it so `Npc_IsDead` stays true after loading.
                    for (instance, runtime) in &mut snapshot.npc_runtimes {
                        if live.contains(&instance.value()) {
                            continue;
                        }
                        runtime.live.dead = true;
                        runtime.live.position = None;
                        runtime.live.room = None;
                        runtime.live.look_at = None;
                        runtime.live.target = None;
                    }
                    let snapshot = match ron::ser::to_string(&snapshot) {
                        Ok(snapshot) => snapshot,
                        Err(error) => {
                            warn!("failed to serialize the script snapshot: {error}");
                            continue;
                        }
                    };
                    (script.script_fingerprint(), snapshot)
                };
                if connection
                    .effect_sender()
                    .send(SimEffect::SaveData {
                        request,
                        script_fingerprint,
                        snapshot,
                    })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping save reply({request})");
                }
            }
            SimControl::DebugSnapshot { request, instance } => {
                let text = scripts.as_deref().map_or_else(
                    || "script is not loaded".to_string(),
                    |scripts| {
                        let mut script = scripts.lock_script();
                        debug_snapshot(&mut script, instance)
                    },
                );
                if connection
                    .effect_sender()
                    .send(SimEffect::DebugSnapshot { request, text })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping debug snapshot({request})");
                }
            }
            SimControl::SpawnNpc {
                name,
                position,
                rotation,
            } => {
                let (Some(scripts), Some(messages)) = (scripts.as_deref(), messages.as_deref())
                else {
                    warn!("npc spawn requested before the game script is loaded");
                    continue;
                };
                let instance = scripts.lock_script().symbol_object(&name);
                let Some(instance) = instance else {
                    warn!("no npc instance named {name:?}");
                    continue;
                };
                let transform = Transform {
                    translation: position.unwrap_or_default(),
                    rotation: rotation.unwrap_or(Quat::IDENTITY),
                    scale: Vec3::ONE,
                };
                messages.spawn_objects.send(SpawnFromSavedObject {
                    object: SavedObjectBuilder::new(transform).npc(instance).build(),
                    residency: None,
                });
            }
            SimControl::KillNpc { name } => {
                let Some(scripts) = scripts.as_deref() else {
                    warn!("npc kill requested before the game script is loaded");
                    continue;
                };
                let mut script = scripts.lock_script();
                let Some(instance) = script.symbol_object(&name) else {
                    warn!("no npc instance named {name:?}");
                    continue;
                };
                script.kill_npc_via_change_attribute(instance);
            }
            SimControl::SetContainers { containers } => {
                if let Some(scripts) = scripts.as_deref() {
                    scripts.lock_script().set_containers(containers);
                }
            }
            SimControl::SetFreepoints { points } => {
                if let Some(scripts) = scripts.as_deref() {
                    scripts.lock_script().set_freepoints(
                        points
                            .into_iter()
                            .map(|(name, position)| ScriptFreePoint { name, position })
                            .collect(),
                    );
                }
            }
            SimControl::SetMobs { mobs } => {
                if let Some(scripts) = scripts.as_deref() {
                    scripts.lock_script().set_mobs(
                        mobs.into_iter()
                            .map(|mob| {
                                (
                                    mob.scheme,
                                    ScriptMob {
                                        position: mob.position,
                                        occupied: mob.occupied,
                                        state: mob.state,
                                    },
                                )
                            })
                            .collect(),
                    );
                }
            }
            SimControl::ReleaseFreepoints { instances } => {
                if let Some(scripts) = scripts.as_deref() {
                    let mut script = scripts.lock_script();
                    for instance in instances {
                        script.release_freepoint(instance);
                    }
                }
            }
            SimControl::RemoveInventory {
                instance,
                item,
                count,
            } => {
                if let Some(scripts) = scripts.as_deref() {
                    let removed = scripts
                        .lock_script()
                        .remove_inventory(instance, item, count);
                    if removed == 0 {
                        warn!(
                            "removed item({}) of npc({}) was not in its inventory",
                            item.value(),
                            instance.value()
                        );
                    }
                }
            }
            SimControl::ResolveItemSpawns { request, instances } => {
                let items = resolve_item_spawns(scripts.as_deref(), &instances);
                if connection
                    .effect_sender()
                    .send(SimEffect::ItemSpawnData { request, items })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping item spawn reply({request})");
                }
            }
            SimControl::ResolveNpcSpawns {
                request,
                instances,
                minutes_of_day,
            } => {
                let npcs = resolve_npc_spawns(scripts.as_deref(), &instances, minutes_of_day);
                if connection
                    .effect_sender()
                    .send(SimEffect::NpcSpawnData { request, npcs })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping npc spawn reply({request})");
                }
            }
            SimControl::ResolvePlayerSpawn { request } => {
                let player = resolve_player_spawn(scripts.as_deref());
                if connection
                    .effect_sender()
                    .send(SimEffect::PlayerSpawnData { request, player })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping player spawn reply({request})");
                }
            }
            SimControl::Debug(command) => handle_debug_command(
                command,
                &connection,
                &port,
                scripts.as_deref(),
                messages.as_deref(),
                flows.as_deref(),
                flow_registry.as_deref(),
                &mut commands,
            ),
            SimControl::LoadSave { .. } => warn_unimplemented!("sim control {control:?}"),
        }
    }
}

/// Resolves the script data needed to spawn the requested item instances. The
/// caller holds the script lock for the whole batch.
fn resolve_item_spawns(
    scripts: Option<&ScriptResource>,
    instances: &[InstanceId],
) -> Vec<ItemSpawnFacts> {
    let Some(scripts) = scripts else {
        return Vec::new();
    };
    let mut script = scripts.lock_script();
    let mut items = Vec::with_capacity(instances.len());
    for &requested in instances {
        let Some(object) = script.ensure_object_raw(requested.value()) else {
            warn!("no item object for item({}) spawn", requested.value());
            continue;
        };
        let name = script
            .instance_symbol_name(object)
            .unwrap_or_else(|| requested.to_string());
        let display_name = script
            .item_display_name(object)
            .or_else(|| script.get_name_by_id(object.value()))
            .unwrap_or_else(|| name.clone());
        let visual = script
            .get_loaded_state()
            .items_instances
            .get(&object)
            .map_or_else(String::new, |runtime| {
                runtime
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .chosen_visual()
                    .to_string()
            });
        items.push(ItemSpawnFacts {
            requested,
            object,
            script_instance: script
                .instance_symbol(object)
                .and_then(|symbol| InstanceId::new(symbol.value()))
                .unwrap_or(object),
            name,
            display_name,
            visual,
        });
    }
    items
}

/// Converts a sim routine entry into the protocol mirror.
fn spawn_routine(entry: &RoutineEntry) -> NpcSpawnRoutine {
    NpcSpawnRoutine {
        start_h: entry.start_h,
        start_m: entry.start_m,
        stop_h: entry.stop_h,
        stop_m: entry.stop_m,
        way_point: entry.way_point.clone(),
        way_point_id: entry.way_point_id,
        state_fn: entry.state_fn,
    }
}

/// Resolves the script data needed to spawn the requested npc instances.
fn resolve_npc_spawns(
    scripts: Option<&ScriptResource>,
    instances: &[InstanceId],
    minutes_of_day: u32,
) -> Vec<NpcSpawnFacts> {
    let Some(scripts) = scripts else {
        return Vec::new();
    };
    let mut script = scripts.lock_script();
    let mut npcs = Vec::with_capacity(instances.len());
    for &requested in instances {
        script.ensure_object_initialized(requested);
        // The npc init may have created its armor/weapon item objects; run their
        // queued init bodies so their runtime mirrors (visuals) are ready.
        script.drain_instance_inits();
        let Some(handle) = script.npc_handle(requested) else {
            warn!("No npc handle for npc({}) spawn", requested.value());
            continue;
        };
        script.ensure_npc_routine(requested);
        let symbol_name = script.instance_symbol_name(requested).unwrap_or_default();
        let display_name = script.npc_display_name(requested);
        let spawn_name = display_name
            .clone()
            .unwrap_or_else(|| script.call_get_name_instance(requested));
        let Some(key) = zengin_protocol::NpcObjectId::from_instance(requested) else {
            continue;
        };
        let Some(runtime) = script.get_loaded_state().npc_instances.get(&key) else {
            warn!("No instance state for npc({}) spawn", requested.value());
            continue;
        };
        let runtime = runtime.read().unwrap_or_else(PoisonError::into_inner);
        let (fight_tactic, senses_range) = script
            .store
            .data()
            .typed
            .npc(requested.value().cast_unsigned())
            .map_or((0, 0.0), |npc| (npc.fight_tactic, npc.senses_range as f32));
        npcs.push(NpcSpawnFacts {
            requested,
            instance: handle.instance_id(),
            script_instance: script
                .instance_symbol(requested)
                .and_then(|symbol| InstanceId::new(symbol.value()))
                .unwrap_or(requested),
            symbol_name,
            display_name,
            spawn_name,
            body_model: runtime.visual.body_model.clone(),
            body_texture_index: runtime.visual.body_texture_index,
            head_model: runtime.visual.head_model.clone(),
            face_texture: runtime.visual.face_texture.clone(),
            hierarchy: runtime.visual.hierarchy.clone(),
            model_scale: runtime.visual.model_scale,
            model_fatness: runtime.visual.model_fatness,
            fight_tactic,
            senses_range,
            routine_entry: runtime.get_routine_entry(minutes_of_day).map(spawn_routine),
            routine_schedule: runtime.routine.entries.iter().map(spawn_routine).collect(),
        });
    }
    npcs
}

/// Resolves the player spawn data and marks the sim player instance.
fn resolve_player_spawn(scripts: Option<&ScriptResource>) -> Option<PlayerSpawnFacts> {
    let scripts = scripts?;
    let mut script = scripts.lock_script();
    let player = script.symbol_object("pc_hero")?;
    script.set_player_instance(player);
    let handle = script.npc_handle(player)?;
    let (one_hand_skill, two_hand_skill) = {
        let runtime = handle
            .runtime()
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        (
            runtime.talents.skill(daedalus_typed::TALENT_1H as i32),
            runtime.talents.skill(daedalus_typed::TALENT_2H as i32),
        )
    };
    Some(PlayerSpawnFacts {
        instance: handle.instance_id(),
        script_instance: script
            .instance_symbol(player)
            .and_then(|symbol| InstanceId::new(symbol.value()))
            .unwrap_or(player),
        one_hand_skill,
        two_hand_skill,
    })
}

/// Applies one debug/replay command. Every variant that needs the script locks
/// once here and releases it before returning.
#[allow(clippy::cognitive_complexity, clippy::too_many_arguments)]
fn handle_debug_command(
    command: DebugCommand,
    connection: &SimConnection,
    port: &SimPort,
    scripts: Option<&ScriptResource>,
    messages: Option<&ScriptMessages>,
    flows: Option<&ScriptFlowRuntime>,
    flow_registry: Option<&NpcFlowRegistry>,
    commands: &mut Commands,
) {
    let Some(scripts) = scripts else {
        warn!("debug sim command before the game script is loaded: {command:?}");
        return;
    };
    let mut script = scripts.lock_script();
    match command {
        DebugCommand::RunWorldScripts { world, clean_world } => {
            if !script.run_world_scripts(&world, clean_world) {
                warn!("no script entry points for world({world})");
                return;
            }
            let mob_routines: Vec<MobRoutine> = script
                .get_loaded_state()
                .mob_routines
                .iter()
                .map(|routine| MobRoutine {
                    mob: routine.mob_name.to_lowercase(),
                    hour: routine.hour,
                    minute: routine.minute,
                    state: routine.state,
                })
                .collect();
            let item_visuals: Vec<ItemVisual> = script
                .item_type_visuals()
                .into_iter()
                .map(|(name, object, visual)| ItemVisual {
                    name,
                    object,
                    visual,
                })
                .collect();
            let mob_body_states: Vec<MobBodyState> = script
                .mob_body_states()
                .into_iter()
                .map(|(scheme, state)| MobBodyState { scheme, state })
                .collect();
            zengin_world::publish_world_facts(
                commands,
                &mob_routines,
                &item_visuals,
                &mob_body_states,
            );
        }
        DebugCommand::EquipWeapon { npc, item } => {
            let lowered = item.to_lowercase();
            let Some(item_id) = script.symbol_object(&lowered) else {
                warn!("no item instance named {item}");
                return;
            };
            let ranged =
                WeaponKind::from_symbol_name(&lowered).is_some_and(|kind| kind.is_ranged());
            script.equip_item(npc, item_id);
            script.draw_weapon(npc, ranged);
        }
        DebugCommand::ToggleArmor { npc, item } => {
            let lowered = item.to_lowercase();
            let Some(item_id) = script.symbol_object(&lowered) else {
                warn!("no item instance named {item}");
                return;
            };
            let equipped = script.npc_state(npc).map(|state| state.equipment.armor);
            if equipped == Some(zengin_protocol::ItemObjectId::from_instance(item_id)) {
                script.unequip_armor(npc);
                return;
            }
            script.equip_item(npc, item_id);
        }
        DebugCommand::SetAttribute {
            npc,
            attribute,
            value,
        } => {
            let Some(handle) = script.npc_handle(npc) else {
                warn!("npc({}) has no typed data", npc.value());
                return;
            };
            {
                let mut data = handle
                    .typed()
                    .write()
                    .unwrap_or_else(PoisonError::into_inner);
                match attribute.to_ascii_lowercase().as_str() {
                    "strength" => data.strength = value,
                    "dexterity" => data.dexterity = value,
                    other => {
                        warn!("unknown attribute({other})");
                        return;
                    }
                }
            }
            script.pending_changes().npc_changed.insert(npc);
        }
        DebugCommand::SetFightSkill { npc, talent, value } => {
            let Some(handle) = script.npc_handle(npc) else {
                warn!("npc({}) has no typed data", npc.value());
                return;
            };
            {
                let mut data = handle
                    .typed()
                    .write()
                    .unwrap_or_else(PoisonError::into_inner);
                let Some(slot) = usize::try_from(talent)
                    .ok()
                    .and_then(|talent| data.hitchance.get_mut(talent))
                else {
                    warn!("talent({talent}) is out of range");
                    return;
                };
                *slot = value;
            }
            script.pending_changes().npc_changed.insert(npc);
        }
        DebugCommand::SetTalentSkill { npc, talent, skill } => {
            script.npc_state_mut(npc).talents.set_skill(talent, skill);
        }
        DebugCommand::UseItem { npc, item } => {
            let Some(item_id) = script.symbol_object(&item.to_lowercase()) else {
                warn!("no item instance named {item}");
                return;
            };
            let object = script.item_type_object(item_id);
            let before = object.map_or(0, |object| inventory_count(&mut script, npc, object));
            let scheme = script.use_inventory_item(npc, item_id);
            let after = object.map_or(0, |object| inventory_count(&mut script, npc, object));
            let used = scheme.is_some();
            if let (Some(object), Some(scheme)) = (object, scheme.as_deref())
                && !scheme.is_empty()
            {
                let _ = connection.effect_sender().send(SimEffect::ItemUse {
                    player: npc,
                    item: object.instance(),
                    scheme: StringCanon::new(scheme),
                });
            }
            test_log!(
                "Player({}) used item({item}) ok({used}) before({before}) after({after})",
                npc.value()
            );
        }
        DebugCommand::LogPlayerStats => {
            let Some(player) = script.player_instance() else {
                warn!("player stats requested without a player instance");
                return;
            };
            let Some(npc) = script.npc_data(player.value() as u32) else {
                warn!("player({}) has no typed data", player.value());
                return;
            };
            test_log!(
                "Player({}) stats hp({}/{}) mana({}/{}) strength({}) dexterity({})",
                player.value(),
                npc.hitpoints,
                npc.hitpoints_max,
                npc.mana,
                npc.mana_max,
                npc.strength,
                npc.dexterity
            );
        }
        DebugCommand::GrantTestItems { player } => {
            let Some(messages) = messages else {
                warn!("test item grant requested without script messages");
                return;
            };
            let lines = grant_test_items(&mut script, player);
            if !lines.is_empty() {
                messages.print_lines.send(PrintLine {
                    text: lines.join("\n"),
                });
            }
        }
        DebugCommand::GiveDebugEquipment { player } => {
            let Some(messages) = messages else {
                warn!("debug equipment requested without script messages");
                return;
            };
            let lines = grant_debug_equipment(&mut script, player);
            messages.print_lines.send(PrintLine {
                text: format!("Debug equipment:\n{}", lines.join("\n")),
            });
        }
        DebugCommand::SeedTestJournal => {
            let Some(messages) = messages else {
                warn!("test journal seeding requested without script messages");
                return;
            };
            let count = seed_test_journal(&mut script);
            messages.print_lines.send(PrintLine {
                text: format!("Seeded {count} test journal topic(s)"),
            });
        }
        DebugCommand::DamageNpc { name } => {
            let Some(instance) = script.symbol_object(&name.to_lowercase()) else {
                warn!("no npc instance named {name:?}");
                return;
            };
            let is_player = script.player_instance() == Some(instance);
            drop(script);
            // Self damage runs the regular combat flow, so the hit reaction and
            // the player hitpoint floor apply like any other hit.
            port.send(SimRequest::ForwardDamage(HitEvent {
                target: instance,
                shooter: instance,
                attack: AttackKind::Melee,
                is_player,
                position: Vec3::ZERO,
                damage: None,
            }));
        }
        DebugCommand::NpcGotoWaypoint { name, waypoint } => {
            let Some(instance) = script.symbol_object(&name) else {
                warn!("no npc instance named {name:?}");
                return;
            };
            drop(script);
            let Some(flows) = flows else {
                warn!("npc flow runtime is not running");
                return;
            };
            if flow_registry.is_some_and(|registry| !registry.contains(instance)) {
                warn!("npc({name}) has no flow");
                return;
            }
            flows.send_npc_event(
                instance,
                NpcEvent::Command(ActionCommand::Goto(StringCanon::new(&waypoint))),
            );
        }
        DebugCommand::NpcUseMob {
            name,
            scheme,
            state,
        } => {
            let Some(instance) = script.symbol_object(&name) else {
                warn!("no npc instance named {name:?}");
                return;
            };
            let Some(messages) = messages else {
                warn!("npc use mob requested without script messages");
                return;
            };
            drop(script);
            messages.use_mob.send(UseMobChange {
                instance_id: instance,
                mob_name: StringCanon::new(&scheme),
                state,
            });
        }
    }
}

fn inventory_count(script: &mut ScriptManager, npc: InstanceId, item: ItemObjectId) -> i32 {
    script
        .inventory(npc)
        .iter()
        .find(|(held, _)| *held == item)
        .map_or(0, |(_, count)| *count)
}

/// Visual name of the named arrow item, resolved the same way the world loader
/// resolves it. `ensure_object_raw` runs the item init so its visual is set.
fn arrow_visual(script: &mut ScriptManager) -> Option<String> {
    let item = script.symbol_instance("itrw_arrow")?;
    let object = script.ensure_object_raw(item.value())?;
    let state = script.get_loaded_state();
    let instance = state.items_instances.get(&object)?;
    let instance = instance.read().unwrap_or_else(PoisonError::into_inner);
    Some(instance.chosen_visual().to_string())
}

/// Preformatted dump of every sim-owned mirror of `instance`: the symbol name
/// and the npc or item runtime state, whichever the instance has.
fn debug_snapshot(script: &mut ScriptManager, instance: InstanceId) -> String {
    let symbol = script.instance_symbol_name(instance);
    let npc_name = script.npc_display_name(instance);
    let item_name = script.item_display_name(instance);
    let runtime = script
        .npc_state(instance)
        .map(|state| format!("{state:#?}"))
        .or_else(|| {
            script
                .item_state(instance)
                .map(|state| format!("{state:#?}"))
        });
    format!(
        "instance({instance})\nsymbol: {symbol:?}\nnpc name: {npc_name:?}\nitem name: \
         {item_name:?}\n{}",
        runtime.as_deref().unwrap_or("no runtime state")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use zengin_protocol::{control_channel, effect_channel};

    #[derive(Resource, Default)]
    struct SeenTimes(Vec<SetGameTime>);

    fn capture_times(mut seen: ResMut<SeenTimes>, mut times: MessageReader<SetGameTime>) {
        seen.0.extend(times.read().copied());
    }

    fn control_app(receiver: ControlReceiver) -> App {
        let mut app = App::new();
        app.add_message::<SetGameTime>();
        app.init_resource::<SeenTimes>();
        app.insert_resource(ScriptControlInbox::new(receiver));
        let (effects_out, effects_in) = effect_channel();
        let (control, _control_in) = control_channel();
        app.insert_resource(SimConnection::new(effects_out, effects_in, control));
        app.init_resource::<SimPort>();
        app
    }

    #[test]
    fn set_game_time_control_reaches_the_world_clock() {
        let (sender, receiver) = control_channel();
        let mut app = control_app(receiver);
        app.add_systems(Update, (handle_sim_control, capture_times).chain());

        sender
            .send(SimControl::SetGameTime {
                hour: 21,
                minute: 15,
            })
            .expect("send control");
        app.update();

        let seen = app.world().resource::<SeenTimes>();
        assert_eq!(seen.0.len(), 1);
        assert_eq!((seen.0[0].hour, seen.0[0].minute), (21, 15));
    }

    #[test]
    fn debug_snapshot_without_a_script_answers_with_text() {
        let (sender, receiver) = control_channel();
        let mut app = control_app(receiver);
        app.add_systems(Update, handle_sim_control);

        sender
            .send(SimControl::DebugSnapshot {
                request: 7,
                instance: InstanceId::first(),
            })
            .expect("send control");
        app.update();

        let effects = app.world().resource::<SimConnection>().drain_effects();
        assert!(matches!(
            effects.as_slice(),
            [SimEffect::DebugSnapshot { request: 7, text }] if text == "script is not loaded"
        ));
    }
}
