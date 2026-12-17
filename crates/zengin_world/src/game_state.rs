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

/// Visibility and progress state of the full-screen loading screen.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct LoadingScreenState {
    active: bool,
    waiting_for_world: bool,
    min_frames_remaining: u32,
    max_pending: usize,
    open_serial: u64,
}

impl LoadingScreenState {
    /// Starts a loading session that waits for a world load and stays visible
    /// for at least `min_frames` rendered frames.
    pub fn start(&mut self, min_frames: u32) {
        self.active = true;
        self.waiting_for_world = true;
        self.min_frames_remaining = min_frames;
        self.max_pending = 0;
        self.open_serial = self.open_serial.wrapping_add(1);
    }

    /// Starts an in-game streaming session without a minimum frame count or a
    /// pending world load.
    pub fn auto_start(&mut self) -> bool {
        if self.active {
            return false;
        }
        self.active = true;
        self.waiting_for_world = false;
        self.min_frames_remaining = 0;
        self.max_pending = 0;
        self.open_serial = self.open_serial.wrapping_add(1);
        true
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_waiting_for_world(&self) -> bool {
        self.waiting_for_world
    }

    pub fn open_serial(&self) -> u64 {
        self.open_serial
    }

    pub fn max_pending(&self) -> usize {
        self.max_pending
    }

    pub fn mark_world_ready(&mut self) {
        self.waiting_for_world = false;
    }

    pub fn is_complete(&self, important_pending: usize) -> bool {
        !self.active
            || (!self.waiting_for_world && self.min_frames_remaining == 0 && important_pending == 0)
    }

    pub fn finish(&mut self) {
        self.active = false;
        self.waiting_for_world = false;
        self.min_frames_remaining = 0;
    }

    pub fn reset(&mut self) {
        self.active = false;
        self.waiting_for_world = false;
        self.min_frames_remaining = 0;
        self.max_pending = 0;
    }

    /// Advances the session by one frame and returns whether it is still active.
    pub fn advance(&mut self, important_pending: usize, screen_ready: bool) -> bool {
        if !self.active {
            return false;
        }
        self.max_pending = self.max_pending.max(important_pending);
        if screen_ready && self.min_frames_remaining > 0 {
            self.min_frames_remaining -= 1;
        }
        if !self.waiting_for_world && self.min_frames_remaining == 0 && important_pending == 0 {
            self.active = false;
            return false;
        }
        true
    }

    /// Fraction of the maximum observed important load count that is done.
    pub fn progress(&self, important_pending: usize) -> f32 {
        if self.max_pending == 0 {
            return 0.0;
        }
        let remaining = important_pending.min(self.max_pending);
        (self.max_pending - remaining) as f32 / self.max_pending as f32
    }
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
        app.init_resource::<LoadingScreenState>();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_waits_for_world_and_minimum_frames() {
        let mut state = LoadingScreenState::default();
        state.start(2);
        assert!(state.is_active());
        assert!(state.is_waiting_for_world());
        assert!(!state.is_complete(0));

        assert!(state.advance(0, false));
        assert!(state.advance(0, true));
        assert!(state.advance(0, true));
        assert!(state.is_active());
        assert!(!state.is_complete(0));

        state.mark_world_ready();
        assert!(state.is_complete(0));
        state.finish();
        assert!(!state.is_active());
        assert!(state.is_complete(5));
    }

    #[test]
    fn auto_session_tracks_max_pending_and_completes() {
        let mut state = LoadingScreenState::default();
        assert!(state.auto_start());
        assert!(state.advance(3, true));
        assert_eq!(state.max_pending(), 3);
        assert!(state.progress(3) <= f32::EPSILON);

        assert!(state.advance(1, true));
        assert_eq!(state.max_pending(), 3);
        assert!((state.progress(1) - 2.0 / 3.0).abs() < 1e-5);

        assert!(!state.advance(0, true));
        assert!(!state.is_active());
    }

    #[test]
    fn start_resets_the_max_pending_count() {
        let mut state = LoadingScreenState::default();
        state.auto_start();
        assert!(state.advance(5, true));
        assert_eq!(state.max_pending(), 5);

        state.start(20);
        assert_eq!(state.max_pending(), 0);
        assert!(state.progress(0) <= f32::EPSILON);
        assert!(!state.auto_start());
    }
}
