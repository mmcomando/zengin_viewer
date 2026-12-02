//! ECS side of the script runtime: feeds game time, input presses and world
//! facts into the runtime thread.

use bevy::prelude::*;
use input_core::{
    GameplayAction, GameplayInputMarker, GuiAction, GuiInputMarker, SharedAction, SharedInputMarker,
};
use leafwing_input_manager::prelude::ActionState;

use crate::AnimationController;
use crate::AppState;
use crate::GameNpc;
use crate::PlayerCharacter;
use crate::dialog::DialogUiState;
use crate::gameplay::game_time::{GameTime, advance_game_time};
use crate::gui::{InventoryUiState, JournalUiState};
use crate::npc_perception::NpcAutoTalkOptions;
use crate::script::async_runtime::{ScriptFlowRuntime, ScriptInputAction};

/// Input actions forwarded to runtime futures. Only actions a flow awaits are
/// forwarded.
const FORWARDED_GAMEPLAY: &[GameplayAction] = &[
    GameplayAction::EquipMelee,
    GameplayAction::EquipRanged,
    GameplayAction::DrawWeapon,
];
const FORWARDED_GUI: &[GuiAction] = &[];
const FORWARDED_SHARED: &[SharedAction] = &[SharedAction::Back];

pub struct ScriptRuntimePlugin;

impl Plugin for ScriptRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                runtime_tick,
                forward_gameplay_input,
                forward_gui_input,
                forward_shared_input,
            )
                .chain()
                .after(advance_game_time)
                .run_if(in_state(AppState::InGame))
                .run_if(resource_exists::<ScriptFlowRuntime>),
        );
        // World facts stay current in every state so cancelled flows stop
        // promptly when their entities go away.
        app.add_systems(
            Update,
            sync_runtime_state.run_if(resource_exists::<ScriptFlowRuntime>),
        );
    }
}

fn runtime_tick(time: Res<Time>, game_time: Res<GameTime>, worker: Res<ScriptFlowRuntime>) {
    let game_seconds = f64::from(game_time.day.saturating_sub(1)) * 86_400.0
        + f64::from(game_time.total_hours) * 3_600.0;
    worker.tick(
        game_seconds,
        time.elapsed_secs_f64(),
        game_time.absolute_minutes(),
        game_time.minutes_of_day(),
    );
}

fn forward_gameplay_input(
    action_state: Option<Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>>,
    worker: Res<ScriptFlowRuntime>,
) {
    let Some(action_state) = action_state else {
        return;
    };
    for action in FORWARDED_GAMEPLAY {
        if action_state.just_pressed(action) {
            worker.forward_input(ScriptInputAction::Gameplay(*action as u32));
        }
    }
}

fn forward_gui_input(
    action_state: Option<Single<&ActionState<GuiAction>, With<GuiInputMarker>>>,
    worker: Res<ScriptFlowRuntime>,
) {
    let Some(action_state) = action_state else {
        return;
    };
    for action in FORWARDED_GUI {
        if action_state.just_pressed(action) {
            worker.forward_input(ScriptInputAction::Gui(*action as u32));
        }
    }
}

fn forward_shared_input(
    action_state: Option<Single<&ActionState<SharedAction>, With<SharedInputMarker>>>,
    worker: Res<ScriptFlowRuntime>,
) {
    let Some(action_state) = action_state else {
        return;
    };
    for action in FORWARDED_SHARED {
        if action_state.just_pressed(action) {
            worker.forward_input(ScriptInputAction::Shared(*action as u32));
        }
    }
}

#[allow(clippy::type_complexity)]
fn sync_runtime_state(
    worker: Res<ScriptFlowRuntime>,
    npcs: Query<&GameNpc>,
    perceiving: Query<&GameNpc, With<AnimationController>>,
    player: Query<&GameNpc, With<PlayerCharacter>>,
    auto_talk: Res<NpcAutoTalkOptions>,
    dialog: Res<DialogUiState>,
    inventory: Res<InventoryUiState>,
    journal: Res<JournalUiState>,
) {
    worker.set_live_instances(npcs.iter().map(GameNpc::instance_id));
    worker.set_perceiving_instances(perceiving.iter().map(GameNpc::instance_id));
    worker.set_player_instance(player.single().ok().map(GameNpc::instance_id));
    let enabled =
        auto_talk.enabled && !dialog.is_open() && !inventory.is_open() && !journal.is_open();
    worker.set_auto_talk(enabled);
}
