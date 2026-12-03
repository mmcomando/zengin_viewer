//! Application wiring for the zengin viewer.
//!
//! Composes the ECS world (`zengin_world`) with the script host adapters. The
//! world queues [`SimRequest`] values on the [`SimPort`] channel; this crate
//! drains them into the real worker/runtime and owns the script vm and the data
//! it projects.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use bevy::log::warn;
use bevy::prelude::*;
use dev_util::test_log;
use input_core::GameplayAction;
use zengin_protocol::{ItemObjectId, ItemSymbolId, WeaponKind};
use zengin_sim::ScriptCallError;
use zengin_sim::flows::{
    WeaponFlowKeys, damage_flow, dialog_flow, npc_flow, perception_flow, weapon_flow,
};
use zengin_sim::manager::TALENT_PICKLOCK;
use zengin_world::messages::RefreshJournalTopics;
use zengin_world::{
    ChestAccess, ChestAccessChannel, ChestAccessRequest, ChestAccessResult, DialogPortEvent,
    InstanceId, InventoryEntry, InventoryFlowChannel, InventoryMode, InventoryRequest,
    InventoryResult, InventoryWindowState, LootSource, MobUseRequest, NpcPortEvent,
    PlayerCharacter, SimPort, SimRequest, ZenginWorldPlugin, sim_port_channel,
};

mod debug;
mod fight_ai;
mod inventory_data;
mod script;

use inventory_data::{
    chest_add_item, chest_inventory_window, chest_remove_item, corpse_inventory_window,
    npc_inventory_window, resolve_gold_item,
};
use script::async_runtime::{
    NpcEvent, ScriptDialogEvent, ScriptFlowRuntime, ScriptRuntimeContext, ScriptTaskId,
};
use script::bridge::ScriptBridgePlugin;
use script::component::GothicScriptsPlugin;
use script::menu::MenuScriptResource;
use script::runtime_systems::ScriptRuntimePlugin;
use script::state::ScriptMessages;
use script::worker::ScriptCallWorker;

pub use script::component::ScriptSymbolName;

/// Plugin which provides the world and the script host wiring.
pub struct ZenginPlugin;

impl Plugin for ZenginPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ZenginWorldPlugin);
        let (sender, receiver) = sim_port_channel();
        app.insert_resource(SimPort::new(sender));
        app.insert_resource(SimPortReceiver(Mutex::new(receiver)));
        app.init_resource::<PerceptionFlows>();
        app.add_systems(PostUpdate, (install_sim_port, drain_sim_requests).chain());
        app.add_systems(
            Update,
            (seed_dialog_flow, seed_damage_flow, seed_weapon_flow),
        );
        app.add_plugins(ScriptBridgePlugin);
        app.add_plugins(GothicScriptsPlugin);
        app.add_plugins(ScriptRuntimePlugin);
        app.add_systems(Startup, install_menu_source);
    }
}

/// Gives the GUI access to the MENU.DAT projection; the screens stay empty
/// without it.
fn install_menu_source(world: &mut World) {
    let Some(script) = MenuScriptResource::new() else {
        warn!("MENU.DAT unavailable, the MENU.DAT-driven screens stay empty");
        return;
    };
    world.insert_resource(zengin_world::MenuSourceHandle::new(script));
}

/// Receiving half of the world -> sim command channel.
#[derive(Resource)]
struct SimPortReceiver(Mutex<Receiver<SimRequest>>);

const EQUIP_MELEE: u32 = GameplayAction::EquipMelee as u32;
const EQUIP_RANGED: u32 = GameplayAction::EquipRanged as u32;
const DRAW_WEAPON: u32 = GameplayAction::DrawWeapon as u32;

/// Starts the dialog flow once the runtime exists.
fn seed_dialog_flow(runtime: Option<Res<ScriptFlowRuntime>>, mut started: Local<bool>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(dialog_flow(runtime.context()));
    *started = true;
}

/// Starts the damage flow once the runtime exists.
fn seed_damage_flow(runtime: Option<Res<ScriptFlowRuntime>>, mut started: Local<bool>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(damage_flow(runtime.context()));
    *started = true;
}

