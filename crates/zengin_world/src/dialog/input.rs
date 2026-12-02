use bevy::prelude::*;
use dev_util::perf_debug;
use input_core::{GuiAction, GuiInputMarker};
use leafwing_input_manager::prelude::ActionState;

use super::state::{DialogRequest, DialogUiState, DialogVoice};

/// Options mode input: navigation and activation. In lines mode space ends
/// the current line early
pub fn handle_dialog_input(
    time: Res<Time>,
    action_state: Single<&ActionState<GuiAction>, With<GuiInputMarker>>,
    mut dialog_ui: ResMut<DialogUiState>,
    mut requests: MessageWriter<DialogRequest>,
    mut voices: MessageWriter<DialogVoice>,
    inventory_ui: Res<crate::gui::InventoryUiState>,
) {
    let _perf = perf_debug!();
    if !dialog_ui.is_open() || inventory_ui.is_open() {
        return;
    }

    // The press that opened the dialog must not select an option when the GUI
    // input mode takes over, so it is ignored until the grace period passed or
    // the button was released.
    let confirm_blocked = dialog_ui
        .confirm_selection_blocked(time.delta_secs(), action_state.pressed(&GuiAction::Confirm));

    if !dialog_ui.is_showing_options() {
        if action_state.just_pressed(&GuiAction::CancelAction) {
            dialog_ui.stop_current_line(&mut voices, &mut requests);
        }
        return;
    }

    if action_state.just_pressed(&GuiAction::Up) {
        dialog_ui.move_selection(-1);
    }
    if action_state.just_pressed(&GuiAction::Down) {
        dialog_ui.move_selection(1);
    }
    if !confirm_blocked && action_state.just_pressed(&GuiAction::Confirm) {
        dialog_ui.execute_selected(&mut requests);
    }
}
