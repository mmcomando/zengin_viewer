use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::debug::DebugNpc;
use crate::input::log_capture::LogBuffer;
use input_core::{EditorAction, GameplayAction, GuiAction, SharedAction};
use zengin_lib::AppState;
use zengin_lib::GameLog;
use zengin_lib::GameTime;
use zengin_lib::PlayerCharacter;
use zengin_lib::SavedObjectBuilder;
use zengin_lib::{
    GameNpc, NpcSpawnNameFilter, ScriptMessages, ScriptResource, SetGameTime, SpawnFromSavedObject,
    SpawnPoint, SpawnPositionFilter, StringCanon, UseMobChange, VobPrototypes, WorldSpawnMessages,
    add_waypoint, enqueue_npc_goto, grant_test_items, load_world_prototypes, seed_test_journal,
};

use daedalus_typed::{TALENT_1H, TALENT_2H};

use super::camera_curve::{self, CameraKeyframe};
use super::failures::TestFailures;
use super::frame_times::FrameTimeGather;
use super::log_check::{check_log_exists, check_log_not_exists};
use super::screenshot::apply_replay_screenshot;
use super::state::{ActionReplay, PendingLocations};
use super::world::{
    equip_player_weapon, kill_npc, rotation_from_degrees, set_camera_location,
    set_player_attribute, set_player_fight_skill, teleport_player, toggle_player_armor,
};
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
    /// extend the trace; `clear` drops the npcs traced before.
    ZenginSetDebugNpc {
        name: String,
        #[serde(default)]
        clear: bool,
    },
    /// Kills the npc instance `name` through `Npc_ChangeAttribute`, exercising
    /// the script driven death flow.
    ZenginKillNpc { name: String },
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
    /// Clears the captured log lines.
    TestClearLogBuffer,
}