/// Starts the player weapon flow once the player exists.
fn seed_weapon_flow(
    players: Query<(), With<PlayerCharacter>>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    mut started: Local<bool>,
) {
    if *started || players.is_empty() {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(weapon_flow(
        runtime.context(),
        WeaponFlowKeys {
            melee: EQUIP_MELEE,
            ranged: EQUIP_RANGED,
            draw: DRAW_WEAPON,
        },
    ));
    *started = true;
}

/// Marks the port ready once the worker and runtime exist.
fn install_sim_port(
    worker: Option<Res<ScriptCallWorker>>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    port: Res<SimPort>,
) {
    if port.is_ready() || worker.is_none() || runtime.is_none() {
        return;
    }
    port.set_ready(true);
}

/// Running perception flows by npc instance.
#[derive(Resource, Default)]
struct PerceptionFlows(HashMap<InstanceId, ScriptTaskId>);

/// Applies every queued sim request on the worker/runtime.
#[allow(clippy::too_many_arguments)]
fn drain_sim_requests(
    receiver: Res<SimPortReceiver>,
    worker: Option<Res<ScriptCallWorker>>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    messages: Option<Res<ScriptMessages>>,
    mut perception: ResMut<PerceptionFlows>,
) {
    let Ok(receiver) = receiver.0.lock() else {
        return;
    };
    let requests: Vec<SimRequest> = receiver.try_iter().collect();
    drop(receiver);
    if requests.is_empty() {
        return;
    }
    let (Some(worker), Some(runtime)) = (worker.as_deref(), runtime.as_deref()) else {
        return;
    };
    for request in requests {
        apply_sim_request(
            request,
            worker,
            runtime,
            messages.as_deref(),
            &mut perception,
        );
    }
}

fn apply_sim_request(
    request: SimRequest,
    worker: &ScriptCallWorker,
    runtime: &ScriptFlowRuntime,
    messages: Option<&ScriptMessages>,
    perception: &mut PerceptionFlows,
) {
    match request {
        SimRequest::SetNpcBodyState { instance, state } => {
            worker.run(move |script| script.set_npc_body_state(instance, state));
        }
        SimRequest::SetNpcMobBodyState { instance, scheme } => {
            worker.run(move |script| {
                let state = script.scheme_body_state(scheme.as_str());
                script.set_npc_body_state(instance, Some(state));
            });
        }
        SimRequest::SetDialogActive { active } => {
            worker.run(move |script| script.set_dialog_active(active));
        }
        SimRequest::AddInventory { npc, item, count } => {
            worker.run(move |script| script.add_inventory(npc, item, count));
        }
        SimRequest::CallMobStateHook {
            instance,
            function,
            state,
        } => {
            worker.run(move |script| {
                script.call_mob_state_hook(instance, &function, state);
            });
        }
        SimRequest::DrawMeleeWeapon { npc } => {
            worker.run(move |script| script.draw_melee_weapon_if_armed(npc));
        }
        SimRequest::FinishDeath { instance, killer } => {
            worker.run(move |script| script.finish_death(instance, killer));
        }
        SimRequest::PicklockResult {
            player,
            success,
            broken,
        } => {
            worker.call_instance_arg2("g_picklock", player, i32::from(success), i32::from(broken));
        }
        SimRequest::PassivePerception {
            receivers,
            source,
            other,
            victim,
            perception,
        } => {
            worker.run(move |script| {
                for receiver in receivers {
                    if receiver == source {
                        continue;
                    }
                    script.run_passive_perception(receiver, source, other, victim, perception);
                }
            });
        }
        SimRequest::RequestJournalTopics => {
            let Some(messages) = messages else {
                return;
            };
            let sender = messages.refresh_journal_topics.clone();
            worker.run(move |script| {
                sender.send(RefreshJournalTopics {
                    topics: script.journal_topics(),
                });
            });
        }
        SimRequest::ForwardDamage(event) => runtime.forward_damage_event(event),
        SimRequest::SendNpcEvent { instance, event } => {
            let event = match event {
                NpcPortEvent::Activated { entity, entry } => NpcEvent::Activated { entity, entry },
                NpcPortEvent::Deactivated(entity) => NpcEvent::Deactivated(entity),
                NpcPortEvent::RoutineEntry(entry) => NpcEvent::RoutineEntry(entry),
                NpcPortEvent::Talk(talking) => NpcEvent::Talk(talking),
                NpcPortEvent::Command(command) => NpcEvent::Command(command),
                NpcPortEvent::ActionsFlushed { request } => NpcEvent::ActionsFlushed { request },
                NpcPortEvent::ActionFinished { seq } => NpcEvent::ActionFinished { seq },
                NpcPortEvent::Died { killer } => NpcEvent::Died { killer },
            };
            runtime.send_npc_event(instance, event);
        }
        SimRequest::ForwardDialog(event) => {
            runtime.forward_dialog_event(dialog_event(event));
        }
        SimRequest::PublishPerception(facts) => runtime.publish_perception_facts(facts),
        SimRequest::StartNpcFlow {
            instance,
            entity,
            entry,
        } => {
            runtime.spawn_npc_flow(instance, npc_flow(runtime.context(), instance, entity));
            runtime.send_npc_event(instance, NpcEvent::Activated { entity, entry });
        }
        SimRequest::CancelNpcFlow { instance } => runtime.cancel_npc_flow(instance),
        SimRequest::StartMobUseFlow { request } => {
            runtime.spawn_task(mob_use_flow(runtime.context(), request));
        }
        SimRequest::StartChestAccessFlow { request, channel } => {
            runtime.spawn_task(chest_access_flow(runtime.context(), channel, request));
        }
        SimRequest::StartInventoryFlow { request, channel } => {
            runtime.spawn_task(inventory_flow(runtime.context(), channel, request));
        }
        SimRequest::StartPerceptionFlow { instance } => {
            let task = runtime.spawn_task(perception_flow(runtime.context(), instance));
            perception.0.insert(instance, task);
        }
        SimRequest::CancelPerceptionFlow { instance } => {
            if let Some(task) = perception.0.remove(&instance) {
                runtime.cancel_task(task);
            }
        }
    }
}

/// Runs one inventory operation flow and reports its result.
async fn inventory_flow(
    context: ScriptRuntimeContext,
    channel: InventoryFlowChannel,
    request: InventoryRequest,
) -> Result<(), ScriptCallError> {
    match request {
        InventoryRequest::OpenPlayer { player } => {
            let window = context
                .worker()
                .submit(move |script| {
                    npc_inventory_window(script, player, "Inventory".to_string(), false, false)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Player,
                player: window,
                other: None,
                gold_item: None,
                source: None,
            });
        }
        InventoryRequest::OpenTrade { player, trader } => {
            let (player_window, trader_window, gold_item) = context
                .worker()
                .submit(move |script| {
                    let trader_title = script
                        .npc_display_name(trader)
                        .unwrap_or_else(|| script.call_get_name_instance(trader));
                    let player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), true, true);
                    let trader_window =
                        npc_inventory_window(script, trader, trader_title, true, true);
                    let gold_item = resolve_gold_item(script, player, trader);
                    (player_window, trader_window, gold_item)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Trade,
                player: player_window,
                other: Some(trader_window),
                gold_item,
                source: None,
            });
        }
        InventoryRequest::OpenChestLoot {
            player,
            chest,
            items,
            focus_name,
        } => {
            let (player_window, chest_window) = context
                .worker()
                .submit(move |script| {
                    let title = script.mob_focus_name(&focus_name);
                    let player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let chest_window = chest_inventory_window(script, title, &items);
                    (player_window, chest_window)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Loot,
                player: player_window,
                other: Some(chest_window),
                gold_item: None,
                source: Some(LootSource::Chest(chest)),
            });
        }
        InventoryRequest::OpenCorpseLoot {
            player,
            corpse_entity,
            corpse,
        } => {
            let (player_window, corpse_window) = context
                .worker()
                .submit(move |script| {
                    let title = script
                        .npc_display_name(corpse)
                        .unwrap_or_else(|| script.call_get_name_instance(corpse));
                    let player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let corpse_window = corpse_inventory_window(script, corpse, title);
                    (player_window, corpse_window)
                })
                .await?;
            channel.send(InventoryResult::Opened {
                mode: InventoryMode::Loot,
                player: player_window,
                other: Some(corpse_window),
                gold_item: None,
                source: Some(LootSource::Corpse(corpse_entity)),
            });
        }
        InventoryRequest::Trade {
            player,
            trader,
            item,
            item_name,
            price,
            buying,
            gold_item,
            player_selected,
            trader_selected,
            trader_title,
        } => {
            let result = context
                .worker()
                .submit(move |script| {
                    let (from, to) = if buying {
                        (trader, player)
                    } else {
                        (player, trader)
                    };
                    if script.remove_inventory(from, item, 1) == 0 {
                        return None;
                    }
                    script.add_inventory(to, item, 1);
                    if price > 0
                        && let Some(gold_item) = gold_item
                    {
                        if buying {
                            script.remove_inventory(player, gold_item, price);
                            script.add_inventory(trader, gold_item, price);
                        } else {
                            script.add_inventory(player, gold_item, price);
                        }
                    }
                    let mut player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), true, true);
                    let mut trader_window =
                        npc_inventory_window(script, trader, trader_title, true, true);
                    clamp_window(&mut player_window, player_selected);
                    clamp_window(&mut trader_window, trader_selected);
                    let log = if buying {
                        format!("Bought {item_name} for {price} gold")
                    } else {
                        format!("Sold {item_name} for {price} gold")
                    };
                    Some((player_window, trader_window, log))
                })
                .await?;
            let Some((player_window, trader_window, log)) = result else {
                warn!("Trade item({}) is no longer available", item.value());
                channel.send(no_change());
                return Ok(());
            };
            channel.send(InventoryResult::Updated {
                player: Some(player_window),
                other: Some(trader_window),
                chest: None,
                equipped: None,
                log: Some(log),
            });
        }
        InventoryRequest::ChestLoot {
            player,
            chest,
            mut items,
            item,
            item_name,
            taking,
            player_selected,
            chest_selected,
            chest_title,
        } => {
            let result = context
                .worker()
                .submit(move |script| {
                    let log = if taking {
                        let chest_item = ItemSymbolId::new(item.value())?;
                        if chest_remove_item(&mut items, chest_item, 1) == 0 {
                            return None;
                        }
                        script.add_inventory(player, item, 1);
                        format!("Took {item_name}")
                    } else {
                        if script.remove_inventory(player, item, 1) == 0 {
                            return None;
                        }
                        let chest_item = script.item_source_symbol(item)?;
                        chest_add_item(&mut items, chest_item, 1);
                        format!("Stored {item_name}")
                    };
                    let mut player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let mut chest_window = chest_inventory_window(script, chest_title, &items);
                    clamp_window(&mut player_window, player_selected);
                    clamp_window(&mut chest_window, chest_selected);
                    Some((player_window, chest_window, items, log))
                })
                .await?;
            let Some((player_window, chest_window, items, log)) = result else {
                warn!(
                    "Loot item({}) is no longer available in chest({chest})",
                    item.value()
                );
                channel.send(no_change());
                return Ok(());
            };
            channel.send(InventoryResult::Updated {
                player: Some(player_window),
                other: Some(chest_window),
                chest: Some((chest, items)),
                equipped: None,
                log: Some(log),
            });
        }
        InventoryRequest::CorpseLoot {
            player,
            corpse_entity,
            corpse,
            item,
            item_name,
            player_selected,
            corpse_selected,
            corpse_title,
        } => {
            let result = context
                .worker()
                .submit(move |script| {
                    if script.remove_inventory(corpse, item, 1) == 0 {
                        return None;
                    }
                    script.add_inventory(player, item, 1);
                    test_log!(
                        "Player({}) took item({}) from corpse({corpse_entity}) npc({})",
                        player.value(),
                        item.value(),
                        corpse.value()
                    );
                    let mut player_window =
                        npc_inventory_window(script, player, "Inventory".to_string(), false, true);
                    let mut corpse_window = corpse_inventory_window(script, corpse, corpse_title);
                    clamp_window(&mut player_window, player_selected);
                    clamp_window(&mut corpse_window, corpse_selected);
                    Some((player_window, corpse_window, format!("Took {item_name}")))
                })
                .await?;
            let Some((player_window, corpse_window, log)) = result else {
                warn!(
                    "Loot item({}) is no longer available on corpse",
                    item.value()
                );
                channel.send(no_change());
                return Ok(());
            };
            channel.send(InventoryResult::Updated {
                player: Some(player_window),
                other: Some(corpse_window),
                chest: None,
                equipped: None,
                log: Some(log),
            });
        }
        InventoryRequest::Equip { player, entry } => {
            let (equipped, log) = context
                .worker()
                .submit(move |script| equip_item(script, player, &entry))
                .await?;
            channel.send(InventoryResult::Updated {
                player: None,
                other: None,
                chest: None,
                equipped: Some(equipped),
                log,
            });
        }
    }
    Ok(())
}

