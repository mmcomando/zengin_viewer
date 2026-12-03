//! Stats (character sheet) UI, driven by the `menu_status` screen of MENU.DAT.

pub(crate) mod data;
pub(crate) mod input;
pub(crate) mod render;
pub(crate) mod spawn;
pub(crate) mod state;
pub(crate) mod style;

pub use state::StatsUiState;

use bevy::prelude::*;

use crate::AppState;
use crate::world_spawn::WorldMenuText;
use crate::{MenuSource, MenuSourceHandle};

use data::{StatsMenuData, StatsMenuText};
use dev_util::perf_debug;

pub struct StatsUiPlugin;

impl Plugin for StatsUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StatsUiState>();
        app.init_resource::<StatsMenuData>();
        app.init_resource::<StatsMenuText>();
        app.add_systems(Startup, spawn::spawn_stats_ui);
        app.add_systems(OnEnter(AppState::InGame), load_stats_menu_data);
        app.add_systems(
            Update,
            (input::toggle_stats, input::close_stats_on_cancel)
                .chain()
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            render::sync_stats_ui.after(input::close_stats_on_cancel),
        );
    }
}

/// Projects `menu_status` once when entering the game. The menu script may
/// already be loaded by the main menu, otherwise this creates it.
fn load_stats_menu_data(world: &mut World) {
    let _perf = perf_debug!();
    let Some(source) = world.get_resource::<MenuSourceHandle>().cloned() else {
        error!("Status menu unavailable: MENU.DAT could not be loaded");
        world.insert_resource(StatsMenuData(None));
        return;
    };

    let definition = source.load_section("menu_status");
    if definition.is_none() {
        error!("Status menu unavailable: menu_status could not be projected");
    }

    let data = StatsMenuData(definition);
    info!(
        "Status menu loaded with {} item(s)",
        data.definition().map_or(0, |menu| menu.items.len())
    );
    world.insert_resource(data);

    let text = load_stats_menu_text(world);
    world.insert_resource(text);
}

/// Loads the menu text arrays published at world load, empty when unavailable.
fn load_stats_menu_text(world: &mut World) -> StatsMenuText {
    let Some(text) = world.get_resource::<WorldMenuText>() else {
        error!("Status menu text unavailable: the world was not loaded");
        return StatsMenuText::default();
    };
    StatsMenuText::from_world(text)
}
