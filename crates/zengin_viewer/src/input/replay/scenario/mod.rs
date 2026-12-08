mod report;
mod workdir;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};

use bevy::prelude::*;
use bevy::render::view::window::screenshot::Screenshot;
use ron::Options as RonOptions;
use ron::extensions::Extensions;

use super::{DEFAULT_FRAME_DT, ReplayCommand};
use crate::app::FrameLimit;
use crate::debug::DebugNpc;
use crate::input::log_capture::LogBuffer;
use crate::test_world::reset_test_world;
use input_core::{InputMode, Options};

use super::failures::TestFailures;
use super::frame_times::FrameTimeGather;
use super::state::{ActionReplay, PendingLocations};
use dev_util::perf_debug;
pub(super) use report::ScenarioReport;
use workdir::reset_scenario_workdir;
use zengin_world::AppState;

/// Root directory of the scenario files.
const SCENARIO_ROOT: &str = "misc/scenario";
/// Root directory of the scenario workdirs.
const SCENARIO_OUTPUT_ROOT: &str = "misc/scenario_output";
/// Root directory of the reference screenshots compared by `TestScreenshot`.
const SCENARIO_REFERENCE_ROOT: &str = "misc/scenario_test_references";

/// Resolution used for scenario runs.
const SCENARIO_WINDOW_RESOLUTION: (u32, u32) = (1024, 768);

/// A replay command with its resolved execution frame.
#[derive(Clone, Debug)]
pub(super) struct ScheduledCommand {
    pub(super) frame: u64,
    pub(super) command: ReplayCommand,
}

/// Where a scenario run reads its commands from and writes its outputs to.
pub(super) struct ScenarioLayout {
    /// RON file with the replay commands.
    pub(super) scenario_file: PathBuf,
    /// Scenario ID without the `.ron` extension, e.g. `tests/dialog/lares`.
    pub(super) id: PathBuf,
    /// Directory relative screenshot paths resolve against, cleared on start.
    pub(super) workdir: PathBuf,
    /// Root directory of the `TestScreenshot` reference screenshots.
    pub(super) reference_root: PathBuf,
    /// Copy produced test screenshots into the reference instead of comparing.
    pub(super) update_reference: bool,
}

impl ScenarioLayout {
    /// Resolves a scenario ID (a path under [`SCENARIO_ROOT`], with or without
    /// the `.ron` extension) to its file, workdir and reference directory.
    pub(super) fn from_id(id: &Path, update_reference: bool) -> Self {
        let id = normalize_scenario_id(id, "--scenario");
        let mut scenario_file = Path::new(SCENARIO_ROOT).join(&id);
        if scenario_file.extension().is_none_or(|ext| ext != "ron") {
            scenario_file.set_extension("ron");
        }
        let id = scenario_file
            .strip_prefix(SCENARIO_ROOT)
            .map_or_else(|_| id.clone(), Path::to_path_buf)
            .with_extension("");
        Self {
            workdir: Path::new(SCENARIO_OUTPUT_ROOT).join(&id),
            reference_root: Path::new(SCENARIO_REFERENCE_ROOT).join(&id),
            id,
            scenario_file,
            update_reference,
        }
    }
}

/// Rejects scenario IDs that would escape the scenario root. A path that
/// starts with the root itself is accepted, so both `tests/foo` and
/// `misc/scenario/tests/foo.ron` name the same scenario.
fn normalize_scenario_id(id: &Path, flag: &str) -> PathBuf {
    let id = id.strip_prefix(SCENARIO_ROOT).unwrap_or(id);
    if id.as_os_str().is_empty() {
        panic!("{flag} needs a path under {SCENARIO_ROOT}");
    }
    for component in id.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => panic!(
                "{flag} {} must be a relative path under {SCENARIO_ROOT} \
                 without `..` components",
                id.display()
            ),
        }
    }
    id.to_path_buf()
}

