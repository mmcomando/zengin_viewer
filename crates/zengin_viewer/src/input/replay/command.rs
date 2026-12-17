use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::debug::{DebugNpc, DebugNpcTrace};
use crate::input::log_capture::LogBuffer;
use input_core::{EditorAction, GameplayAction, GuiAction, SharedAction};
use zengin_protocol::{DebugCommand, SimControl};
use zengin_world::AppState;
use zengin_world::GameTime;
use zengin_world::PlayerCharacter;
use zengin_world::SavedObjectBuilder;
use zengin_world::{
    GameNpc, InstanceId, NpcSpawnNameFilter, SimConnection, SpawnFromSavedObject, SpawnPoint,
    SpawnPositionFilter, VobPrototypes, WorldSpawnMessages, add_waypoint, load_world_prototypes,
};

use daedalus_typed::{TALENT_1H, TALENT_2H};

use super::camera_curve::{self, CameraKeyframe};
use super::failures::TestFailures;
use super::frame_times::FrameTimeGather;
use super::log_check::{check_log_exists, check_log_not_exists};
use super::screenshot::apply_replay_screenshot;
use super::state::{ActionReplay, PendingLocations};
use super::world::{rotation_from_degrees, set_camera_location, teleport_player};
use crate::test_world::TestCubeSpawn;
use dev_util::perf_debug;

/// A recorded action, tagged with the input map it belongs to.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum RecordedAction {
    Gameplay(GameplayAction),
    Gui(GuiAction),
    Shared(SharedAction),
    Editor(EditorAction),
}

/// sRGB color components in the `0..=1` range, the `PlaceCube` command's
/// `color` field.
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplayColor {
    pub(crate) red: f32,
    pub(crate) green: f32,
    pub(crate) blue: f32,
}

/// One `MoveCameraOnCurve` keyframe. `frame` is an absolute offset from the
/// frame the command runs on, `frame_dt` is a delay from the previous keyframe;
/// exactly one of them is expected. `rot` is in axis labeled degrees
/// `(x = pitch, y = yaw, z = roll)`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct CameraCurveKeyframe {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) frame: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) frame_dt: Option<u64>,
    pub(crate) pos: Vec3,
    pub(crate) rot: Vec3,
}

impl CameraCurveKeyframe {
    /// Absolute offset of this keyframe. `frame` wins when both fields are set.
    pub(super) fn absolute_frame(&self, previous: u64) -> u64 {
        match (self.frame, self.frame_dt) {
            (Some(frame), _) => frame,
            (None, Some(delta)) => previous.saturating_add(delta),
            (None, None) => {
                warn!(
                    "MoveCameraOnCurve keyframe has neither frame nor frame_dt, \
                     reusing the previous frame {previous}"
                );
                previous
            }
        }
    }
}