fn no_change() -> InventoryResult {
    InventoryResult::Updated {
        player: None,
        other: None,
        chest: None,
        equipped: None,
        log: None,
    }
}

fn clamp_window(window: &mut InventoryWindowState, selected: usize) {
    window.selected = selected.min(window.items.len().saturating_sub(1));
}

type EquippedInstances = (
    Option<ItemObjectId>,
    Option<ItemObjectId>,
    Option<ItemObjectId>,
);

fn equip_item(
    script: &mut zengin_sim::manager::ScriptManager,
    player: InstanceId,
    entry: &InventoryEntry,
) -> (EquippedInstances, Option<String>) {
    let equipped = |script: &mut zengin_sim::manager::ScriptManager| {
        script.npc_state(player).map_or_default(|npc| {
            (
                npc.equipment.melee,
                npc.equipment.ranged,
                npc.equipment.armor,
            )
        })
    };
    let (melee, ranged, armor) = equipped(script);
    let symbol = script
        .get_name_by_id(entry.instance_id.value())
        .unwrap_or_default()
        .to_lowercase();
    if script.item_is_armor(entry.instance_id) {
        if armor == ItemObjectId::from_instance(entry.instance_id) {
            script.unequip_armor(player);
            return (equipped(script), Some(format!("Removed {}", entry.name)));
        }
        script.equip_item(player, entry.instance_id);
        return (equipped(script), Some(format!("Equipped {}", entry.name)));
    }
    let Some(kind) = WeaponKind::from_symbol_name(&symbol) else {
        return (
            (melee, ranged, armor),
            Some(format!("{} is not a weapon or armor", entry.name)),
        );
    };
    let currently = match kind {
        WeaponKind::Melee => melee,
        WeaponKind::Bow | WeaponKind::Crossbow => ranged,
    };
    if currently == ItemObjectId::from_instance(entry.instance_id) {
        script.unequip_weapon_kind(player, kind);
        return (equipped(script), Some(format!("Unequipped {}", entry.name)));
    }
    script.equip_item(player, entry.instance_id);
    (equipped(script), Some(format!("Equipped {}", entry.name)))
}

