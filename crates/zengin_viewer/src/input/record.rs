//! Recording of triggered actions into a RON file, enabled by `--save-actions`.
//!
//! The recording is a frame-indexed command stream (`ReplayCommand`) that can
//! be replayed later with `--scenario` (see `input/replay.rs`).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use bevy::prelude::*;
use leafwing_input_manager::prelude::{ActionState, Actionlike, InputControlKind};
use ron::Options as RonOptions;
use ron::extensions::Extensions;
use ron::ser::PrettyConfig;

use super::replay::{DEFAULT_FRAME_DT, RecordedAction, ReplayCommand};
use dev_util::perf_debug;
use input_core::{
    CameraSwitchedToThirdPerson, EditorAction, EditorInputMarker, GameplayAction,
    GameplayInputMarker, GuiAction, GuiInputMarker, Options, SharedAction, SharedInputMarker,
};
use zengin_world::START_WORLD;

/// Records every triggered action together with its frame number.
pub struct ActionRecordingPlugin;

impl Plugin for ActionRecordingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, open_recording_file);
        app.add_systems(Update, record_triggered_actions);
    }
}

/// Recorded commands plus the frame the next appended command will run at.
struct RecordedCommands {
    commands: Vec<ReplayCommand>,
    next_frame: u64,
}

impl Default for RecordedCommands {
    fn default() -> Self {
        Self {
            commands: Vec::new(),
            next_frame: DEFAULT_FRAME_DT,
        }
    }
}

impl RecordedCommands {
    /// Appends `command` so that it runs on `frame`, inserting a [`ReplayCommand::Wait`]
    /// when the default gap to the previous command is too short. Commands that
    /// share a frame are spread `DEFAULT_FRAME_DT` apart instead.
    fn push(&mut self, frame: u64, command: ReplayCommand) {
        let target = frame.max(self.next_frame);
        let wait = target - self.next_frame;
        if wait > 0 {
            self.commands.push(ReplayCommand::Wait { frame_dt: wait });
        }
        self.commands.push(command);
        self.next_frame = target + DEFAULT_FRAME_DT;
    }
}

/// In-memory recording, rewritten to the target file whenever new commands
/// appear.
#[derive(Resource)]
struct ActionRecording {
    path: PathBuf,
    frame: u64,
    commands: RecordedCommands,
    /// Buttons currently recorded as pressed, to detect releases even when
    /// the action gets disabled before it is released.
    held_gameplay: HashSet<GameplayAction>,
    held_gui: HashSet<GuiAction>,
    held_shared: HashSet<SharedAction>,
    held_editor: HashSet<EditorAction>,
    /// Last recorded dual axis values, to detect changes.
    last_axis: HashMap<RecordedAction, Vec2>,
}

/// Removes any previous recording file.
fn open_recording_file(options: Res<Options>, mut commands: Commands) {
    let _perf = perf_debug!();
    let Some(path) = options.save_actions() else {
        return;
    };
    if let Some(parent) = path.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        warn!("Failed to create action recording dir {parent:?}: {error}");
    }
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        warn!("Failed to remove old action recording {path:?}: {error}");
    }
    commands.insert_resource(ActionRecording {
        path: path.clone(),
        frame: 0,
        // Recorded scenarios need an explicit world spawn to replay in a world.
        commands: {
            let mut commands = RecordedCommands::default();
            commands.push(
                0,
                ReplayCommand::ZenginSpawnWorld {
                    world: START_WORLD.to_string(),
                },
            );
            commands
        },
        held_gameplay: HashSet::new(),
        held_gui: HashSet::new(),
        held_shared: HashSet::new(),
        held_editor: HashSet::new(),
        last_axis: HashMap::new(),
    });
}

/// Collects input events of the current frame and saves the recording file.
fn record_triggered_actions(
    mut recording: Option<ResMut<ActionRecording>>,
    gameplay: Option<Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>>,
    gui: Option<Single<&ActionState<GuiAction>, With<GuiInputMarker>>>,
    shared: Option<Single<&ActionState<SharedAction>, With<SharedInputMarker>>>,
    editor: Option<Single<&ActionState<EditorAction>, With<EditorInputMarker>>>,
    mut camera_switches: MessageReader<CameraSwitchedToThirdPerson>,
) {
    let _perf = perf_debug!();
    let Some(recording) = recording.as_deref_mut() else {
        return;
    };
    recording.frame += 1;
    let frame = recording.frame;

    let before = recording.commands.commands.len();

    let gameplay = gameplay.map(|state| state.into_inner());
    let gui = gui.map(|state| state.into_inner());
    let shared = shared.map(|state| state.into_inner());
    let editor = editor.map(|state| state.into_inner());

    // Commands are collected in a local vector to avoid double borrows of the
    // resource through the separate held-state fields.
    let mut commands = std::mem::take(&mut recording.commands);

    record_buttons(
        gameplay,
        RecordedAction::Gameplay,
        frame,
        &mut commands,
        &mut recording.held_gameplay,
    );
    record_buttons(
        gui,
        RecordedAction::Gui,
        frame,
        &mut commands,
        &mut recording.held_gui,
    );
    record_buttons(
        shared,
        RecordedAction::Shared,
        frame,
        &mut commands,
        &mut recording.held_shared,
    );
    record_buttons(
        editor,
        RecordedAction::Editor,
        frame,
        &mut commands,
        &mut recording.held_editor,
    );

    // The action enums are iterable, so all dual axis actions of every map
    // are recorded; new axis actions are picked up automatically.
    record_map_axes(
        gameplay,
        RecordedAction::Gameplay,
        frame,
        &mut commands,
        &mut recording.last_axis,
    );
    record_map_axes(
        gui,
        RecordedAction::Gui,
        frame,
        &mut commands,
        &mut recording.last_axis,
    );
    record_map_axes(
        shared,
        RecordedAction::Shared,
        frame,
        &mut commands,
        &mut recording.last_axis,
    );
    record_map_axes(
        editor,
        RecordedAction::Editor,
        frame,
        &mut commands,
        &mut recording.last_axis,
    );

    // Extra commands of this frame, written from `PreUpdate` systems.
    for switch in camera_switches.read() {
        let (translation, player_rotation, camera_rotation) = switch_sync_transforms(&switch.0);
        commands.push(
            frame,
            ReplayCommand::TeleportPlayer {
                translation,
                rotation: player_rotation,
            },
        );
        commands.push(
            frame,
            ReplayCommand::SetCameraLocation {
                translation,
                rotation: camera_rotation,
            },
        );
    }

    recording.commands = commands;
    if recording.commands.commands.len() != before {
        save_recording(recording);
    }
}