/// One recorded replay command. Together these fully describe the triggered
/// inputs and extra commands of a run so they can be replayed frame by frame.
///
/// Every command runs [`DEFAULT_FRAME_DT`] frames after the previous one;
/// [`Self::Wait`] instead delays the commands that follow it.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) enum ReplayCommand {
    /// Delays the following commands by `frame_dt` frames without applying
    /// anything.
    Wait { frame_dt: u64 },
    /// Button was pressed; replay holds it until a matching `Release`.
    Press { action: RecordedAction },
    /// Button was released.
    Release { action: RecordedAction },
    /// Button was pressed and released again before the next frame; it
    /// reports `just_pressed` on this frame without staying held.
    PressRelease { action: RecordedAction },
    /// Dual axis value changed to `value`.
    Axis { action: RecordedAction, value: Vec2 },
    /// Teleport the player character to `translation` with `rotation` in axis
    /// labeled degrees `(x = pitch, y = yaw, z = roll)`, matching the camera
    /// info overlay.
    TeleportPlayer { translation: Vec3, rotation: Vec3 },
    /// Set the camera location to `translation` with `rotation` in axis labeled
    /// degrees `(x = pitch, y = yaw, z = roll)`, matching the camera info
    /// overlay.
    SetCameraLocation { translation: Vec3, rotation: Vec3 },
    /// Moves the camera along a curve through keyframes. Each keyframe is
    /// placed `frame` frames after the command, or `frame_dt` frames after the
    /// previous keyframe; `rot` is in axis labeled degrees
    /// `(x = pitch, y = yaw, z = roll)`. The camera holds its pose before the
    /// first keyframe; once the last one is reached the curve ends and the free
    /// camera takes over again.
    MoveCameraOnCurve(Vec<CameraCurveKeyframe>),
    /// Writes the wall-clock duration of every frame from here until the run
    /// ends to `<name>.ron` in the scenario workdir, together with the total,
    /// minimum, maximum and average FPS. `name` is relative to the workdir; a
    /// missing extension becomes `.ron`.
    GatherFrameTimes { name: String },
    /// Equips the item with the given (case-insensitive) instance symbol name
    /// on the player as a drawn weapon.
    ZenginEquipWeapon { item: String },
    /// Sets the player's 1H weapon talent skill (`1` trained, `2` master).
    ZenginSetPlayerOneHandSkill { skill: i32 },
    /// Sets the player's 2H weapon talent skill (`1` trained, `2` master).
    ZenginSetPlayerTwoHandSkill { skill: i32 },
    /// Sets the player's `C_Npc` attribute by name (`strength`, `dexterity`).
    ZenginSetPlayerAttribute { attribute: String, value: i32 },
    /// Sets the player's `C_Npc.hitchance[talent]`, the melee critical roll.
    ZenginSetPlayerFightSkill { talent: i32, value: i32 },
    /// Sets the in-game time speed multiplier, `0.0` pauses the time. Replays
    /// start with a multiplier of `0.0`.
    ZenginSetGameTimeSpeed { speed: f32 },
    /// Moves the in-game clock to the next occurrence of `hour:minute`, matching
    /// `Wld_SetTime`.
    ZenginSetGameTime { hour: i32, minute: i32 },
    /// Toggles the armor item with the given (case-insensitive) instance symbol
    /// name on the player.
    ZenginToggleArmor { item: String },
    /// Uses the item with the given (case-insensitive) instance symbol name from
    /// the player's inventory.
    ZenginUseInventoryItem { name: String },
    /// Logs the player's hitpoints, mana, strength and dexterity.
    ZenginLogPlayerStats,
    /// Save a screenshot of the primary window to `path`.
    Screenshot { path: String },
    /// Save a screenshot of the primary window to `path` and compare it with
    /// the reference screenshot at the same relative path under
    /// `misc/scenario_test_references/<scenario id>/`. With `--update-reference`
    /// the produced screenshot is copied into the reference directory instead.
    TestScreenshot { path: String },
    /// Grants the hardcoded test items to the player.
    ZenginGiveTestItems,
    /// Seeds the hardcoded test journal topics.
    ZenginGiveTestJournal,
    /// Switches to the main menu.
    OpenMainMenu,
    /// Spawns the player character at `translation` with `rotation` in axis
    /// labeled degrees `(x = pitch, y = yaw, z = roll)`, matching the camera
    /// info overlay.
    ZenginSpawnPlayerCharacter { translation: Vec3, rotation: Vec3 },
    /// Spawns the zengin world `world` (path relative to the worlds directory
    /// without the `.ZEN` extension). Replays load no world unless they
    /// request it with this command.
    ZenginSpawnWorld { world: String },
    /// Loads the spawn prototypes of `world` without spawning its entities.
    /// Scenarios then spawn its vobs by name, id or visual model with
    /// [`Self::ZenginSpawnVob`]. Run after [`Self::ZenginScriptStartup`].
    ZenginLoadWorldPrototypes { world: String },
    /// Spawns the vob `name` (case-insensitive), `vob_id` or `visual` (model
    /// name, for unnamed vobs) of the prototypes loaded by
    /// [`Self::ZenginLoadWorldPrototypes`] at `translation` with `rotation` in
    /// axis labeled degrees `(x = pitch, y = yaw, z = roll)`.
    ZenginSpawnVob {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vob_id: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visual: Option<String>,
        translation: Vec3,
        rotation: Vec3,
    },
    /// Spawns the particle effect `effect` at `translation` with `rotation` in
    /// axis labeled degrees `(x = pitch, y = yaw, z = roll)`.
    ZenginSpawnParticleEffect {
        effect: String,
        translation: Vec3,
        rotation: Vec3,
    },
    /// Spawns one decal quad of `texture` (a zengin texture name). `alpha_func`
    /// selects the Gothic blend function (`blend`, `add`, `multiply`, ...).
    ZenginSpawnDecal {
        texture: String,
        translation: Vec3,
        rotation: Vec3,
        dimension: Vec2,
        alpha_func: String,
    },
    /// Runs the world script entry points of `world` without loading its
    /// zengin world. Replay runs skip the default world spawn, so a test world
    /// scenario needs this to get the game state a new game sets up (e.g. the
    /// `KAPITEL` chapter used by dialog conditions). `world` uses the same
    /// format as [`Self::ZenginSpawnWorld`].
    ///
    /// `clean_world` also runs the `startup_*` entry points, which assume an
    /// empty world and insert its npcs/items. Only set it when the scenario
    /// loads the matching zengin world too.
    ZenginScriptStartup {
        world: String,
        #[serde(default)]
        clean_world: bool,
    },
    /// Adds name filters for npc spawning. An npc is spawned when its script
    /// symbol name or display name contains any of `filters`
    /// (case-insensitive). Repeated commands extend the same list.
    ZenginFilterNpcWithName { filters: Vec<String> },
    /// Restricts spawning to the union of the given circles: an entity is
    /// spawned only when its position is within `radius` world units of a
    /// point. Repeated commands extend the same list. The world mesh,
    /// waypoint navigation nodes and the player are not filtered.
    ZenginFilterSpawnWithPosition { points: Vec<SpawnPoint> },
    /// Adds the npc traced by the debug npc trace, matched as a
    /// case-insensitive substring of its script symbol name. Repeated commands
    /// extend the trace; `clear` drops the npcs traced before. `log_position`
    /// enables the periodic state/position log, which is off by default to keep
    /// scenario logs quiet.
    ZenginSetDebugNpc {
        name: String,
        #[serde(default)]
        clear: bool,
        #[serde(default)]
        log_position: bool,
    },
    /// Kills the npc instance `name` through `Npc_ChangeAttribute`, exercising
    /// the script driven death flow.
    ZenginKillNpc { name: String },
    /// Deal a melee hit to the npc instance `name` through the combat damage
    /// flow.
    ZenginDamageNpc { name: String },
    /// Spawns the npc instance `name` (case-insensitive script symbol name) at
    /// `translation` with `rotation` in axis labeled degrees
    /// `(x = pitch, y = yaw, z = roll)`, matching the camera info overlay.
    ZenginSpawnNpc {
        name: String,
        translation: Vec3,
        rotation: Vec3,
    },
    /// Adds a waypoint node `name` at `translation` to the navigation graph, so
    /// scenarios without a world way net (test worlds) can walk npcs. When
    /// `connect_to` names an existing waypoint, the two nodes are joined by an
    /// edge; isolated nodes cannot be reached by path finding.
    ZenginAddWaypoint {
        name: String,
        translation: Vec3,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connect_to: Option<String>,
    },
    /// Makes the npc instance `name` (case-insensitive script symbol name) walk
    /// to the waypoint `waypoint` (case-insensitive) by queueing a `GoToWaypoint`
    /// action, bypassing the daily routine. The waypoint must exist in the way
    /// net or have been added with [`Self::ZenginAddWaypoint`].
    ZenginNpcGotoWaypoint { name: String, waypoint: String },
    /// Makes the npc instance `name` (case-insensitive script symbol name) use
    /// the nearest free mob of the `AI_UseMob` scheme `scheme`, bypassing the
    /// daily routine. `state <= 0` releases the current mob instead.
    ZenginNpcUseMob {
        name: String,
        scheme: String,
        state: i32,
    },
    /// Spawns a static, colliding cube at `translation` with `size` in world
    /// units and `rotation` in axis labeled degrees. Adds geometry the test
    /// worlds do not provide, e.g. a wall between two actors.
    PlaceCube {
        translation: Vec3,
        rotation: Vec3,
        size: Vec3,
        color: ReplayColor,
    },
    /// Spawns the test world `name` defined in code, with its own camera.
    /// Does not load a zengin world archive.
    TestWorld { name: String },
    /// Includes the commands of another scenario at this point. `path` is
    /// absolute in the scenario namespace, so `/test_room` names
    /// `<scenario root>/test_room.ron`; it cannot point outside the root.
    IncludeScenario { path: String },
    /// Exits the application.
    ExitGame,
    /// Panics when no captured log line matches the regex.
    TestLogExists { regex: String },
    /// Panics when a captured log line matches the regex, the negative of
    /// [`Self::TestLogExists`]. Usually paired with [`Self::TestClearLogBuffer`]
    /// so it only checks the events of the observed time window.
    TestLogNotExists { regex: String },
    /// Checks the position of the single npc selected with
    /// [`Self::ZenginSetDebugNpc`]. `error` is the maximum allowed distance
    /// from `expected`.
    TestNPCPosition { expected: Vec3, error: f32 },
    /// Clears the captured log lines.
    TestClearLogBuffer,
}

