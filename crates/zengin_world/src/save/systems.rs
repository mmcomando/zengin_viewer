//! Quick save/load triggers, save collection, and the destructive load.

use std::collections::HashSet;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::Screenshot;
use leafwing_input_manager::prelude::ActionState;
use zengin_protocol::{SimControl, SimEffect};

use crate::PlayerCharacter;
use crate::StaticMesh;
use crate::WorldVisualId;
use crate::gameplay::game_time::{GameTime, PlayTime};
use crate::gameplay::residency::ResidencyCache;
use crate::gui::GameLogEntry;
use crate::movers::{MoverInstance, MoverManager};
use crate::save::file::directory_size;
use crate::save::format::{
    SAVE_FORMAT_VERSION, SCREENSHOT_FILE, SaveGame, SaveMetadata, SavedCamera, SavedMoverState,
    SavedObject,
};
use crate::save::screenshot::save_screenshot;
use crate::save::{current_script_fingerprint, new_save_dir, newest_save, read_save, write_save};
use crate::sim_bridge::ScriptChangesApplied;
use crate::sim_bridge::{SimConnection, SimEffects};
use crate::{AppState, world_is_loaded};
use crate::{
    CurrentWorld, GameChest, GameItem, GameNpc, LoadingWorld, MobBase, NpcOverlay, begin_world_load,
};
use dev_util::{ResidencyHandle, ResidencyManager, StreamingProxy, perf_debug, test_log};
use input_core::Options;
use input_core::{SharedAction, SharedInputMarker};

/// Requests writing a new timestamped save.
#[derive(Message)]
pub struct QuickSave;

/// Requests loading the newest timestamped save.
#[derive(Message)]
pub struct QuickLoad;

/// A save directory selected in the menu. It is parsed and validated before the
/// state changes, so a corrupt or incompatible save leaves the menu open.
#[derive(Message)]
pub struct LoadSaveRequest {
    pub path: PathBuf,
}

/// Parsed save waiting to be applied after entering [`AppState::LoadScreen`].
#[derive(Resource, Default)]
pub struct PendingLoad(pub Option<Box<SaveGame>>);

/// Save request waiting for the sim's script snapshot.
#[derive(Resource, Default)]
struct PendingSave(Option<PendingSaveRequest>);

struct PendingSaveRequest {
    request: u64,
    world_name: String,
    game_time: GameTime,
    play_time_seconds: f64,
    capture_screenshot: bool,
    objects: Vec<SavedObject>,
    movers: Vec<SavedMoverState>,
    camera: Option<SavedCamera>,
}

/// Wires the quicksave trigger actions, the save system and the exclusive load.
pub struct QuickSavePlugin;

impl Plugin for QuickSavePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<QuickSave>();
        app.add_message::<QuickLoad>();
        app.add_message::<LoadSaveRequest>();
        app.init_resource::<PendingLoad>();
        app.add_systems(Update, handle_load_save_request);
        app.add_systems(OnEnter(AppState::LoadScreen), apply_pending_load);
        app.add_systems(
            Update,
            handle_quick_save_load_input.run_if(in_state(AppState::InGame)),
        );
        // Saving is also reachable from the main menu, so it is gated on a
        // loaded world instead of the `InGame` state.
        app.init_resource::<PendingSave>();
        app.add_systems(Last, quick_save.run_if(world_is_loaded));
        app.add_systems(Update, apply_save_data.after(ScriptChangesApplied));
        app.add_systems(
            First,
            quick_load
                .run_if(in_state(AppState::InGame))
                .run_if(on_message::<QuickLoad>),
        );
    }
}

