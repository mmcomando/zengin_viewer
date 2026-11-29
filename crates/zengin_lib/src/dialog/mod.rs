pub(crate) mod camera;
pub(crate) mod flow;
pub(crate) mod input;
pub(crate) mod playback;
pub(crate) mod script_flow;
pub(crate) mod sounds;
pub(crate) mod state;
pub(crate) mod ui;

pub use sounds::SpeechSounds;

pub use state::DialogRequest;
pub use state::DialogUiState;
pub use state::DialogVoice;

use crate::AppState;
use crate::gameplay::camera::EditorMode;
use crate::script::bridge::ScriptChangesApplied;
use crate::script::worker::ScriptCallWorker;
use bevy::prelude::*;
use dev_util::perf_debug;
use input_core::InputMode;

pub struct GameDialogPlugin;

impl Plugin for GameDialogPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DialogUiState>();
        app.init_resource::<camera::DialogCameraShots>();
        app.add_message::<DialogRequest>();
        app.add_message::<DialogVoice>();
        app.add_systems(Startup, ui::override_default_font);
        app.add_systems(Startup, ui::spawn_dialog_ui);
        app.add_systems(
            Update,
            script_flow::seed_dialog_flow.run_if(in_state(AppState::InGame)),
        );
        // The UI systems emit requests, `forward_dialog_requests` sends them to
        // the dialog flow; the flow publishes its results as external messages
        // that the `apply_dialog_*` systems consume below.
        app.add_systems(
            Update,
            (
                flow::show_requested_npc_dialog,
                flow::show_closest_npc_dialog,
                input::handle_dialog_input,
                playback::advance_dialog_playback,
                flow::forward_dialog_requests,
            )
                .chain()
                .before(ScriptChangesApplied)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            sync_script_dialog_state
                .in_set(ScriptChangesApplied)
                .run_if(in_state(AppState::InGame))
                .run_if(resource_exists::<ScriptCallWorker>),
        );
        app.add_systems(
            Update,
            (
                flow::apply_dialog_opened,
                flow::apply_dialog_options,
                flow::apply_dialog_executed,
                flow::apply_dialog_closed,
                flow::handle_dialog_close,
                flow::forward_dialog_closed,
                camera::aim_dialog_camera,
                ui::sync_dialog_ui,
            )
                .chain()
                .after(ScriptChangesApplied)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            sync_input_mode
                .after(ScriptChangesApplied)
                .after(crate::gui::ChapterScreenUpdated),
        );
    }
}

/// Exposes the dialog session to the script (`InfoManager_HasFinished`).
fn sync_script_dialog_state(
    dialog_ui: Res<DialogUiState>,
    worker: Res<ScriptCallWorker>,
    mut last: Local<Option<bool>>,
) {
    let _perf = perf_debug!();
    let open = dialog_ui.is_open();
    if *last == Some(open) {
        return;
    }
    *last = Some(open);
    worker.run(move |script| script.set_dialog_active(open));
}

/// While editor mode is active in game the input mode is editor, while a
/// dialog, the inventory, the journal or the stats menu is open the input mode
/// is GUI navigation, otherwise gameplay.
pub fn sync_input_mode(
    state: Res<State<AppState>>,
    editor_mode: Res<EditorMode>,
    dialog_ui: Res<DialogUiState>,
    chapter_screen: Res<crate::gui::ChapterScreenState>,
    inventory_ui: Res<crate::gui::InventoryUiState>,
    journal_ui: Res<crate::gui::JournalUiState>,
    stats_ui: Res<crate::gui::StatsUiState>,
    mut input_mode: ResMut<InputMode>,
) {
    let _perf = perf_debug!();
    let mode = if *state.get() == AppState::InGame && editor_mode.is_enabled() {
        InputMode::Editor
    } else if *state.get() == AppState::MainMenu
        || chapter_screen.is_open()
        || dialog_ui.is_open()
        || inventory_ui.is_open()
        || journal_ui.is_open()
        || stats_ui.is_open()
    {
        InputMode::Gui
    } else {
        InputMode::Gameplay
    };
    if *input_mode != mode {
        *input_mode = mode;
    }
}