/// Frames a command runs after the previous one unless it is a
/// [`ReplayCommand::Wait`].
pub(crate) const DEFAULT_FRAME_DT: u64 = 5;

/// Player instance of the spawned player, warning when there is none.
fn player_instance(player_npc: &Query<&GameNpc, With<PlayerCharacter>>) -> Option<InstanceId> {
    let Ok(player_npc) = player_npc.single() else {
        warn!("Replay command: player npc is not spawned");
        return None;
    };
    Some(player_npc.instance_id())
}

/// Queues one control command, warning when the sim side is gone.
fn send_control(connection: &SimConnection, control: SimControl) {
    if connection.send_control(control).is_err() {
        warn!("Replay command: the sim control stream is closed");
    }
}

/// Queues one debug-only command.
fn debug_command(connection: &SimConnection, command: DebugCommand) {
    send_control(connection, SimControl::Debug(command));
}

/// Records a failure unless the single debug-selected npc is within `error` of
/// `expected`.
fn check_npc_position(
    debugged_npcs: &Query<(Entity, &GlobalTransform), With<DebugNpcTrace>>,
    expected: Vec3,
    error: f32,
    failures: &mut TestFailures,
) {
    let mut npcs = debugged_npcs.iter();
    let Some((entity, transform)) = npcs.next() else {
        failures
            .push("TestNPCPosition found no npc: select one with ZenginSetDebugNpc".to_string());
        return;
    };
    if let Some((other, _)) = npcs.next() {
        failures.push(format!(
            "TestNPCPosition requires one debug-selected npc, found entity({entity}) and entity({other})"
        ));
        return;
    }
    let actual = transform.translation();
    let distance = actual.distance(expected);
    if distance > error {
        failures.push(format!(
            "TestNPCPosition entity({entity}) at ({:.3}, {:.3}, {:.3}) is {distance:.3} from expected ({:.3}, {:.3}, {:.3}), allowed error {error:.3}",
            actual.x, actual.y, actual.z, expected.x, expected.y, expected.z
        ));
        return;
    }
    info!(
        "TestNPCPosition matched entity({entity}) at ({:.3}, {:.3}, {:.3}) within {error:.3} of expected ({:.3}, {:.3}, {:.3})",
        actual.x, actual.y, actual.z, expected.x, expected.y, expected.z
    );
}