/// What the player may do with a chest lock.
struct ChestLock {
    locked: bool,
    cracked: bool,
    key_present: bool,
    pick_present: bool,
    has_key: bool,
    can_pick: bool,
}

fn chest_access(lock: ChestLock) -> ChestAccess {
    if !lock.locked || lock.cracked {
        return ChestAccess::Open;
    }
    if lock.has_key {
        return ChestAccess::Key;
    }
    if lock.pick_present && lock.can_pick {
        return ChestAccess::Lockpick;
    }
    if lock.key_present && lock.pick_present {
        return ChestAccess::MissingKeyOrLockpick;
    }
    if lock.key_present {
        return ChestAccess::MissingKey;
    }
    if lock.pick_present {
        return ChestAccess::MissingLockpick;
    }
    ChestAccess::Open
}

fn refusal_function(access: ChestAccess) -> Option<&'static str> {
    match access {
        ChestAccess::MissingKey => Some("player_mob_missing_key"),
        ChestAccess::MissingLockpick => Some("player_mob_missing_lockpick"),
        ChestAccess::MissingKeyOrLockpick => Some("player_mob_missing_key_or_lockpick"),
        ChestAccess::Open | ChestAccess::Key | ChestAccess::Lockpick => None,
    }
}

/// Runs the one-shot chest access checks and reports the result.
async fn chest_access_flow(
    context: ScriptRuntimeContext,
    channel: ChestAccessChannel,
    request: ChestAccessRequest,
) -> Result<(), ScriptCallError> {
    let player = request.player;
    let key = request.key.clone();
    let pick_string = request.pick_string.clone();
    let locked = request.locked;
    let cracked = request.cracked;
    let access = context
        .worker()
        .submit(move |script| {
            let key_present = !key.trim().is_empty();
            let pick_present = !pick_string.trim().is_empty();
            let has_key = key_present
                && script
                    .symbol_object(&key.trim().to_lowercase())
                    .is_some_and(|item| script.item_count(player, item) > 0);
            let can_pick = pick_present
                && script.talent_skill(player, TALENT_PICKLOCK) != 0
                && script.has_lockpick(player);
            let lock = ChestLock {
                locked,
                cracked,
                key_present,
                pick_present,
                has_key,
                can_pick,
            };
            let access = chest_access(lock);
            if let Some(function) = refusal_function(access) {
                script.call_player_refusal(player, function);
            }
            access
        })
        .await?;
    channel.send(ChestAccessResult {
        player_entity: request.player_entity,
        player,
        chest: request.chest,
        access,
        vob_name: request.vob_name,
    });
    Ok(())
}

