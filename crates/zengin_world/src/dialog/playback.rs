use bevy::prelude::*;
use dev_util::perf_debug;

use super::state::{DialogRequest, DialogUiState, DialogVoice};
use crate::gui::OpenTrade;
use crate::sim_port::{NpcPortEvent, SimPort, SimRequest};
use zengin_protocol::InstanceId;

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

/// Reports the end of a dialog line batch to the npc flow, releasing the
/// `DialogOutput` action barrier that holds the actions queued behind the lines.
pub fn forward_dialog_lines_finished(
    dialog_ui: Res<DialogUiState>,
    port: Res<SimPort>,
    mut playing_for: Local<Option<InstanceId>>,
) {
    let _perf = perf_debug!();
    if dialog_ui.is_playing_lines() {
        *playing_for = dialog_ui.talking_npc();
        return;
    }
    let Some(instance) = playing_for.take() else {
        return;
    };
    port.send(SimRequest::SendNpcEvent {
        instance,
        event: NpcPortEvent::DialogLinesFinished,
    });
}
