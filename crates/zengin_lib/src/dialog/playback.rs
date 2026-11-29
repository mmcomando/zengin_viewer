use bevy::prelude::*;
use dev_util::perf_debug;

use super::state::{DialogRequest, DialogUiState, DialogVoice};
use crate::gui::OpenTrade;

/// Advances the one line at a time playback
pub fn advance_dialog_playback(
    time: Res<Time>,
    mut dialog_ui: ResMut<DialogUiState>,
    mut voices: MessageWriter<DialogVoice>,
    mut requests: MessageWriter<DialogRequest>,
    mut trade_requests: MessageWriter<OpenTrade>,
) {
    let _perf = perf_debug!();
    if !dialog_ui.is_open() {
        return;
    }
    dialog_ui.advance_playback(time.delta(), &mut voices, &mut requests);
    if !dialog_ui.take_pending_trade() {
        return;
    }
    let (Some(player), Some(trader)) = (dialog_ui.npc_player, dialog_ui.npc_talk_to) else {
        return;
    };
    trade_requests.write(OpenTrade { player, trader });
}