/// Applies the scenario window settings for scenario runs: hidden window with
/// a fixed resolution, so screenshots are reproducible.
pub(crate) fn apply_scenario_window_settings(window: &mut Window, scenario_enabled: bool) {
    if !scenario_enabled {
        return;
    }
    window.visible = false;
    window.resolution = SCENARIO_WINDOW_RESOLUTION.into();
}

/// Scenarios that were given on the command line but not started yet, in
/// order. Each of them starts from a freshly reset world once the previous one
/// ends.
#[derive(Resource, Default)]
pub(super) struct RemainingScenarios(VecDeque<ScenarioLayout>);

impl RemainingScenarios {
    fn pop(&mut self) -> Option<ScenarioLayout> {
        self.0.pop_front()
    }
}

/// Scenario requested by the end of the previous one, started from an exclusive
/// `First` system before any of the next frame's entity commands exist.
#[derive(Resource, Default)]
pub(super) struct PendingScenario(Option<(ScenarioLayout, bool)>);

/// Resolves every scenario given directly or through `--run-group` files, in
/// order. Group entries use the same scenario-ID rules and are appended after
/// the explicit `--scenario` entries.
fn scenario_layouts(options: &Options) -> Vec<ScenarioLayout> {
    let mut layouts: Vec<ScenarioLayout> = options
        .scenarios()
        .iter()
        .map(|id| ScenarioLayout::from_id(id, options.update_reference()))
        .collect();
    for group in options.run_groups() {
        layouts.extend(run_group_layouts(group, options.update_reference()));
    }
    layouts
}

/// Reads a `--run-group` file: a RON list of scenario IDs, run in file order.
fn run_group_layouts(group: &Path, update_reference: bool) -> Vec<ScenarioLayout> {
    let file = resolve_run_group_file(group);
    let contents = fs::read_to_string(&file).unwrap_or_else(|error| {
        panic!("Failed to read scenario group {}: {error}", file.display())
    });
    let ids: Vec<String> = RonOptions::default()
        .with_default_extension(Extensions::IMPLICIT_SOME)
        .from_str(&contents)
        .unwrap_or_else(|error| {
            panic!("Failed to parse scenario group {}: {error}", file.display());
        });
    info!(
        "Run group {} lists {} scenario(s)",
        file.display(),
        ids.len()
    );
    ids.iter()
        .map(|id| ScenarioLayout::from_id(Path::new(id), update_reference))
        .collect()
}

/// Resolves a `--run-group` path (`groups/screenshot_tests`) to its file under
/// the scenario root, adding the `.ron` extension when missing.
fn resolve_run_group_file(path: &Path) -> PathBuf {
    let relative = normalize_scenario_id(path, "--run-group");
    let mut file = Path::new(SCENARIO_ROOT).join(relative);
    if file.extension().is_none_or(|ext| ext != "ron") {
        file.set_extension("ron");
    }
    file
}

/// Loads and prepares the first scenario file named by the command line
/// options.
///
/// Outputs of the scenario (screenshots) resolve against the scenario workdir.
pub(super) fn load_scenario(
    options: Res<Options>,
    mut report: ResMut<ScenarioReport>,
    failures: Res<TestFailures>,
    mut commands: Commands,
) {
    let _perf = perf_debug!();
    let mut layouts = scenario_layouts(&options);
    if layouts.is_empty() {
        return;
    }
    let first = layouts.remove(0);
    let replay = prepare_replay(&first, options.renderless());
    log_started_scenario(&replay, &first);
    report.start(first.id.clone(), failures.count());
    commands.insert_resource(replay);
    commands.insert_resource(RemainingScenarios(layouts.into()));
}

fn log_started_scenario(replay: &ActionReplay, layout: &ScenarioLayout) {
    info!(
        "Replaying {} scenario command(s) from {:?} (id {:?})",
        replay.commands.len(),
        layout.scenario_file,
        layout.id
    );
}

