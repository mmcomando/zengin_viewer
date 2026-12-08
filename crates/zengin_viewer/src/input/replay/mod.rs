//! Replay of a scenario file, enabled by `--scenario`.
//!
//! A scenario ID is a path under `misc/scenario`, with or without the `.ron`
//! extension. Screenshot paths inside the file are resolved relative to
//! `misc/scenario_output/<id>/` and must not be absolute. `TestScreenshot`
//! additionally compares with (or, with `--update-reference`, copies into)
//! `misc/scenario_test_references/<id>/`.

mod actions;
mod camera_curve;
mod command;
mod failures;
mod frame_times;
mod log_check;
mod scenario;
mod screenshot;
mod state;
mod world;

#[cfg(test)]
mod tests;

pub(crate) use command::{DEFAULT_FRAME_DT, RecordedAction, ReplayCommand};
pub(crate) use scenario::apply_scenario_window_settings;

use bevy::prelude::*;
use leafwing_input_manager::plugin::InputManagerSystem;

use crate::input::actions::update_input_mode;
use zengin_world::camera_toggle_input;

use actions::replay_actions;
use camera_curve::advance_camera_curve;
use command::apply_replay_locations;
use failures::{TestFailures, report_failures_on_exit};
use frame_times::{FrameTimeGather, record_frame_times};
use scenario::{finish_scenario, load_scenario, scenario_frame_limit, start_pending_scenario};
use state::PendingLocations;

/// Replays the actions recorded with `--save-actions`.
pub struct ActionReplayPlugin;

impl Plugin for ActionReplayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_scenario);
        // Synthetic actions must be applied in the `ManualControl` set, after
        // the input manager recomputed the action states from raw device
        // input, otherwise they are overridden before consumers read them.
        app.add_systems(
            PreUpdate,
            replay_actions
                .in_set(InputManagerSystem::ManualControl)
                .after(update_input_mode),
        );
        // Location commands are applied after the camera toggle, so a camera
        // switch sync point overrides the toggle's placement at the drifted
        // free camera.
        app.add_systems(PreUpdate, apply_replay_locations.after(camera_toggle_input));
        app.add_systems(
            Update,
            (advance_camera_curve, finish_scenario, scenario_frame_limit),
        );
        // Wall-clock durations are gathered via `Instant`: the fixed-time
        // delta of the simulation would otherwise hide the real frame cost.
        app.add_systems(First, record_frame_times);
        // The scenario reset despawns world entities, so the next scenario starts
        // from `First` after the previous frame's commands were applied.
        app.add_systems(First, start_pending_scenario);
        // Without `ExitGame` (frame limit) `finish_scenario` never runs its exit
        // path, so report collected test failures when an exit is requested.
        app.add_systems(Last, report_failures_on_exit);
        app.init_resource::<PendingLocations>();
        app.init_resource::<TestFailures>();
        app.init_resource::<FrameTimeGather>();
        app.init_resource::<scenario::PendingScenario>();
        app.init_resource::<scenario::ScenarioReport>();
    }
}
