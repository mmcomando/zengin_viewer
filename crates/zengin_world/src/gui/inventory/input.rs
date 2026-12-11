use bevy::log::warn;
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use crate::DialogUiState;
use crate::PlayerCharacter;
use crate::gui::DocumentUiState;
use crate::gui::GameLog;
use crate::gui::JournalUiState;
use crate::gui::StatsUiState;
use crate::sim_port::{SimPort, SimRequest};
use crate::{GameChest, GameNpc, MobBase};
use dev_util::perf_debug;
use input_core::{GuiAction, GuiInputMarker, SharedAction, SharedInputMarker};

use super::flow::{InventoryFlowChannel, InventoryRequest};
use super::state::{
    InventoryMode, InventoryOwner, InventoryUiState, InventoryWindowState, LockpickOpened,
    LockpickSession, LootClosed, LootSource, OpenLockpick, OpenLoot, OpenTrade, PLAYER_WINDOW,
    TRADER_WINDOW,
};
use super::style::InventoryStyle;

pub fn open_trade(
    mut requests: MessageReader<OpenTrade>,
    mut state: ResMut<InventoryUiState>,
    port: Res<SimPort>,
    channel: Res<InventoryFlowChannel>,
) {
    let _perf = perf_debug!();
    if state.pending > 0 {
        return;
    }
    let Some(request) = requests.read().last() else {
        return;
    };
    state.pending += 1;
    port.send(SimRequest::StartInventoryFlow {
        request: InventoryRequest::OpenTrade {
            player: request.player,
            trader: request.trader,
        },
        channel: channel.clone(),
    });
}

pub fn open_loot(
    mut requests: MessageReader<OpenLoot>,
    mut state: ResMut<InventoryUiState>,
    port: Res<SimPort>,
    channel: Res<InventoryFlowChannel>,
    chests: Query<(&GameChest, &MobBase)>,
    npcs: Query<&GameNpc>,
) {
    let _perf = perf_debug!();
    if state.pending > 0 {
        return;
    }
    let Some(request) = requests.read().last() else {
        return;
    };
    let request = match request.source {
        LootSource::Chest(entity) => {
            let Ok((chest, base)) = chests.get(entity) else {
                return;
            };
            InventoryRequest::OpenChestLoot {
                player: request.player,
                chest: entity,
                items: chest.items.clone(),
                focus_name: base.focus_name.clone(),
            }
        }
        LootSource::Corpse(entity) => {
            let Ok(npc) = npcs.get(entity) else {
                return;
            };
            InventoryRequest::OpenCorpseLoot {
                player: request.player,
                corpse_entity: entity,
                corpse: npc.instance_id(),
            }
        }
    };
    state.pending += 1;
    port.send(SimRequest::StartInventoryFlow {
        request,
        channel: channel.clone(),
    });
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
    port: Res<SimPort>,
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
        port.send(SimRequest::PicklockResult {
            player,
            success: false,
            broken: false,
        });
        return;
    }
    session.progress += 1;
    let chest = session.chest;
    if session.progress < session.sequence.len() {
        port.send(SimRequest::PicklockResult {
            player,
            success: true,
            broken: false,
        });
        return;
    }
    state.lockpick = None;
    port.send(SimRequest::PicklockResult {
        player,
        success: true,
        broken: true,
    });
    opened.write(LockpickOpened { chest });
}

/// The dialog UI takes precedence: no inventory while a dialog or the journal
/// is open.
pub fn toggle_inventory(
    action_state: Single<&ActionState<SharedAction>, With<SharedInputMarker>>,
    dialog_ui: Res<DialogUiState>,
    mut document_ui: ResMut<DocumentUiState>,
    journal_ui: Res<JournalUiState>,
    stats_ui: Res<StatsUiState>,
    mut state: ResMut<InventoryUiState>,
    port: Res<SimPort>,
    channel: Res<InventoryFlowChannel>,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    if !action_state.just_pressed(&SharedAction::Inventory) {
        return;
    }
    if document_ui.is_open() {
        document_ui.close();
        return;
    }
    if state.open {
        state.close();
        return;
    }
    if state.pending > 0 || dialog_ui.is_open() || journal_ui.is_open() || stats_ui.is_open() {
        return;
    }

    let Ok(player_npc) = player_npc.single() else {
        return;
    };
    state.pending += 1;
    port.send(SimRequest::StartInventoryFlow {
        request: InventoryRequest::OpenPlayer {
            player: player_npc.instance_id(),
        },
        channel: channel.clone(),
    });
}