/// Reads a scenario file and replaces its `IncludeScenario` commands with the
/// commands of the included scenarios. Include paths resolve against `root`.
pub(super) fn load_scenario_commands(
    root: &Path,
    path: &Path,
) -> Result<Vec<ReplayCommand>, String> {
    let mut stack = vec![path.to_path_buf()];
    read_and_expand(root, path, &mut stack)
}

fn read_and_expand(
    root: &Path,
    path: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<Vec<ReplayCommand>, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let commands: Vec<ReplayCommand> = RonOptions::default()
        .with_default_extension(Extensions::IMPLICIT_SOME)
        .from_str(&contents)
        .map_err(|error| format!("failed to parse {}: {error}", path.display()))?;

    let mut expanded = Vec::with_capacity(commands.len());
    for command in commands {
        let ReplayCommand::IncludeScenario { path: include } = &command else {
            expanded.push(command);
            continue;
        };
        let include_path = resolve_include_path(root, include)?;
        if stack.contains(&include_path) {
            return Err(format!(
                "{} includes {include:?}, which is already being included",
                path.display()
            ));
        }
        stack.push(include_path.clone());
        expanded.extend(
            read_and_expand(root, &include_path, stack)
                .map_err(|error| format!("{} includes {include:?}: {error}", path.display()))?,
        );
        stack.pop();
    }
    Ok(expanded)
}

/// Resolves an `IncludeScenario` path (`/test_room`) to its file under `root`,
/// adding the `.ron` extension when missing.
pub(super) fn resolve_include_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    let Some(relative) = path.strip_prefix('/') else {
        return Err(format!(
            "IncludeScenario path {path:?} must start with `/` and is relative to \
             {}",
            root.display()
        ));
    };
    let relative = Path::new(relative);
    if relative.as_os_str().is_empty() {
        return Err(format!("IncludeScenario path {path:?} names no scenario"));
    }
    if !relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(format!(
            "IncludeScenario path {path:?} must be a plain path under {} \
             without `.` or `..` components",
            root.display()
        ));
    }
    let mut file = root.join(relative);
    if file.extension().is_none_or(|ext| ext != "ron") {
        file.set_extension("ron");
    }
    Ok(file)
}

/// Resets the scenario workdir and parses the scenario file.
///
/// Panics when the scenario file is missing, unreadable or malformed, since
/// that is a broken invocation rather than a degraded replay.
fn prepare_replay(layout: &ScenarioLayout, renderless: bool) -> ActionReplay {
    if !layout.scenario_file.exists() {
        panic!(
            "Scenario file {} does not exist; scenario IDs are paths under {SCENARIO_ROOT}",
            layout.scenario_file.display()
        );
    }
    reset_scenario_workdir(&layout.workdir);
    match read_replay(layout, renderless) {
        Ok(replay) => replay,
        Err(error) => panic!("Failed to prepare scenario: {error}"),
    }
}

fn read_replay(layout: &ScenarioLayout, renderless: bool) -> Result<ActionReplay, String> {
    let commands = load_scenario_commands(Path::new(SCENARIO_ROOT), &layout.scenario_file)?;
    let commands = schedule_commands(commands);
    Ok(ActionReplay {
        workdir: layout.workdir.clone(),
        reference_root: layout.reference_root.clone(),
        update_reference: layout.update_reference,
        renderless,
        commands,
        next: 0,
        frame: 0,
        exit_requested: false,
        advancing: false,
        held_buttons: HashSet::new(),
        started_buttons: HashSet::new(),
        released_buttons: HashSet::new(),
        held_axes: HashMap::new(),
    })
}

