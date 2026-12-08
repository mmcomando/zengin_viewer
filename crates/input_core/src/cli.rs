//! Command line options of the application.

use std::path::PathBuf;

use bevy::prelude::*;
use clap::Parser;

/// Command line options of the application.
#[derive(Parser, Resource, Debug, Clone)]
#[command(group(
    clap::ArgGroup::new("scenario_runs")
        .args(["scenario", "run_group"])
        .multiple(true)
))]
#[allow(clippy::struct_excessive_bools)]
pub struct Options {
    /// Run without rendering, only application logic and logs.
    #[arg(long)]
    renderless: bool,
    /// Stop the application after this many frames (mainly for headless runs).
    #[arg(long)]
    frames: Option<u64>,
    /// Record every triggered action with its frame number into this file.
    /// An existing file is removed at startup so recording starts clean.
    #[arg(long = "save-actions", value_name = "PATH")]
    save_actions: Option<PathBuf>,
    /// Run the scenario with this ID. The ID is a path under `misc/scenario`,
    /// with or without the `.ron` extension (e.g. `tests/dialog/lares`).
    /// Screenshots go to `misc/scenario_output/<id>/`, `TestScreenshot`
    /// references live in `misc/scenario_test_references/<id>/`.
    /// Repeat the flag to replay several scenarios in order, each starting from
    /// the same state a separate run would.
    #[arg(long = "scenario", value_name = "ID", action = clap::ArgAction::Append)]
    scenario: Vec<PathBuf>,
    /// Replay every scenario listed in this RON file, in file order. The path
    /// is relative to `misc/scenario` (with or without the `.ron` extension)
    /// and the file is a list of scenario IDs. Repeatable; groups run after the
    /// explicit `--scenario` entries.
    #[arg(long = "run-group", value_name = "RON", action = clap::ArgAction::Append)]
    run_group: Vec<PathBuf>,
    /// Copy the screenshots produced by `TestScreenshot` into the reference
    /// directory instead of comparing them.
    #[arg(long = "update-reference", requires = "scenario_runs")]
    update_reference: bool,
    /// Start in the main menu instead of starting a new game immediately.
    #[arg(long)]
    main_menu: bool,
    /// Use a fixed frame delta instead of the real clock.
    #[arg(long)]
    fixed_time: bool,
    /// Disable the debug GUI (egui window, gizmos and FPS overlay).
    #[arg(long)]
    no_debug_gui: bool,
    /// Disable audio output: no sound, voice or music playback. Sound/music
    /// definitions still load so script and dialog logic is unchanged.
    #[arg(long)]
    no_sound: bool,
    /// Ignore real mouse movement, so it cannot rotate the camera. Mouse buttons
    /// and scroll still work.
    #[arg(long)]
    no_mouse_input: bool,
}

impl Options {
    pub fn renderless(&self) -> bool {
        self.renderless
    }

    pub fn frames(&self) -> Option<u64> {
        self.frames
    }

    pub fn save_actions(&self) -> Option<&PathBuf> {
        self.save_actions.as_ref()
    }

    pub fn scenarios(&self) -> &[PathBuf] {
        &self.scenario
    }

    pub fn run_groups(&self) -> &[PathBuf] {
        &self.run_group
    }

    pub fn scenario(&self) -> Option<&PathBuf> {
        self.scenario.first()
    }

    pub fn update_reference(&self) -> bool {
        self.update_reference
    }

    /// Whether the run replays a scenario. Scenario runs use a hidden window
    /// with a fixed resolution.
    pub fn scenario_enabled(&self) -> bool {
        !self.scenario.is_empty() || !self.run_group.is_empty()
    }

    pub fn main_menu(&self) -> bool {
        self.main_menu
    }

    pub fn fixed_time(&self) -> bool {
        self.fixed_time
    }

    pub fn no_debug_gui(&self) -> bool {
        self.no_debug_gui
    }

    pub fn no_sound(&self) -> bool {
        self.no_sound
    }

    pub fn no_mouse_input(&self) -> bool {
        self.no_mouse_input
    }
}

#[cfg(test)]
mod tests {
    use super::Options;
    use clap::Parser as _;
    use std::path::PathBuf;

    #[test]
    fn repeated_scenario_flags_keep_their_order() {
        let options = Options::parse_from([
            "app",
            "--scenario",
            "tests/first",
            "--scenario",
            "tests/second.ron",
        ]);
        assert_eq!(
            options.scenarios(),
            [
                PathBuf::from("tests/first"),
                PathBuf::from("tests/second.ron")
            ]
        );
        assert_eq!(options.scenario(), Some(&PathBuf::from("tests/first")));
        assert!(options.scenario_enabled());
    }

    #[test]
    fn no_scenario_flag_disables_the_replay() {
        let options = Options::parse_from(["app"]);
        assert!(options.scenarios().is_empty());
        assert!(options.run_groups().is_empty());
        assert!(options.scenario().is_none());
        assert!(!options.scenario_enabled());
        assert!(!options.no_sound());
    }

    #[test]
    fn no_sound_flag_is_parsed() {
        let options = Options::parse_from(["app", "--no-sound"]);
        assert!(options.no_sound());
    }

    #[test]
    fn no_mouse_input_flag_is_parsed() {
        let options = Options::parse_from(["app", "--no-mouse-input"]);
        assert!(options.no_mouse_input());
    }

    #[test]
    fn run_group_enables_the_replay() {
        let options = Options::parse_from(["app", "--run-group", "groups/screenshot_tests.ron"]);
        assert_eq!(
            options.run_groups(),
            [PathBuf::from("groups/screenshot_tests.ron")]
        );
        assert!(options.scenarios().is_empty());
        assert!(options.scenario_enabled());
    }

    #[test]
    fn update_reference_accepts_a_run_group() {
        let options = Options::parse_from([
            "app",
            "--run-group",
            "groups/screenshot_tests",
            "--update-reference",
        ]);
        assert!(options.update_reference());
    }
}