/// Records button presses and releases of one input map.
///
/// Presses come from the action state; releases are detected by watching
/// `pressed()`, which also works when the action is disabled mid-hold (the
/// action state reports it as not pressed without emitting a release event).
fn record_buttons<A: Actionlike + Copy>(
    state: Option<&ActionState<A>>,
    to_recorded: impl Fn(A) -> RecordedAction,
    frame: u64,
    commands: &mut RecordedCommands,
    held: &mut HashSet<A>,
) {
    let Some(state) = state else {
        return;
    };
    for action in state.get_just_pressed() {
        if !held.insert(action) {
            continue;
        }
        if state.pressed(&action) {
            commands.push(
                frame,
                ReplayCommand::Press {
                    action: to_recorded(action),
                },
            );
            continue;
        }
        // Released again before the next frame, a separate `Release` would
        // cancel the press before the replay ever applies it.
        held.remove(&action);
        commands.push(
            frame,
            ReplayCommand::PressRelease {
                action: to_recorded(action),
            },
        );
    }
    held.retain(|action| {
        if state.pressed(action) {
            return true;
        }
        commands.push(
            frame,
            ReplayCommand::Release {
                action: to_recorded(*action),
            },
        );
        false
    });
}

/// Records dual axis value changes of one input map.
///
/// Iterates over all variants of the action enum, so newly added axis actions
/// are recorded without changes here; the control kind decides what is
/// recorded.
fn record_map_axes<A: Actionlike + Copy + strum::IntoEnumIterator>(
    state: Option<&ActionState<A>>,
    to_recorded: impl Fn(A) -> RecordedAction,
    frame: u64,
    commands: &mut RecordedCommands,
    last_axis: &mut HashMap<RecordedAction, Vec2>,
) {
    let Some(state) = state else {
        return;
    };
    for action in A::iter() {
        if action.input_control_kind() != InputControlKind::DualAxis {
            continue;
        }
        record_axis(
            to_recorded(action),
            state.axis_pair(&action),
            frame,
            commands,
            last_axis,
        );
    }
}

/// Records a dual axis value change, including the return to zero.
fn record_axis(
    action: RecordedAction,
    value: Vec2,
    frame: u64,
    commands: &mut RecordedCommands,
    last_axis: &mut HashMap<RecordedAction, Vec2>,
) {
    let unchanged = last_axis
        .get(&action)
        .is_some_and(|last| last.distance(value) < 0.001);
    if unchanged {
        return;
    }
    last_axis.insert(action, value);
    commands.push(frame, ReplayCommand::Axis { action, value });
}

/// Player teleport and camera location of a camera switch. The player is
/// placed at the camera position facing its horizontal look direction, the
/// camera keeps its full rotation. Rotations are axis labeled degrees
/// `(x = pitch, y = yaw, z = roll)`.
/// Returns `(translation, player_rotation, camera_rotation)`.
pub(crate) fn switch_sync_transforms(camera: &GlobalTransform) -> (Vec3, Vec3, Vec3) {
    let translation = camera.translation();
    let (yaw, pitch, roll) = camera.rotation().to_euler(EulerRot::YXZ);
    let camera_rotation = Vec3::new(pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees());
    let forward = camera.forward();
    let dir = Vec3::new(forward.x, 0.0, forward.z);
    if dir.length_squared() <= f32::EPSILON {
        warn!(
            "Camera switch looks straight up or down ({camera_rotation:?}), \
             recording the player facing north"
        );
        return (translation, Vec3::ZERO, camera_rotation);
    }
    let dir = dir.normalize();
    let player_rotation = Vec3::new(0.0, dir.x.atan2(dir.z).to_degrees(), 0.0);
    (translation, player_rotation, camera_rotation)
}

/// Rewrites the whole recording file with the current command list.
fn save_recording(recording: &ActionRecording) {
    let mut pretty_config = PrettyConfig::default();
    pretty_config.depth_limit = 1;
    let contents = match RonOptions::default()
        .with_default_extension(Extensions::IMPLICIT_SOME)
        .to_string_pretty(&recording.commands.commands, pretty_config)
    {
        Ok(contents) => contents,
        Err(error) => {
            warn!("Failed to serialize action recording: {error}");
            return;
        }
    };
    let result = File::create(&recording.path).and_then(|mut file| {
        writeln!(
            file,
            "// Recorded replay commands, replayable with --scenario <id>"
        )?;
        writeln!(file, "{contents}")
    });
    if let Err(error) = result {
        warn!(
            "Failed to write action recording file {:?}: {error}",
            recording.path
        );
    }
}