/// Resolves the absolute frame of every command. Every command runs
/// [`DEFAULT_FRAME_DT`] after the previous one, except `Wait`, which runs
/// `frame_dt` after it.
pub(super) fn schedule_commands(commands: Vec<ReplayCommand>) -> Vec<ScheduledCommand> {
    let mut previous_frame: u64 = 0;
    let mut scheduled = Vec::with_capacity(commands.len());
    for command in commands {
        let delay = if let ReplayCommand::Wait { frame_dt } = &command {
            *frame_dt
        } else {
            DEFAULT_FRAME_DT
        };
        let frame = previous_frame.saturating_add(delay);
        previous_frame = frame;
        scheduled.push(ScheduledCommand { frame, command });
    }
    scheduled
}

/// Ends the current scenario after an explicit `ExitGame` once all pending
/// screenshots were captured and compared, so comparisons are never skipped by
/// leaving early. When more scenarios were given, the next one starts instead
/// of exiting; the last one reports collected test failures as the run result.
pub(super) fn finish_scenario(
    mut replay: Option<ResMut<ActionReplay>>,
    screenshots: Query<(), With<Screenshot>>,
    mut pending: Option<ResMut<RemainingScenarios>>,
    mut report: ResMut<ScenarioReport>,
    failures: Res<TestFailures>,
    mut pending_scenario: ResMut<PendingScenario>,
    mut exit: MessageWriter<AppExit>,
) {
    let _perf = perf_debug!();
    let Some(replay) = replay.as_deref_mut() else {
        return;
    };
    if !replay.exit_requested || replay.advancing {
        return;
    }
    if !screenshots.is_empty() {
        return;
    }
    finish_or_advance(
        replay,
        pending.as_deref_mut(),
        &mut report,
        &failures,
        &mut pending_scenario,
        &mut exit,
    );
}

/// Ends a scenario run at its `--frames` budget. The budget is per scenario, so
/// the next scenario restarts it. A run without `ExitGame` still waits for
/// pending screenshots before it advances or finishes the run.
pub(super) fn scenario_frame_limit(
    frame_limit: Option<ResMut<FrameLimit>>,
    mut replay: Option<ResMut<ActionReplay>>,
    mut pending: Option<ResMut<RemainingScenarios>>,
    mut report: ResMut<ScenarioReport>,
    screenshots: Query<(), With<Screenshot>>,
    failures: Res<TestFailures>,
    mut pending_scenario: ResMut<PendingScenario>,
    mut exit: MessageWriter<AppExit>,
) {
    let _perf = perf_debug!();
    let Some(frame_limit_resource) = frame_limit else {
        return;
    };
    let Some(replay) = replay.as_deref_mut() else {
        return;
    };
    if replay.advancing || replay.exit_requested {
        return;
    }
    let mut frame_limit = frame_limit_resource;
    if !frame_limit.tick() {
        return;
    }
    // Keep the budget at its last frame while the screenshots are still being
    // captured; the tick only counts down above one.
    if !screenshots.is_empty() {
        return;
    }
    finish_or_advance(
        replay,
        pending.as_deref_mut(),
        &mut report,
        &failures,
        &mut pending_scenario,
        &mut exit,
    );
}

/// Starts the next scenario when one is queued, otherwise finishes the run.
fn finish_or_advance(
    replay: &mut ActionReplay,
    pending: Option<&mut RemainingScenarios>,
    report: &mut ScenarioReport,
    failures: &TestFailures,
    pending_scenario: &mut PendingScenario,
    exit: &mut MessageWriter<AppExit>,
) {
    replay.advancing = true;
    report.finish(failures.messages());
    let Some(next) = pending.and_then(RemainingScenarios::pop) else {
        report.print_summary();
        failures.panic_if_any();
        if replay.update_reference {
            info!("Scenario finished, test screenshots written to the reference directory");
        } else {
            info!("Scenario finished");
        }
        exit.write(AppExit::Success);
        return;
    };
    info!(
        "Scenario finished, starting the next one (id {:?})",
        next.id
    );
    let renderless = replay.renderless;
    *pending_scenario = PendingScenario(Some((next, renderless)));
}

