use avian3d::prelude::*;
use bevy::prelude::*;
use dev_util::perf_debug;

/// Top-level application state. The game world exists in [`AppState::InGame`]
/// and is being built in [`AppState::LoadScreen`].
#[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppState {
    /// The world is fully loaded and gameplay systems run.
    #[default]
    InGame,
    MainMenu,
    /// The world is being spawned or restored. Physics is frozen and the
    /// character controller does not run until the transition to
    /// [`AppState::InGame`].
    LoadScreen,
}

/// Whether a game world finished loading and is safe to inspect or save.
/// Unlike the state it is not cleared by opening the main menu, so an in-game
/// save request made from the menu still sees a loaded world.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct WorldLoaded(pub bool);

/// Run condition for systems that require a fully loaded world.
pub fn world_is_loaded(loaded: Res<WorldLoaded>) -> bool {
    loaded.0
}

/// Blocks world preparation until the loading screen is visible with its
/// artwork loaded, so the first heavy loading frame does not hide the screen.
/// Defaults to `true` so partial apps without the loading screen can spawn.
#[derive(Resource, Debug, Clone, Copy)]
pub struct LoadingScreenReady(pub bool);

impl Default for LoadingScreenReady {
    fn default() -> Self {
        Self(true)
    }
}

/// Run condition for the heavy loading work that must wait for the loading
/// screen.
pub fn loading_screen_ready(ready: Res<LoadingScreenReady>) -> bool {
    ready.0
}

/// Marks the point in the update after which the game script and the data it
/// publishes are available. The script host fills this set.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct GameScriptLoaded;

/// Inserted with the game script once its symbols and instances can be read.
#[derive(Resource)]
pub struct GameScriptReadyMarker;

pub struct GameStatePlugin;

impl Plugin for GameStatePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WorldLoaded>();
        app.init_resource::<LoadingScreenReady>();
        app.add_systems(OnEnter(AppState::MainMenu), pause_physics);
        app.add_systems(OnExit(AppState::MainMenu), resume_physics);
        app.add_systems(
            OnEnter(AppState::LoadScreen),
            (pause_physics, mark_world_unloaded),
        );
        app.add_systems(OnExit(AppState::LoadScreen), resume_physics);
        app.add_systems(OnEnter(AppState::InGame), mark_world_loaded);
    }
}

fn pause_physics(mut time: ResMut<Time<Physics>>) {
    let _perf = perf_debug!();
    time.pause();
}

fn resume_physics(mut time: ResMut<Time<Physics>>) {
    let _perf = perf_debug!();
    time.unpause();
}

fn mark_world_loaded(mut loaded: ResMut<WorldLoaded>) {
    let _perf = perf_debug!();
    loaded.0 = true;
}

fn mark_world_unloaded(mut loaded: ResMut<WorldLoaded>) {
    let _perf = perf_debug!();
    loaded.0 = false;
}
