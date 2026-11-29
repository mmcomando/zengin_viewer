use bevy::log::{info, warn};
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use crate::DialogUiState;
use crate::PlayerCharacter;
use crate::gui::GameLog;
use crate::gui::JournalUiState;
use crate::gui::StatsUiState;
use crate::script::manager::locks::send_picklock;
use crate::{GameChest, GameNpc, MobBase, ScriptCallWorker, ScriptManager, ScriptResource};
use dev_util::perf_debug;
use input_core::{GuiAction, GuiInputMarker, SharedAction, SharedInputMarker};

use super::data::{
    chest_inventory_window, corpse_inventory_window, npc_inventory_window, resolve_gold_item,
};
use super::state::{
    InventoryMode, InventoryUiState, InventoryWindowState, LockpickOpened, LockpickSession,
    LootClosed, LootSource, OpenLockpick, OpenLoot, OpenTrade, PLAYER_WINDOW, TRADER_WINDOW,
};
use super::style::InventoryStyle;
use super::trade::{equip_selected_item, loot_confirm, trade_confirm};

pub fn open_trade(
    mut requests: MessageReader<OpenTrade>,
    mut state: ResMut<InventoryUiState>,
    gothic_script: Res<ScriptResource>,
) {
    let _perf = perf_debug!();
    let Some(request) = requests.read().last() else {
        return;
    };
    let mut script = gothic_script.lock();
    let trader_title = script
        .npc_display_name(request.trader)
        .unwrap_or_else(|| script.call_get_name(request.trader.symbol()));
    let player = npc_inventory_window(
        &mut script,
        request.player,
        "Inventory".to_string(),
        true,
        true,
    );
    let trader = npc_inventory_window(&mut script, request.trader, trader_title, true, true);
    let gold_item = resolve_gold_item(&mut script, request.player, request.trader);
    let stacks = (player.items.len(), trader.items.len());
    state.windows[PLAYER_WINDOW] = Some(player);
    state.windows[TRADER_WINDOW] = Some(trader);
    state.mode = InventoryMode::Trade;
    state.active_window = TRADER_WINDOW;
    state.gold_item = gold_item;
    state.open = true;
    info!(
        "Trade opened with npc({}): player {} stack(s), trader {} stack(s)",
        request.trader.value(),
        stacks.0,
        stacks.1
    );
}

pub fn open_loot(
    mut requests: MessageReader<OpenLoot>,
    mut state: ResMut<InventoryUiState>,
    gothic_script: Res<ScriptResource>,
    chests: Query<(&GameChest, &MobBase)>,
    npcs: Query<&GameNpc>,
) {
    let _perf = perf_debug!();
    let Some(request) = requests.read().last() else {
        return;
    };
    let mut script = gothic_script.lock();
    let player = npc_inventory_window(
        &mut script,
        request.player,
        "Inventory".to_string(),
        false,
        true,
    );
    let left = match request.source {
        LootSource::Chest(entity) => open_chest_loot_window(&mut script, entity, &chests),
        LootSource::Corpse(entity) => open_corpse_loot_window(&mut script, entity, &npcs),
    };
    let Some(left) = left else {
        return;
    };
    state.windows[PLAYER_WINDOW] = Some(player);
    state.windows[TRADER_WINDOW] = Some(left);
    state.mode = InventoryMode::Loot;
    state.active_window = TRADER_WINDOW;
    state.gold_item = None;
    state.open = true;
    state.loot_source = Some(request.source);
    state.lockpick = None;
}

/// Opens the lockpick sequence for a locked chest, the player is already
/// kneeling at it.
pub fn open_lockpick(
    mut requests: MessageReader<OpenLockpick>,
    mut state: ResMut<InventoryUiState>,
    chests: Query<&GameChest>,
    mut closed: MessageWriter<LootClosed>,
) {
    let _perf = perf_debug!();
    let Some(request) = requests.read().last() else {
        return;
    };
    let Ok(chest) = chests.get(request.chest) else {
        return;
    };
    let session = LockpickSession::new(request.chest, &chest.pick_string);
    if session.sequence.is_empty() {
        warn!(
            "Chest({}) pick_string({:?}) has no L/R steps",
            request.chest, chest.pick_string
        );
        closed.write(LootClosed {
            source: LootSource::Chest(request.chest),
        });
        return;
    }
    state.open = true;
    state.mode = InventoryMode::LockPick;
    state.windows = Default::default();
    state.active_window = PLAYER_WINDOW;
    state.gold_item = None;
    state.lockpick = Some(session);
    state.loot_source = Some(LootSource::Chest(request.chest));
}