/// Starts the scenario requested by [`finish_or_advance`] from an exclusive
/// system in `First`, after the previous frame's commands were applied. The
/// world reset despawns entities, so starting it from the command queue would
/// let commands queued later in the same frame target despawned entities.
pub(super) fn start_pending_scenario(world: &mut World) {
    let _perf = perf_debug!();
    let Some((layout, renderless)) = world.resource_mut::<PendingScenario>().0.take() else {
        return;
    };
    start_next_scenario(world, layout, renderless);
}

/// Resets the scenario-visible state and starts `layout` in the same app. Asset
/// caches and the loaded script stay in place, only the per-world state is
/// rebuilt, so the next scenario behaves like a fresh run.
fn start_next_scenario(world: &mut World, layout: ScenarioLayout, renderless: bool) {
    reset_scenario_state(world);
    let replay = prepare_replay(&layout, renderless);
    log_started_scenario(&replay, &layout);
    let failures = world.resource::<TestFailures>().count();
    world
        .resource_mut::<ScenarioReport>()
        .start(layout.id.clone(), failures);
    world.insert_resource(replay);
}

/// Resets everything a previous scenario left behind that a fresh process would
/// not have. The world teardown also restarts the script globals.
fn reset_scenario_state(world: &mut World) {
    zengin_world::reset_scenario_world(world);
    *world.resource_mut::<InputMode>() = InputMode::default();
    *world.resource_mut::<DebugNpc>() = DebugNpc::default();
    *world.resource_mut::<PendingLocations>() = PendingLocations::default();
    *world.resource_mut::<FrameTimeGather>() = FrameTimeGather::default();
    if let Some(log_buffer) = world.get_resource::<LogBuffer>() {
        log_buffer.clear();
    }
    reset_test_world(world);
    let frames = world.resource::<Options>().frames();
    if let Some(frames) = frames
        && let Some(mut frame_limit) = world.get_resource_mut::<FrameLimit>()
    {
        frame_limit.0 = frames;
    }
    // A `--main-menu` run starts in the menu; the world reset put the next
    // scenario on the loading screen instead.
    if world.resource::<Options>().main_menu() {
        world
            .resource_mut::<NextState<AppState>>()
            .set(AppState::MainMenu);
    }
}

#[cfg(test)]
mod tests {
    use super::ScenarioLayout;
    use std::path::{Path, PathBuf};

    fn layout(id: &str) -> ScenarioLayout {
        ScenarioLayout::from_id(Path::new(id), false)
    }

    #[test]
    fn nested_id_resolves_to_the_workdir_and_reference_dirs() {
        let layout = layout("tests/dialog/lares");
        assert_eq!(
            layout.scenario_file,
            PathBuf::from("misc/scenario/tests/dialog/lares.ron")
        );
        assert_eq!(layout.id, PathBuf::from("tests/dialog/lares"));
        assert_eq!(
            layout.workdir,
            PathBuf::from("misc/scenario_output/tests/dialog/lares")
        );
        assert_eq!(
            layout.reference_root,
            PathBuf::from("misc/scenario_test_references/tests/dialog/lares")
        );
    }

    #[test]
    fn ron_extension_and_root_prefix_are_optional() {
        let with_extension = layout("tests/dialog/lares.ron");
        let with_root = layout("misc/scenario/tests/dialog/lares.ron");
        assert_eq!(with_extension.scenario_file, with_root.scenario_file);
        assert_eq!(with_extension.id, with_root.id);
        assert_eq!(with_extension.workdir, with_root.workdir);
    }

    #[test]
    #[should_panic(expected = "must be a relative path")]
    fn parent_dir_is_rejected() {
        layout("../outside");
    }

    #[test]
    #[should_panic(expected = "must be a relative path")]
    fn absolute_path_is_rejected() {
        layout("/tmp/scenario");
    }
}