/// Applies one mob use: attaches, toggles the state, or just denies it.
async fn mob_use_flow(
    context: ScriptRuntimeContext,
    request: MobUseRequest,
) -> Result<(), ScriptCallError> {
    use bevy::log::info;
    use zengin_protocol::{MobUseOutcome, SimEffect};

    let player = request.player;
    let target = request.mob_entity;
    let condition_func = request.condition_func.clone();
    let use_with_item = request.use_with_item.clone();
    let denied = context
        .worker()
        .submit(move |script| {
            if !script.mob_condition_allows(player, &condition_func) {
                return Some(true);
            }
            script
                .refuse_missing_mob_item(player, &use_with_item)
                .then_some(false)
        })
        .await?;
    if let Some(by_condition) = denied {
        if by_condition {
            info!(
                "Player({player}) mob({target}) use denied by condition_func({})",
                request.condition_func
            );
        } else {
            info!(
                "Player({player}) mob({target}) use denied: missing item({})",
                request.use_with_item
            );
        }
        context.send_effect(SimEffect::MobUse(MobUseOutcome::Denied { player }));
        return Ok(());
    }

    if request.has_pose {
        context.send_effect(SimEffect::MobUse(MobUseOutcome::Attach {
            player,
            scheme: request.scheme,
            state: request.state,
            auto_end: request.auto_end,
        }));
        return Ok(());
    }

    context.send_effect(SimEffect::MobUse(MobUseOutcome::Toggle {
        player,
        state: request.state,
    }));
    let on_state_func = request.on_state_func;
    let state = request.state;
    context
        .worker()
        .submit(move |script| script.call_mob_state_hook(player, &on_state_func, state))
        .await?;
    Ok(())
}

