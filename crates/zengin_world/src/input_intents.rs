//! Forwards the input presses runtime flows await as [`SimRequest`]s.

use bevy::prelude::*;
use input_core::{
    GameplayAction, GameplayInputMarker, GuiAction, GuiInputMarker, SharedAction, SharedInputMarker,
};
use leafwing_input_manager::prelude::ActionState;
use zengin_protocol::ScriptInputAction;

use crate::sim_port::sim_port_ready;
use crate::{AppState, SimPort, SimRequest};

/// Only the presses a flow awaits are forwarded.
const FORWARDED_GAMEPLAY: &[GameplayAction] = &[
    GameplayAction::EquipMelee,
    GameplayAction::EquipRanged,
    GameplayAction::DrawWeapon,
];
const FORWARDED_GUI: &[GuiAction] = &[];
const FORWARDED_SHARED: &[SharedAction] = &[SharedAction::Back];

pub struct InputIntentsPlugin;

impl Plugin for InputIntentsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                forward_gameplay_input,
                forward_gui_input,
                forward_shared_input,
            )
                .run_if(in_state(AppState::InGame))
                .run_if(sim_port_ready),
        );
    }
}

fn forward_gameplay_input(
    action_state: Option<Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>>,
    port: Res<SimPort>,
) {
    let Some(action_state) = action_state else {
        return;
    };
    for action in FORWARDED_GAMEPLAY {
        if action_state.just_pressed(action) {
            port.send(SimRequest::InputAction(ScriptInputAction::Gameplay(
                *action as u32,
            )));
        }
    }
}

fn forward_gui_input(
    action_state: Option<Single<&ActionState<GuiAction>, With<GuiInputMarker>>>,
    port: Res<SimPort>,
) {
    let Some(action_state) = action_state else {
        return;
    };
    for action in FORWARDED_GUI {
        if action_state.just_pressed(action) {
            port.send(SimRequest::InputAction(ScriptInputAction::Gui(
                *action as u32,
            )));
        }
    }
}

fn forward_shared_input(
    action_state: Option<Single<&ActionState<SharedAction>, With<SharedInputMarker>>>,
    port: Res<SimPort>,
) {
    let Some(action_state) = action_state else {
        return;
    };
    for action in FORWARDED_SHARED {
        if action_state.just_pressed(action) {
            port.send(SimRequest::InputAction(ScriptInputAction::Shared(
                *action as u32,
            )));
        }
    }
}
