use bevy::log::{info, warn};
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use crate::PlayerCharacter;
use crate::gui::{DocumentUiState, InventoryUiState, JournalUiState};
use crate::{DialogUiState, NpcStats};
use input_core::{GuiAction, GuiInputMarker, SharedAction, SharedInputMarker};

use super::data::{StatsMenuText, StatsSnapshot};
use super::state::StatsUiState;
use dev_util::perf_debug;

/// The dialog, inventory and journal take precedence over the stats screen.
pub fn toggle_stats(
    action_state: Single<&ActionState<SharedAction>, With<SharedInputMarker>>,
    dialog_ui: Res<DialogUiState>,
    document_ui: Res<DocumentUiState>,
    inventory_ui: Res<InventoryUiState>,
    journal_ui: Res<JournalUiState>,
    mut state: ResMut<StatsUiState>,
    text: Res<StatsMenuText>,
    player_stats: Query<&NpcStats, With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    if !action_state.just_pressed(&SharedAction::Stats) {
        return;
    }
    if state.is_open() {
        state.close();
        return;
    }
    if dialog_ui.is_open()
        || document_ui.is_open()
        || inventory_ui.is_open()
        || journal_ui.is_open()
    {
        return;
    }

    let Ok(sheet) = player_stats.single() else {
        warn!("Stats menu: the player npc is not spawned");
        return;
    };
    let snapshot = StatsSnapshot::from_stats(sheet, &text);
    info!(
        "Stats menu opened: guild({}), level({})",
        snapshot.guild(),
        snapshot.level()
    );
    state.open(snapshot);
}

pub fn close_stats_on_cancel(
    action_state: Single<&ActionState<GuiAction>, With<GuiInputMarker>>,
    mut state: ResMut<StatsUiState>,
) {
    let _perf = perf_debug!();
    if state.is_open() && action_state.just_pressed(&GuiAction::CancelAction) {
        state.close();
    }
}