/// Applies buffered replay location commands after the camera toggle, so a
/// camera switch sync point overrides the toggle's placement at the drifted
/// free camera.
pub(super) fn apply_replay_locations(
    mut pending: ResMut<PendingLocations>,
    mut player: Query<&mut Transform, (With<PlayerCharacter>, Without<Camera3d>)>,
    mut camera: Query<&mut Transform, (With<Camera3d>, Without<PlayerCharacter>)>,
) {
    let _perf = perf_debug!();
    for (translation, rotation) in pending.player.drain(..) {
        teleport_player(&mut player, translation, rotation);
    }
    for (translation, rotation) in pending.camera.drain(..) {
        set_camera_location(&mut camera, translation, rotation);
    }
}

/// Applies one replayed command. Returns `true` when the replay must abort
/// (an invalid screenshot path disables the replay entirely).
#[allow(clippy::cognitive_complexity)]
pub(super) fn apply_replay_command(
    replay: &mut ActionReplay,
    command: &ReplayCommand,
    connection: &SimConnection,
    player_npc: &Query<&GameNpc, With<PlayerCharacter>>,
    game_time: &mut GameTime,
    pending: &mut PendingLocations,
    commands: &mut Commands,
    next_state: &mut NextState<AppState>,
    npc_filter: &mut NpcSpawnNameFilter,
    spawn_filter: &mut SpawnPositionFilter,
    log_buffer: Option<&LogBuffer>,
    failures: &mut TestFailures,
    debugged_npcs: &Query<(Entity, &GlobalTransform), With<DebugNpcTrace>>,
) -> bool {
    match command {
        // The scheduler already resolved the delay; there is nothing to apply.
        ReplayCommand::Wait { .. } => {}
        ReplayCommand::Press { action } => {
            replay.started_buttons.insert(*action);
            replay.held_buttons.insert(*action);
        }
        ReplayCommand::PressRelease { action } => {
            replay.started_buttons.insert(*action);
            replay.held_buttons.insert(*action);
            replay.released_buttons.insert(*action);
        }
        ReplayCommand::Release { action } => {
            replay.held_buttons.remove(action);
        }
        ReplayCommand::Axis { action, value } => {
            if *value == Vec2::ZERO {
                replay.held_axes.remove(action);
            } else {
                replay.held_axes.insert(*action, *value);
            }
        }
        ReplayCommand::TeleportPlayer {
            translation,
            rotation,
        } => {
            pending.player.push((*translation, *rotation));
        }
        ReplayCommand::SetCameraLocation {
            translation,
            rotation,
        } => {
            pending.camera.push((*translation, *rotation));
        }
        ReplayCommand::MoveCameraOnCurve(keyframes) => {
            let mut previous = 0;
            let keyframes: Vec<CameraKeyframe> = keyframes
                .iter()
                .map(|keyframe| {
                    let frame = keyframe.absolute_frame(previous);
                    previous = frame;
                    CameraKeyframe {
                        frame,
                        translation: keyframe.pos,
                        rotation: rotation_from_degrees(keyframe.rot),
                    }
                })
                .collect();
            info!(
                "Replay moving the camera along a curve of {} keyframe(s) from frame {}",
                keyframes.len(),
                replay.frame
            );
            camera_curve::apply_camera_curve(replay.frame, keyframes, commands);
        }
        ReplayCommand::GatherFrameTimes { name } => {
            let workdir = replay.workdir.clone();
            let name = name.clone();
            commands.queue(move |world: &mut World| {
                world
                    .resource_mut::<FrameTimeGather>()
                    .start(&workdir, &name);
            });
        }
        ReplayCommand::ZenginSpawnParticleEffect {
            effect,
            translation,
            rotation,
        } => {
            let effect = effect.clone();
            let transform = Transform::from_translation(*translation)
                .with_rotation(rotation_from_degrees(*rotation));
            commands.queue(move |world: &mut World| {
                zengin_world::spawn_particle_effect(world, &effect, transform);
            });
        }
        ReplayCommand::ZenginSpawnDecal {
            texture,
            translation,
            rotation,
            dimension,
            alpha_func,
        } => {
            let texture = texture.clone();
            let alpha_func = alpha_func.clone();
            let at = *translation;
            let size = *dimension;
            let rotation = rotation_from_degrees(*rotation);
            commands.queue(move |world: &mut World| {
                zengin_world::spawn_debug_decal(world, texture, at, rotation, size, &alpha_func);
            });
        }
        ReplayCommand::ZenginSetGameTimeSpeed { speed } => {
            game_time.speed = *speed;
            info!("Replay set the in-game time speed multiplier to {speed}");
        }
        ReplayCommand::ZenginSetGameTime { hour, minute } => {
            let (hour, minute) = (*hour, *minute);
            send_control(connection, SimControl::SetGameTime { hour, minute });
            info!("Replay set the in-game time to {hour:02}:{minute:02}");
        }
        ReplayCommand::ZenginEquipWeapon { item } => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::EquipWeapon {
                    npc: player_id,
                    item: item.clone(),
                },
            );
        }
        ReplayCommand::ZenginSetPlayerOneHandSkill { skill } => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::SetTalentSkill {
                    npc: player_id,
                    talent: TALENT_1H as i32,
                    skill: *skill,
                },
            );
            info!("Replay set the player 1H talent skill to {skill}");
        }
        ReplayCommand::ZenginSetPlayerTwoHandSkill { skill } => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::SetTalentSkill {
                    npc: player_id,
                    talent: TALENT_2H as i32,
                    skill: *skill,
                },
            );
            info!("Replay set the player 2H talent skill to {skill}");
        }
        ReplayCommand::ZenginSetPlayerAttribute { attribute, value } => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::SetAttribute {
                    npc: player_id,
                    attribute: attribute.clone(),
                    value: *value,
                },
            );
        }
        ReplayCommand::ZenginSetPlayerFightSkill { talent, value } => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::SetFightSkill {
                    npc: player_id,
                    talent: *talent,
                    value: *value,
                },
            );
        }
        ReplayCommand::ZenginToggleArmor { item } => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::ToggleArmor {
                    npc: player_id,
                    item: item.clone(),
                },
            );
        }
        ReplayCommand::Screenshot { path } => {
            return apply_replay_screenshot(replay, path, commands, false);
        }
        ReplayCommand::TestScreenshot { path } => {
            return apply_replay_screenshot(replay, path, commands, true);
        }
        ReplayCommand::ZenginUseInventoryItem { name } => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::UseItem {
                    npc: player_id,
                    item: name.clone(),
                },
            );
        }
        ReplayCommand::ZenginLogPlayerStats => {
            debug_command(connection, DebugCommand::LogPlayerStats);
        }
        ReplayCommand::ZenginGiveTestItems => {
            let Some(player_id) = player_instance(player_npc) else {
                return false;
            };
            debug_command(
                connection,
                DebugCommand::GrantTestItems { player: player_id },
            );
            info!("Replay requested the test items for player({player_id})");
        }
        ReplayCommand::ZenginGiveTestJournal => {
            debug_command(connection, DebugCommand::SeedTestJournal);
            info!("Replay requested the test journal seed");
        }
        ReplayCommand::OpenMainMenu => {
            info!("Replay opened the main menu");
            next_state.set(AppState::MainMenu);
        }
        ReplayCommand::ZenginSpawnPlayerCharacter {
            translation,
            rotation,
        } => {
            let transform = Transform::from_translation(*translation)
                .with_rotation(rotation_from_degrees(*rotation));
            info!("Replay requested the player character spawn at {translation}");
            commands.queue(move |world: &mut World| {
                zengin_world::request_player_spawn(world, transform);
            });
        }
        ReplayCommand::ZenginSpawnWorld { world } => {
            info!("Replay requested the zengin world spawn of {world}");
            let world_name = world.clone();
            commands.queue(move |world: &mut World| {
                zengin_world::request_world_spawn(world, &world_name);
            });
        }
        ReplayCommand::ZenginLoadWorldPrototypes { world } => {
            info!("Replay requested the world prototypes of {world}");
            let world_name = world.clone();
            commands.queue(move |world: &mut World| {
                load_world_prototypes(world, &world_name);
            });
        }
        ReplayCommand::ZenginSpawnVob {
            name,
            vob_id,
            visual,
            translation,
            rotation,
        } => {
            let transform = Transform::from_translation(*translation)
                .with_rotation(rotation_from_degrees(*rotation));
            let name = name.clone();
            let visual = visual.clone();
            let requested_id = *vob_id;
            info!(
                "Replay requested vob spawn {name:?}/{requested_id:?}/{visual:?} at {translation:?}"
            );
            commands.queue(move |world: &mut World| {
                let Some(prototypes) = world.get_resource::<VobPrototypes>() else {
                    warn!("ZenginSpawnVob: world prototypes are not registered");
                    return;
                };
                let id = match (requested_id, name.as_deref(), visual.as_deref()) {
                    (Some(id), _, _) => id,
                    (None, Some(name), _) => {
                        let Some(id) = prototypes.id_by_name(name) else {
                            warn!("ZenginSpawnVob: no vob named {name:?}");
                            return;
                        };
                        id
                    }
                    (None, None, Some(visual)) => {
                        let Some(id) = prototypes.id_by_visual(visual) else {
                            warn!("ZenginSpawnVob: no vob with visual {visual:?}");
                            return;
                        };
                        id
                    }
                    (None, None, None) => {
                        warn!("ZenginSpawnVob: name, vob_id or visual is required");
                        return;
                    }
                };
                if prototypes.get(id).is_none() {
                    warn!("ZenginSpawnVob: no vob prototype with id {id}");
                    return;
                }
                let Some(spawns) = world.get_resource::<WorldSpawnMessages>() else {
                    warn!("ZenginSpawnVob: world spawn messages are not registered");
                    return;
                };
                spawns.objects.send(SpawnFromSavedObject {
                    object: SavedObjectBuilder::new(transform).mob_base(id).build(),
                    residency: None,
                });
            });
        }
        ReplayCommand::ZenginScriptStartup { world, clean_world } => {
            info!("Replay running the script entry points of {world}");
            debug_command(
                connection,
                DebugCommand::RunWorldScripts {
                    world: world.clone(),
                    clean_world: *clean_world,
                },
            );
        }
        // Includes are expanded while loading the scenario, before scheduling.
        ReplayCommand::IncludeScenario { path } => {
            warn!("IncludeScenario({path:?}) reached the replay unexpanded");
        }
        ReplayCommand::PlaceCube {
            translation,
            rotation,
            size,
            color,
        } => {
            info!("Replay placing cube at {translation:?} size {size:?}");
            let cube = TestCubeSpawn {
                center: *translation,
                size: *size,
                rotation: rotation_from_degrees(*rotation),
                color: Color::srgb(color.red, color.green, color.blue),
            };
            commands.queue(move |world: &mut World| {
                crate::test_world::request_test_cube_spawn(world, cube);
            });
        }
        ReplayCommand::TestWorld { name } => {
            info!("Replay requested the test world {name}");
            let name = name.clone();
            commands.queue(move |world: &mut World| {
                crate::test_world::request_test_world_spawn(world, &name);
            });
        }
        ReplayCommand::ZenginFilterNpcWithName { filters } => {
            npc_filter.add(filters);
            info!("Replay npc spawn name filters: {filters:?}");
        }
        ReplayCommand::ZenginFilterSpawnWithPosition { points } => {
            spawn_filter.add(points);
            info!("Replay spawn position filters: {points:?}");
        }
        ReplayCommand::ZenginKillNpc { name } => {
            send_control(connection, SimControl::KillNpc { name: name.clone() });
        }
        ReplayCommand::ZenginDamageNpc { name } => {
            debug_command(connection, DebugCommand::DamageNpc { name: name.clone() });
        }
        ReplayCommand::ZenginSetDebugNpc {
            name,
            clear,
            log_position,
        } => {
            info!("Replay debug npc filter: {name:?} clear({clear}) log_position({log_position})");
            let name = name.clone();
            let clear_flag = *clear;
            let log_position_flag = *log_position;
            commands.queue(move |world: &mut World| {
                let mut debug_npc = world.resource_mut::<DebugNpc>();
                debug_npc.add(&name, clear_flag);
                debug_npc.set_log_position(log_position_flag);
            });
        }
        ReplayCommand::ZenginSpawnNpc {
            name,
            translation,
            rotation,
        } => {
            info!("Replay spawning npc {name:?} at {translation:?}");
            send_control(
                connection,
                SimControl::SpawnNpc {
                    name: name.clone(),
                    position: Some(*translation),
                    rotation: Some(rotation_from_degrees(*rotation)),
                },
            );
        }
        ReplayCommand::ZenginNpcGotoWaypoint { name, waypoint } => {
            info!("Replay npc {name:?} goes to waypoint {waypoint:?}");
            debug_command(
                connection,
                DebugCommand::NpcGotoWaypoint {
                    name: name.clone(),
                    waypoint: waypoint.clone(),
                },
            );
        }
        ReplayCommand::ZenginAddWaypoint {
            name,
            translation,
            connect_to,
        } => {
            info!("Replay adding waypoint {name:?} at {translation:?} connected to {connect_to:?}");
            let name = name.clone();
            let connect_to = connect_to.clone();
            let translation_value = *translation;
            commands.queue(move |world: &mut World| {
                add_waypoint(world, &name, translation_value, connect_to.as_deref());
            });
        }
        ReplayCommand::ZenginNpcUseMob {
            name,
            scheme,
            state,
        } => {
            info!("Replay npc {name:?} uses mob scheme {scheme:?} state {state}");
            debug_command(
                connection,
                DebugCommand::NpcUseMob {
                    name: name.clone(),
                    scheme: scheme.clone(),
                    state: *state,
                },
            );
        }
        ReplayCommand::TestNPCPosition { expected, error } => {
            check_npc_position(debugged_npcs, *expected, *error, failures);
        }
        ReplayCommand::TestClearLogBuffer => {
            let Some(log_buffer) = log_buffer else {
                warn!("TestClearLogBuffer replay command ignored: log capture is not enabled");
                return false;
            };
            log_buffer.clear();
            info!("Replay cleared the captured log buffer");
        }
        ReplayCommand::TestLogExists { regex } => {
            let Some(log_buffer) = log_buffer else {
                warn!("TestLogExists replay command ignored: log capture is not enabled");
                return false;
            };
            check_log_exists(log_buffer, regex, failures);
        }
        ReplayCommand::TestLogNotExists { regex } => {
            let Some(log_buffer) = log_buffer else {
                warn!("TestLogNotExists replay command ignored: log capture is not enabled");
                return false;
            };
            check_log_not_exists(log_buffer, regex, failures);
        }
        ReplayCommand::ExitGame => {
            info!("Replay requested the game exit after the screenshots are captured");
            replay.exit_requested = true;
        }
    }
    false
}