fn handle_quick_save_load_input(
    action_state: Single<&ActionState<SharedAction>, With<SharedInputMarker>>,
    mut quick_save: MessageWriter<QuickSave>,
    mut quick_load: MessageWriter<QuickLoad>,
) {
    let _perf = perf_debug!();
    if action_state.just_pressed(&SharedAction::QuickSave) {
        quick_save.write(QuickSave);
    }
    if action_state.just_pressed(&SharedAction::QuickLoad) {
        quick_load.write(QuickLoad);
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::cognitive_complexity)]
#[allow(clippy::type_complexity)]
fn quick_save(
    mut requests: MessageReader<QuickSave>,
    current_world: Res<CurrentWorld>,
    game_time: Res<GameTime>,
    play_time: Res<PlayTime>,
    options: Res<Options>,
    residency_cache: Option<Res<ResidencyCache>>,
    residency_manager: Res<ResidencyManager>,
    mover_manager: Res<MoverManager>,
    camera: Query<&Transform, With<Camera3d>>,
    proxies: Query<&StreamingProxy>,
    entities: Query<(
        &Transform,
        Option<&PlayerCharacter>,
        Option<&GameNpc>,
        Option<&NpcOverlay>,
        Option<&GameItem>,
        Option<&GameChest>,
        Option<&MobBase>,
        Option<&StaticMesh>,
        Option<&WorldVisualId>,
        Option<&MoverInstance>,
        Option<&StreamingProxy>,
    )>,
    connection: Res<SimConnection>,
    mut pending: ResMut<PendingSave>,
    mut next_request: Local<u64>,
) {
    let _perf = perf_debug!();
    if requests.read().count() == 0 {
        return;
    }
    if pending.0.is_some() {
        warn!("Save requested while another save is waiting for its script snapshot");
        return;
    }
    let world_name = current_world.0.clone();
    if world_name.is_empty() {
        error!("Save requested before a world was spawned");
        return;
    }

    // Every entity is saved by the components it carries, never by its kind.
    // Transform-only entities (world meshes, GUI, camera) produce no object.
    let mut objects: Vec<SavedObject> = entities
        .iter()
        .filter_map(
            |(
                transform,
                player,
                npc,
                overlay,
                item,
                chest,
                base,
                static_mesh,
                visual_id,
                mover,
                proxy,
            )| {
                // A mover's transform holds its current animated pose; the
                // saved object stores its placement origin instead, the pose
                // is restored from the mover state.
                let saved_transform = mover.map_or(*transform, |mover| mover.origin);
                let radius = proxy.and_then(|proxy| residency_manager.radius(proxy.handle));
                let boost = proxy.and_then(|proxy| residency_manager.boost(proxy.handle));
                SavedObject::from_components(
                    &saved_transform,
                    player,
                    npc,
                    overlay,
                    item,
                    chest,
                    base,
                    static_mesh,
                    visual_id.copied(),
                    radius,
                    boost,
                )
            },
        )
        // World visuals exist only at runtime and are rebuilt from the world.
        .filter(|object| !object.is_empty())
        .collect();
    if let Some(cache) = &residency_cache {
        let live_handles: HashSet<ResidencyHandle> =
            proxies.iter().map(|proxy| proxy.handle).collect();
        objects.extend(
            cache
                .objects_with_handles()
                .filter(|(handle, _)| !live_handles.contains(handle))
                .filter(|(_, object)| !object.is_empty())
                .map(|(handle, object)| {
                    let mut object = object.clone();
                    if object.radius.is_none() {
                        object.radius = residency_manager.radius(handle);
                    }
                    if object.residency_boost.is_none() {
                        object.residency_boost = residency_manager.boost(handle);
                    }
                    object
                }),
        );
    }
    if !objects.iter().any(|object| object.player.is_some()) {
        error!("Save requested without a player entity");
        return;
    }

    let live_npcs: Vec<_> = objects
        .iter()
        .filter(|object| object.player.is_none())
        .filter_map(|object| object.npc.as_ref())
        .map(|npc| npc.instance_id)
        .collect();
    let request = *next_request;
    *next_request += 1;
    if connection
        .send_control(SimControl::Save { request, live_npcs })
        .is_err()
    {
        error!("Save failed: the sim control stream is closed");
        return;
    }
    let camera = camera.single().ok().map(|transform| SavedCamera {
        transform: *transform,
    });
    pending.0 = Some(PendingSaveRequest {
        request,
        world_name,
        game_time: *game_time,
        play_time_seconds: play_time.seconds,
        capture_screenshot: !options.renderless(),
        objects,
        movers: mover_manager.saved_states(),
        camera,
    });
}