/// Advances the lockpick sequence on `Left`/`Right` input; a wrong step resets
/// the progress.
pub fn handle_lockpick_input(
    action_state: Single<&ActionState<GuiAction>, With<GuiInputMarker>>,
    player_npc: Single<&GameNpc, With<PlayerCharacter>>,
    mut state: ResMut<InventoryUiState>,
    worker: Res<ScriptCallWorker>,
    mut opened: MessageWriter<LockpickOpened>,
) {
    let _perf = perf_debug!();
    if state.mode != InventoryMode::LockPick {
        return;
    }
    let step = if action_state.just_pressed(&GuiAction::Left) {
        Some('L')
    } else if action_state.just_pressed(&GuiAction::Right) {
        Some('R')
    } else {
        None
    };
    let Some(step) = step else {
        return;
    };
    let Some(session) = state.lockpick.as_mut() else {
        return;
    };
    let player = player_npc.instance_id();
    let expected = session.sequence.get(session.progress).copied();
    if expected != Some(step) {
        session.progress = 0;
        send_picklock(&worker, player, false, false);
        return;
    }
    session.progress += 1;
    let chest = session.chest;
    if session.progress < session.sequence.len() {
        send_picklock(&worker, player, true, false);
        return;
    }
    state.lockpick = None;
    send_picklock(&worker, player, true, true);
    opened.write(LockpickOpened { chest });
}

/// The dialog UI takes precedence: no inventory while a dialog or the journal
/// is open.
pub fn toggle_inventory(
    action_state: Single<&ActionState<SharedAction>, With<SharedInputMarker>>,
    dialog_ui: Res<DialogUiState>,
    journal_ui: Res<JournalUiState>,
    stats_ui: Res<StatsUiState>,
    mut state: ResMut<InventoryUiState>,
    gothic_script: Res<ScriptResource>,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    if !action_state.just_pressed(&SharedAction::Inventory) {
        return;
    }
    if state.open {
        state.close();
        return;
    }
    if dialog_ui.is_open() || journal_ui.is_open() || stats_ui.is_open() {
        return;
    }

    let Ok(player_npc) = player_npc.single() else {
        return;
    };
    let player_id = player_npc.instance_id();
    let mut script = gothic_script.lock();
    let window = npc_inventory_window(
        &mut script,
        player_id,
        "Inventory".to_string(),
        false,
        false,
    );
    let stacks = window.items.len();
    state.windows[PLAYER_WINDOW] = Some(window);
    state.windows[TRADER_WINDOW] = None;
    state.mode = InventoryMode::Player;
    state.active_window = PLAYER_WINDOW;
    state.gold_item = None;
    state.open = true;
    info!("Inventory opened with {stacks} item stack(s)");
}

/// Grid navigation and closing while the inventory is open. When a second
/// window is shown, moving past the left/right edge switches windows; the
/// Confirm key (left mouse button, left ctrl) applies the action of the focused
/// window for the current mode.
pub fn handle_inventory_input(
    action_state: Single<&ActionState<GuiAction>, With<GuiInputMarker>>,
    mut state: ResMut<InventoryUiState>,
    mut game_log: ResMut<GameLog>,
    gothic_script: Res<ScriptResource>,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
    mut chests: Query<&mut GameChest>,
) {
    let _perf = perf_debug!();
    if !state.open {
        return;
    }
    if action_state.just_pressed(&GuiAction::CancelAction) {
        state.close();
        return;
    }
    if state.mode == InventoryMode::LockPick {
        return;
    }

    let multi_window = state.mode != InventoryMode::Player;
    let active = state.active_window;
    let columns = InventoryStyle::COLUMNS;
    let selected = state.windows[active]
        .as_ref()
        .map_or(0, |window| window.selected);
    let slot_count = state.windows[active].as_ref().map_or(0, |window| {
        window.items.len().min(columns * InventoryStyle::ROWS)
    });

    if action_state.just_pressed(&GuiAction::Left) {
        if multi_window && active == PLAYER_WINDOW && selected.is_multiple_of(columns) {
            state.active_window = TRADER_WINDOW;
        } else if !selected.is_multiple_of(columns)
            && let Some(window) = state.windows[active].as_mut()
        {
            window.selected -= 1;
        }
    }
    if action_state.just_pressed(&GuiAction::Right) {
        let at_right_edge = selected + 1 >= slot_count || selected % columns + 1 >= columns;
        if multi_window && active == TRADER_WINDOW && at_right_edge {
            state.active_window = PLAYER_WINDOW;
        } else if selected + 1 < slot_count
            && selected % columns + 1 < columns
            && let Some(window) = state.windows[active].as_mut()
        {
            window.selected += 1;
        }
    }
    if action_state.just_pressed(&GuiAction::Up)
        && selected >= columns
        && let Some(window) = state.windows[active].as_mut()
    {
        window.selected -= columns;
    }
    if action_state.just_pressed(&GuiAction::Down)
        && selected + columns < slot_count
        && let Some(window) = state.windows[active].as_mut()
    {
        window.selected += columns;
    }

    if !action_state.just_pressed(&GuiAction::Confirm) {
        return;
    }
    match state.mode {
        InventoryMode::Trade => trade_confirm(&mut state, active, &mut game_log, &gothic_script),
        InventoryMode::Loot => {
            loot_confirm(
                &mut state,
                active,
                &mut game_log,
                &gothic_script,
                &mut chests,
            );
        }
        InventoryMode::Player => {
            if let Some(window) = state.windows[active].as_mut()
                && let Some(entry) = window.items.get(window.selected)
            {
                let (equipped_melee, equipped_ranged, equipped_armor) =
                    equip_selected_item(entry, &mut game_log, &gothic_script, player_npc);
                window.equipped_melee = equipped_melee;
                window.equipped_ranged = equipped_ranged;
                window.equipped_armor = equipped_armor;
            }
        }
        InventoryMode::LockPick => {}
    }
}