/// Frames a command runs after the previous one unless it is a
/// [`ReplayCommand::Wait`].
pub(crate) const DEFAULT_FRAME_DT: u64 = 5;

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
    gothic_script: Option<&ScriptResource>,
    player_npc: &Query<&GameNpc, With<PlayerCharacter>>,
    game_time: &mut GameTime,
    pending: &mut PendingLocations,
    commands: &mut Commands,
    game_log: &mut GameLog,
    next_state: &mut NextState<AppState>,
    npc_filter: &mut NpcSpawnNameFilter,
    spawn_filter: &mut SpawnPositionFilter,
    log_buffer: Option<&LogBuffer>,
    failures: &mut TestFailures,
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
        ReplayCommand::ZenginSetGameTimeSpeed { speed } => {
            game_time.speed = *speed;
            info!("Replay set the in-game time speed multiplier to {speed}");
        }
        ReplayCommand::ZenginSetGameTime { hour, minute } => {
            let (hour, minute) = (*hour, *minute);
            commands.queue(move |world: &mut World| {
                let Some(mut times) = world.get_resource_mut::<Messages<SetGameTime>>() else {
                    warn!(
                        "ZenginSetGameTime replay command: game time messages are not registered"
                    );
                    return;
                };
                times.write(SetGameTime { hour, minute });
            });
            info!("Replay set the in-game time to {hour:02}:{minute:02}");
        }
        ReplayCommand::ZenginEquipWeapon { item } => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginEquipWeapon replay command: game script is not loaded");
                return false;
            };
            equip_player_weapon(gothic_script, player_npc, item);
        }
        ReplayCommand::ZenginSetPlayerOneHandSkill { skill } => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginSetPlayerOneHandSkill replay command: game script is not loaded");
                return false;
            };
            let Ok(player_npc) = player_npc.single() else {
                warn!("ZenginSetPlayerOneHandSkill replay command: player npc is not spawned");
                return false;
            };
            let player_id = player_npc.instance_id();
            gothic_script
                .lock_script()
                .npc_state_mut(player_id)
                .talents
                .set_skill(TALENT_1H as i32, *skill);
            info!("Replay set the player 1H talent skill to {skill}");
        }
        ReplayCommand::ZenginSetPlayerTwoHandSkill { skill } => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginSetPlayerTwoHandSkill replay command: game script is not loaded");
                return false;
            };
            let Ok(player_npc) = player_npc.single() else {
                warn!("ZenginSetPlayerTwoHandSkill replay command: player npc is not spawned");
                return false;
            };
            let player_id = player_npc.instance_id();
            gothic_script
                .lock_script()
                .npc_state_mut(player_id)
                .talents
                .set_skill(TALENT_2H as i32, *skill);
            info!("Replay set the player 2H talent skill to {skill}");
        }
        ReplayCommand::ZenginSetPlayerAttribute { attribute, value } => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginSetPlayerAttribute replay command: game script is not loaded");
                return false;
            };
            set_player_attribute(gothic_script, player_npc, attribute, *value);
        }
        ReplayCommand::ZenginSetPlayerFightSkill { talent, value } => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginSetPlayerFightSkill replay command: game script is not loaded");
                return false;
            };
            set_player_fight_skill(gothic_script, player_npc, *talent, *value);
        }
        ReplayCommand::ZenginToggleArmor { item } => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginToggleArmor replay command: game script is not loaded");
                return false;
            };
            toggle_player_armor(gothic_script, player_npc, item);
        }
        ReplayCommand::Screenshot { path } => {
            return apply_replay_screenshot(replay, path, commands, false);
        }
        ReplayCommand::TestScreenshot { path } => {
            return apply_replay_screenshot(replay, path, commands, true);
        }
        ReplayCommand::ZenginGiveTestItems => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginGiveTestItems replay command: game script is not loaded");
                return false;
            };
            let Ok(player_npc) = player_npc.single() else {
                warn!("ZenginGiveTestItems replay command: player npc is not spawned");
                return false;
            };
            let player_id = player_npc.instance_id();
            let mut script = gothic_script.lock_script();
            let lines = grant_test_items(&mut script, player_id);
            if !lines.is_empty() {
                game_log.add(lines.join("\n"));
            }
            info!(
                "Replay granted {} test item stack(s) to player({})",
                lines.len(),
                player_id
            );
        }
        ReplayCommand::ZenginGiveTestJournal => {
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginGiveTestJournal replay command: game script is not loaded");
                return false;
            };
            let mut script = gothic_script.lock_script();
            let count = seed_test_journal(&mut script);
            game_log.add(format!("Seeded {count} test journal topic(s)"));
            info!("Replay seeded {count} test journal topic(s)");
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
                zengin_lib::request_player_spawn(world, transform);
            });
        }
        ReplayCommand::ZenginSpawnWorld { world } => {
            info!("Replay requested the zengin world spawn of {world}");
            let world_name = world.clone();
            commands.queue(move |world: &mut World| {
                zengin_lib::request_world_spawn(world, &world_name);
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
            let Some(gothic_script) = gothic_script else {
                panic!("ZenginScriptStartup replay command: game script is not loaded");
            };
            info!("Replay running the script entry points of {world}");
            let started = gothic_script
                .lock_script()
                .run_world_scripts(world, *clean_world);
            assert!(
                started,
                "ZenginScriptStartup replay command: no script name for world({world})"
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
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginKillNpc replay command: game script is not loaded");
                return false;
            };
            kill_npc(gothic_script, name);
        }
        ReplayCommand::ZenginSetDebugNpc { name, clear } => {
            info!("Replay debug npc filter: {name:?} clear({clear})");
            let name = name.clone();
            let clear_flag = *clear;
            commands.queue(move |world: &mut World| {
                world.resource_mut::<DebugNpc>().add(&name, clear_flag);
            });
        }
        ReplayCommand::ZenginSpawnNpc {
            name,
            translation,
            rotation,
        } => {
            info!("Replay spawning npc {name:?} at {translation:?}");
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginSpawnNpc replay command: game script is not loaded");
                return false;
            };
            let instance_id = gothic_script.lock_script().symbol_object(name);
            let Some(instance_id) = instance_id else {
                warn!("ZenginSpawnNpc replay command: no npc instance named {name:?}");
                return false;
            };
            let transform = Transform {
                translation: *translation,
                rotation: rotation_from_degrees(*rotation),
                scale: Vec3::ONE,
            };
            commands.queue(move |world: &mut World| {
                let Some(spawns) = world.get_resource::<WorldSpawnMessages>() else {
                    warn!("ZenginSpawnNpc replay command: world spawn messages are not registered");
                    return;
                };
                spawns.objects.send(SpawnFromSavedObject {
                    object: SavedObjectBuilder::new(transform).npc(instance_id).build(),
                    residency: None,
                });
            });
        }
        ReplayCommand::ZenginNpcGotoWaypoint { name, waypoint } => {
            info!("Replay npc {name:?} goes to waypoint {waypoint:?}");
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginNpcGotoWaypoint replay command: game script is not loaded");
                return false;
            };
            let Some(instance_id) = gothic_script.lock_script().symbol_object(name) else {
                warn!("ZenginNpcGotoWaypoint replay command: no npc instance named {name:?}");
                return false;
            };
            let waypoint = StringCanon::new(waypoint);
            commands.queue(move |world: &mut World| {
                enqueue_npc_goto(world, instance_id, waypoint);
            });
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
            let Some(gothic_script) = gothic_script else {
                warn!("ZenginNpcUseMob replay command: game script is not loaded");
                return false;
            };
            let Some(instance_id) = gothic_script.lock_script().symbol_object(name) else {
                warn!("ZenginNpcUseMob replay command: no npc instance named {name:?}");
                return false;
            };
            let scheme = scheme.clone();
            let state_value = *state;
            commands.queue(move |world: &mut World| {
                let Some(messages) = world.get_resource::<ScriptMessages>() else {
                    warn!("ZenginNpcUseMob replay command: script messages are not registered");
                    return;
                };
                messages.use_mob.send(UseMobChange {
                    instance_id,
                    mob_name: StringCanon::new(&scheme),
                    state: state_value,
                });
            });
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
