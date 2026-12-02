use bevy::log::{info, warn};
use bevy::prelude::*;
use leafwing_input_manager::prelude::ActionState;

use crate::gui::InventoryUiState;
use crate::gui::StatsUiState;
use crate::script::journal::RefreshJournalTopics;
use crate::script::worker::ScriptCallWorker;
use crate::{DialogUiState, ScriptMessages};
use input_core::{GuiAction, GuiInputMarker, SharedAction, SharedInputMarker};

use super::data::JournalMenuData;
use super::state::{JournalFocus, JournalUiState};
use dev_util::perf_debug;

/// A journal topics request is in flight on the worker.
#[derive(Resource, Default)]
pub(crate) struct JournalTopicsPending(bool);

/// The dialog UI and the inventory take precedence over the journal.
pub fn toggle_journal(
    action_state: Single<&ActionState<SharedAction>, With<SharedInputMarker>>,
    dialog_ui: Res<DialogUiState>,
    inventory_ui: Res<InventoryUiState>,
    stats_ui: Res<StatsUiState>,
    mut state: ResMut<JournalUiState>,
    mut pending: ResMut<JournalTopicsPending>,
    menu_data: Res<JournalMenuData>,
    worker: Option<Res<ScriptCallWorker>>,
    messages: Res<ScriptMessages>,
) {
    let _perf = perf_debug!();
    if !action_state.just_pressed(&SharedAction::Journal) {
        return;
    }
    if state.open {
        state.close();
        pending.0 = false;
        return;
    }
    if pending.0 {
        return;
    }
    if dialog_ui.is_open() || inventory_ui.is_open() || stats_ui.is_open() {
        return;
    }
    if menu_data.definition().is_none() {
        warn!("Journal menu data is unavailable");
        return;
    }
    let Some(worker) = worker else {
        return;
    };

    let sender = messages.refresh_journal_topics.clone();
    worker.run(move |script| {
        sender.send(RefreshJournalTopics {
            topics: script.journal_topics(),
        });
    });
    pending.0 = true;
}

/// Opens the journal when the worker delivers its topics snapshot.
pub fn apply_journal_topics(
    mut refreshes: MessageReader<RefreshJournalTopics>,
    mut pending: ResMut<JournalTopicsPending>,
    dialog_ui: Res<DialogUiState>,
    inventory_ui: Res<InventoryUiState>,
    stats_ui: Res<StatsUiState>,
    mut state: ResMut<JournalUiState>,
) {
    let _perf = perf_debug!();
    for refresh in refreshes.read() {
        if !pending.0 {
            continue;
        }
        pending.0 = false;
        if state.open {
            continue;
        }
        if dialog_ui.is_open() || inventory_ui.is_open() || stats_ui.is_open() {
            continue;
        }
        let count = refresh.topics.len();
        state.open(refresh.topics.clone());
        info!("Journal opened with {count} topic(s)");
    }
}

/// Clears a request left over from a previous world.
pub fn reset_journal_topics_pending(mut pending: ResMut<JournalTopicsPending>) {
    pending.0 = false;
}

pub fn handle_journal_input(
    action_state: Single<&ActionState<GuiAction>, With<GuiInputMarker>>,
    mut state: ResMut<JournalUiState>,
) {
    let _perf = perf_debug!();
    if !state.open {
        return;
    }

    if state.detail_open {
        if action_state.just_pressed(&GuiAction::CancelAction) {
            state.detail_open = false;
            state.detail_scroll = 0;
            return;
        }
        if action_state.just_pressed(&GuiAction::Up) {
            state.detail_scroll = state.detail_scroll.saturating_sub(1);
        }
        if action_state.just_pressed(&GuiAction::Down) {
            state.detail_scroll += 1;
        }
        return;
    }

    if action_state.just_pressed(&GuiAction::CancelAction) {
        match state.focus {
            JournalFocus::Topics => state.focus = JournalFocus::Categories,
            JournalFocus::Categories => state.close(),
        }
        return;
    }

    match state.focus {
        JournalFocus::Categories => {
            if action_state.just_pressed(&GuiAction::Up) {
                state.move_category(-1);
            }
            if action_state.just_pressed(&GuiAction::Down) {
                state.move_category(1);
            }
            if action_state.just_pressed(&GuiAction::Right)
                || action_state.just_pressed(&GuiAction::Confirm)
            {
                state.focus = JournalFocus::Topics;
            }
        }
        JournalFocus::Topics => {
            if action_state.just_pressed(&GuiAction::Left) {
                state.focus = JournalFocus::Categories;
            }
            if action_state.just_pressed(&GuiAction::Up) {
                state.selected = state.selected.saturating_sub(1);
            }
            if action_state.just_pressed(&GuiAction::Down)
                && state.selected + 1 < state.active.len()
            {
                state.selected += 1;
            }
            if action_state.just_pressed(&GuiAction::Confirm) && !state.active.is_empty() {
                state.detail_open = true;
                state.detail_scroll = 0;
                state.detail_dirty = true;
            }
        }
    }
}