/// Converts the world dialog event into the sim flow event.
fn dialog_event(event: DialogPortEvent) -> ScriptDialogEvent {
    match event {
        DialogPortEvent::Talk {
            npc_from,
            npc_talk_to,
            npc_name,
        } => ScriptDialogEvent::Talk {
            npc_from,
            npc_talk_to,
            npc_name,
        },
        DialogPortEvent::Open {
            npc_from,
            npc_talk_to,
            npc_name,
        } => ScriptDialogEvent::Open {
            npc_from,
            npc_talk_to,
            npc_name,
        },
        DialogPortEvent::RefreshRoots {
            npc_from,
            npc_talk_to,
        } => ScriptDialogEvent::RefreshRoots {
            npc_from,
            npc_talk_to,
        },
        DialogPortEvent::ChooseOption {
            npc_from,
            npc_talk_to,
            sequence_function_id,
            info_instance_id,
            from_sub_choices,
            trade,
        } => ScriptDialogEvent::ChooseOption {
            npc_from,
            npc_talk_to,
            sequence_function_id,
            info_instance_id,
            from_sub_choices,
            trade,
        },
        DialogPortEvent::Closed => ScriptDialogEvent::Closed,
    }
}

#[cfg(test)]
mod tests {
    use zengin_world::ChestAccess;

    use super::{ChestLock, chest_access};

    #[allow(clippy::fn_params_excessive_bools)]
    fn access(
        locked: bool,
        cracked: bool,
        key: bool,
        pick: bool,
        has_key: bool,
        can_pick: bool,
    ) -> ChestAccess {
        chest_access(ChestLock {
            locked,
            cracked,
            key_present: key,
            pick_present: pick,
            has_key,
            can_pick,
        })
    }

    #[test]
    fn unlocked_and_cracked_chests_open() {
        assert_eq!(
            access(false, false, true, true, false, false),
            ChestAccess::Open
        );
        assert_eq!(
            access(true, true, true, true, false, false),
            ChestAccess::Open
        );
    }

    #[test]
    fn a_held_key_wins_over_lockpicking() {
        assert_eq!(
            access(true, false, true, true, true, true),
            ChestAccess::Key
        );
    }

    #[test]
    fn lockpicking_needs_talent_and_a_pick() {
        assert_eq!(
            access(true, false, false, true, false, true),
            ChestAccess::Lockpick
        );
        assert_eq!(
            access(true, false, false, true, false, false),
            ChestAccess::MissingLockpick
        );
    }

    #[test]
    fn missing_key_and_pick_requirements_are_reported() {
        assert_eq!(
            access(true, false, true, false, false, true),
            ChestAccess::MissingKey
        );
        assert_eq!(
            access(true, false, true, true, false, false),
            ChestAccess::MissingKeyOrLockpick
        );
    }

    #[test]
    fn a_lock_without_key_or_pick_opens() {
        assert_eq!(
            access(true, false, false, false, false, false),
            ChestAccess::Open
        );
    }

    #[test]
    fn key_or_pick_data_on_an_unlocked_chest_is_ignored() {
        assert_eq!(
            access(false, false, true, true, false, true),
            ChestAccess::Open
        );
    }
}