/// Writes the save once the sim answers with its script snapshot.
#[allow(clippy::cognitive_complexity)]
fn apply_save_data(
    mut effects: MessageReader<SimEffects>,
    mut commands: Commands,
    mut pending: ResMut<PendingSave>,
    mut game_log: MessageWriter<GameLogEntry>,
) {
    for effect in effects.read().flat_map(|batch| batch.0.iter()) {
        let SimEffect::SaveData {
            request,
            script_fingerprint,
            snapshot,
        } = effect
        else {
            continue;
        };
        let Some(pending_save) = pending.0.take() else {
            continue;
        };
        if pending_save.request != *request {
            pending.0 = Some(pending_save);
            continue;
        }
        let script = snapshot.clone();
        let (path, saved_at_unix) = match new_save_dir() {
            Ok(dir) => dir,
            Err(error) => {
                error!("Save failed: {error}");
                continue;
            }
        };
        let save = SaveGame {
            metadata: SaveMetadata {
                format_version: SAVE_FORMAT_VERSION,
                script_fingerprint: *script_fingerprint,
                world_name: pending_save.world_name,
                saved_at_unix,
                game_time: pending_save.game_time,
                play_time_seconds: pending_save.play_time_seconds,
                screenshot: pending_save
                    .capture_screenshot
                    .then(|| SCREENSHOT_FILE.to_string()),
            },
            script,
            objects: pending_save.objects,
            movers: pending_save.movers,
            camera: pending_save.camera,
        };

        match write_save(&save, &path) {
            Ok(()) => {
                let size = directory_size(&path);
                let name = crate::save::display_name(&path);
                test_log!("Save written to {} ({size} bytes)", path.display());
                game_log.write(GameLogEntry {
                    text: format!("Game saved: {name} ({size} bytes)"),
                });
                if pending_save.capture_screenshot {
                    // TODO: capture the game view instead of the whole window; a
                    // save requested from the main menu currently includes the
                    // menu in the thumbnail. Hide the UI for one frame or render
                    // to an offscreen camera once this becomes noticeable.
                    commands
                        .spawn(Screenshot::primary_window())
                        .observe(save_screenshot(path.join(SCREENSHOT_FILE)));
                }
            }
            Err(error) => error!("Save failed: {error}"),
        }
    }
}

fn quick_load(world: &mut World) {
    let _perf = perf_debug!();
    let script_fingerprint = match current_script_fingerprint() {
        Ok(fingerprint) => fingerprint,
        Err(error) => {
            report_load_error(world, &error);
            return;
        }
    };
    let Some(path) = newest_save() else {
        report_load_error(world, "no saved games found");
        return;
    };
    let save = match read_save(&path) {
        Ok(save) => save,
        Err(error) => {
            report_load_error(world, &error);
            return;
        }
    };
    if let Err(error) = save.validate(script_fingerprint) {
        report_load_error(world, &error);
        return;
    }

    perform_load(world, save);
}

/// Validates a save selected in the main menu and queues it for the next
/// `LoadScreen` entry. Runs while the menu is still open so a failure does not
/// leave the menu or destroy the current world.
fn handle_load_save_request(
    mut requests: MessageReader<LoadSaveRequest>,
    mut pending: ResMut<PendingLoad>,
    mut loading_world: ResMut<LoadingWorld>,
    mut next_state: ResMut<NextState<AppState>>,
) {
    let _perf = perf_debug!();
    for request in requests.read() {
        let prepared = current_script_fingerprint().and_then(|fingerprint| {
            let save = read_save(&request.path)?;
            save.validate(fingerprint)?;
            Ok(save)
        });
        match prepared {
            Ok(save) => {
                info!("Load requested from menu: {}", request.path.display());
                loading_world.0.clone_from(&save.metadata.world_name);
                pending.0 = Some(Box::new(save));
                next_state.set(AppState::LoadScreen);
            }
            Err(error) => error!("Load failed for {}: {error}", request.path.display()),
        }
    }
}

fn apply_pending_load(world: &mut World) {
    let _perf = perf_debug!();
    let Some(save) = world.resource_mut::<PendingLoad>().0.take() else {
        return;
    };
    info!(
        "Applying pending load of world({})",
        save.metadata.world_name
    );
    perform_load(world, *save);
}

/// Replaces the current world with the saved one. The save was validated before
/// this point.
fn perform_load(world: &mut World, save: SaveGame) {
    info!("Load: spawning world({})", save.metadata.world_name);
    let world_name = save.metadata.world_name.clone();
    let player_transform = save.player_transform();
    begin_world_load(world, &world_name, player_transform, Some(Box::new(save)));
    world.write_message(GameLogEntry {
        text: "Loaded save".to_string(),
    });
}

fn report_load_error(world: &mut World, error: &str) {
    error!("Load failed: {error}");
    world.write_message(GameLogEntry {
        text: format!("Load failed: {error}"),
    });
}