/// Grid navigation and closing while the inventory is open. When a second
/// window is shown, moving past the left/right edge switches windows; the
/// Confirm key (left mouse button, left ctrl) applies the action of the focused
/// window for the current mode.
#[allow(clippy::too_many_arguments)]
pub fn handle_inventory_input(
    action_state: Single<&ActionState<GuiAction>, With<GuiInputMarker>>,
    mut state: ResMut<InventoryUiState>,
    mut game_log: ResMut<GameLog>,
    port: Res<SimPort>,
    channel: Res<InventoryFlowChannel>,
    chests: Query<&GameChest>,
) {
    let _perf = perf_debug!();
    if !state.open {
        return;
    }
    if action_state.just_pressed(&GuiAction::CancelAction) && state.pending == 0 {
        state.close();
        return;
    }
    if state.mode == InventoryMode::LockPick || state.pending > 0 {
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
    let request = match state.mode {
        InventoryMode::Trade => trade_request(&state, active, &mut game_log),
        InventoryMode::Loot => loot_request(&state, active, &chests),
        InventoryMode::Player => use_request(&state),
        InventoryMode::LockPick => None,
    };
    let Some(request) = request else {
        return;
    };
    state.pending += 1;
    port.send(SimRequest::StartInventoryFlow {
        request,
        channel: channel.clone(),
    });
}

fn trade_request(
    state: &InventoryUiState,
    active: usize,
    game_log: &mut GameLog,
) -> Option<InventoryRequest> {
    let entry = state.windows[active]
        .as_ref()?
        .items
        .get(state.windows[active].as_ref()?.selected)?
        .clone();
    let buying = active == TRADER_WINDOW;
    let price = if buying {
        entry.buy_price()
    } else {
        entry.sell_price()
    };
    let player = window_npc(state.windows[PLAYER_WINDOW].as_ref())?;
    let trader = window_npc(state.windows[TRADER_WINDOW].as_ref())?;
    if buying {
        let player_gold = state.windows[PLAYER_WINDOW]
            .as_ref()
            .map_or(0, |window| window.gold_count);
        if player_gold < price {
            game_log.add(format!("Not enough gold for {} ({price})", entry.name));
            return None;
        }
    }
    let gold_item = state.gold_item;
    if price > 0 && gold_item.is_none() {
        warn!("Trade has no gold item, {} was not traded", entry.name);
        return None;
    }
    Some(InventoryRequest::Trade {
        player,
        trader,
        item: entry.instance_id,
        item_name: entry.name,
        price,
        buying,
        gold_item,
        player_selected: state.windows[PLAYER_WINDOW]
            .as_ref()
            .map_or(0, |window| window.selected),
        trader_selected: state.windows[TRADER_WINDOW]
            .as_ref()
            .map_or(0, |window| window.selected),
        trader_title: state.windows[TRADER_WINDOW]
            .as_ref()
            .map_or_default(|window| window.title.clone()),
    })
}

fn loot_request(
    state: &InventoryUiState,
    active: usize,
    chests: &Query<&GameChest>,
) -> Option<InventoryRequest> {
    let source = state.loot_source?;
    let entry = state.windows[active]
        .as_ref()?
        .items
        .get(state.windows[active].as_ref()?.selected)?
        .clone();
    let player = window_npc(state.windows[PLAYER_WINDOW].as_ref())?;
    let taking = active == TRADER_WINDOW;
    let player_selected = state.windows[PLAYER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let other_selected = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or(0, |window| window.selected);
    let other_title = state.windows[TRADER_WINDOW]
        .as_ref()
        .map_or_default(|window| window.title.clone());
    match source {
        LootSource::Chest(chest_entity) => {
            let chest = chests.get(chest_entity).ok()?;
            Some(InventoryRequest::ChestLoot {
                player,
                chest: chest_entity,
                items: chest.items.clone(),
                item: entry.instance_id,
                item_name: entry.name,
                taking,
                player_selected,
                chest_selected: other_selected,
                chest_title: other_title,
            })
        }
        LootSource::Corpse(corpse_entity) => {
            let corpse = window_npc(state.windows[TRADER_WINDOW].as_ref())?;
            Some(InventoryRequest::CorpseLoot {
                player,
                corpse_entity,
                corpse,
                item: entry.instance_id,
                item_name: entry.name,
                player_selected,
                corpse_selected: other_selected,
                corpse_title: other_title,
            })
        }
    }
}

fn use_request(state: &InventoryUiState) -> Option<InventoryRequest> {
    let window = state.windows[PLAYER_WINDOW].as_ref()?;
    let entry = window.items.get(window.selected)?.clone();
    let player = window_npc(Some(window))?;
    Some(InventoryRequest::Use {
        player,
        entry,
        player_selected: window.selected,
    })
}

fn window_npc(window: Option<&InventoryWindowState>) -> Option<crate::InstanceId> {
    match window?.owner {
        InventoryOwner::Npc(npc) => Some(npc),
        InventoryOwner::Chest => None,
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
    if state.pending == 0 && state.is_trade() && !dialog_ui.is_open() {
        state.close();
    }
}