/// Emits the loot-close event when the panels leave the open state.
pub fn emit_loot_closed(
    mut state: ResMut<InventoryUiState>,
    mut closed: MessageWriter<LootClosed>,
) {
    let _perf = perf_debug!();
    if state.open {
        return;
    }
    let Some(source) = state.loot_source.take() else {
        return;
    };
    closed.write(LootClosed { source });
}

/// Trade panels belong to an open dialog, closing the dialog closes them too.
pub fn close_orphaned_trade(dialog_ui: Res<DialogUiState>, mut state: ResMut<InventoryUiState>) {
    let _perf = perf_debug!();
    if state.is_trade() && !dialog_ui.is_open() {
        state.close();
    }
}

/// Builds the left loot window of a chest, `None` when the entity is gone.
fn open_chest_loot_window(
    script: &mut ScriptManager,
    chest_entity: Entity,
    chests: &Query<(&GameChest, &MobBase)>,
) -> Option<InventoryWindowState> {
    let Ok((chest, base)) = chests.get(chest_entity) else {
        warn!("Loot request for missing chest entity({chest_entity})");
        return None;
    };
    let title = script.mob_focus_name(&base.focus_name);
    let window = chest_inventory_window(script, title, &chest.items);
    Some(window)
}

/// Builds the left loot window of a corpse, `None` when the entity is gone.
fn open_corpse_loot_window(
    script: &mut ScriptManager,
    corpse_entity: Entity,
    npcs: &Query<&GameNpc>,
) -> Option<InventoryWindowState> {
    let Ok(npc) = npcs.get(corpse_entity) else {
        warn!("Loot request for missing corpse entity({corpse_entity})");
        return None;
    };
    let npc_id = npc.instance_id();
    let title = script
        .npc_display_name(npc_id)
        .unwrap_or_else(|| script.call_get_name(npc_id.symbol()));
    let window = corpse_inventory_window(script, npc_id, title);
    Some(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_close_is_emitted_once() {
        let mut app = App::new();
        app.add_message::<LootClosed>();
        app.init_resource::<InventoryUiState>();
        app.add_systems(Update, emit_loot_closed);

        let chest = Entity::PLACEHOLDER;
        {
            let mut state = app.world_mut().resource_mut::<InventoryUiState>();
            state.open = true;
            state.loot_source = Some(LootSource::Chest(chest));
        }
        app.update();
        assert_eq!(
            app.world().resource::<Messages<LootClosed>>().len(),
            0,
            "no close while the panels stay open"
        );

        app.world_mut().resource_mut::<InventoryUiState>().open = false;
        app.update();
        assert_eq!(
            app.world().resource::<Messages<LootClosed>>().len(),
            1,
            "closing the loot panels emits one event"
        );
        assert!(
            app.world()
                .resource::<InventoryUiState>()
                .loot_source
                .is_none()
        );

        app.update();
        app.update();
        assert_eq!(
            app.world().resource::<Messages<LootClosed>>().len(),
            0,
            "the event is not repeated"
        );
    }
}
