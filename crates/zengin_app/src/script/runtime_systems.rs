//! ECS side of the script runtime: feeds game time and world facts into the
//! runtime thread.

use bevy::prelude::*;

use crate::script::async_runtime::ScriptFlowRuntime;
use zengin_world::{
    AnimationController, AppState, DialogUiState, GameNpc, NpcAutoTalkOptions, PlayerCharacter,
};
use zengin_world::{GameTime, advance_game_time};
use zengin_world::{InventoryUiState, JournalUiState};

pub struct ScriptRuntimePlugin;

impl Plugin for ScriptRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            runtime_tick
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

#[allow(clippy::type_complexity)]
#[allow(clippy::too_many_arguments)]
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
