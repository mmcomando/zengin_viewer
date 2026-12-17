use crate::AppState;
use crate::PlayerCharacter;
use crate::WorldEntityMarker;
use crate::WorldMesh;
use crate::game_state::{LoadingScreenReady, LoadingScreenState};
use crate::gameplay::camera::{CameraResource, EditorMode};
use crate::gameplay::game_time::{GameTime, PlayTime};
use crate::gameplay::important_loading::ImportantLoadingPlugin;
use crate::gameplay::residency::{
    EntityResidencyHandles, LoadSpawnViewpoint, ResidencyCache, ResidencyPlugin,
};
use crate::gui::{InventoryUiState, JournalUiState, StatsUiState};
use crate::instance_index::InstanceIndex;
use crate::interaction::selection::Selection;
use crate::messages::{SpawnItem, SpawnNpc};
use crate::npc_routines::WayPoints;
use crate::npc_visual_spawn::NpcVisualSpawnPlugin;
use crate::resources::{ZenGinInsertResources, ZenGinModelComponentLoaded};
use crate::save::format::{SaveGame, SavedObjectBuilder};
use crate::sim_bridge::ScriptChangesApplied;
use crate::sim_bridge::SimConnection;
use crate::waypoint_graph::{Spots, WaypointGraph};
use crate::world_spawn::{
    CurrentWorld, MobFocusNames, NpcSpawnNameFilter, PendingWorldSpawns, SpawnFromSavedObject,
    SpawnPlayer, SpawnPositionFilter, SpawnWorld, VobPrototypes, WorldSpawnMessages,
    WorldSpawnPlugin, request_item_spawns, request_npc_spawns, send_player_spawn_request,
    spawn_from_saved_objects, spawn_item_entities, spawn_npc_entities, spawn_player_entities,
    spawn_world,
};
use crate::{DialogUiState, MusicZones};
use crate::{GameScriptLoaded, GameScriptReadyMarker};
use avian3d::prelude::*;
use bevy::prelude::*;
use dev_util::perf_debug;
use dev_util::{ImportantLoadedManager, ResidencyManager};

/// Loads the zengin world data and spawns the world and player entities.
pub struct ZenGinWorldPlugin;

impl Plugin for ZenGinWorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ZenGinInsertResources);
        app.add_plugins(WorldSpawnPlugin);
        app.add_plugins(NpcVisualSpawnPlugin);
        app.add_plugins(ResidencyPlugin);
        app.add_plugins(ImportantLoadingPlugin);

        app.init_resource::<WayPoints>();
        app.init_resource::<Spots>();
        app.init_resource::<MusicZones>();
        app.init_resource::<WaypointGraph>();
        app.init_resource::<CurrentWorld>();
        app.init_resource::<LoadingWorld>();
        app.init_resource::<PendingWorldSpawns>();
        app.init_resource::<NpcSpawnNameFilter>();
        app.init_resource::<LoadScreenElapsed>();

        app.add_message::<RestartWorld>();
        app.add_message::<NewGame>();
        app.add_message::<SpawnPlayer>();
        app.add_message::<SpawnNpc>();
        app.add_systems(OnEnter(AppState::LoadScreen), reset_load_screen_elapsed);
        app.add_systems(First, restart_world.run_if(on_message::<RestartWorld>));
        app.add_systems(First, new_game.run_if(on_message::<NewGame>));
        app.add_systems(
            Update,
            send_player_spawn_request
                .after(GameScriptLoaded)
                .after(spawn_world)
                .before(ScriptChangesApplied)
                .run_if(resource_exists::<GameScriptReadyMarker>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
        app.add_systems(
            Update,
            spawn_world
                .after(GameScriptLoaded)
                .before(ScriptChangesApplied)
                .run_if(crate::loading_screen_ready)
                .run_if(resource_exists::<GameScriptReadyMarker>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
        app.add_systems(
            PostUpdate,
            finish_world_load
                .run_if(in_state(AppState::LoadScreen))
                // In-game systems assume the game script exists.
                .run_if(resource_exists::<GameScriptReadyMarker>),
        );
        app.add_systems(
            Update,
            (
                request_npc_spawns,
                request_item_spawns,
                spawn_player_entities,
                spawn_npc_entities,
                spawn_item_entities,
            )
                .chain()
                .after(ScriptChangesApplied)
                .run_if(resource_exists::<GameScriptReadyMarker>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
        app.add_systems(
            Update,
            spawn_from_saved_objects
                .after(ScriptChangesApplied)
                .run_if(resource_exists::<GameScriptReadyMarker>)
                .run_if(resource_exists::<VobPrototypes>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
    }
}

/// Set by the debug UI to tear down and respawn the current world.
#[derive(Message)]
pub struct RestartWorld;

/// Set by the main menu's New Game action to rebuild the script and world state.
#[derive(Message)]
pub struct NewGame;

/// World spawned by a new game.
pub const START_WORLD: &str = "NEWWORLD/NEWWORLD";

/// World path of the world being spawned or restored, used to pick the
/// loading screen artwork before the world exists.
#[derive(Resource)]
pub struct LoadingWorld(pub String);

impl Default for LoadingWorld {
    fn default() -> Self {
        Self(START_WORLD.to_string())
    }
}

/// Minimum rendered frames a started loading screen stays visible.
const LOADING_SCREEN_MIN_FRAMES: u32 = 20;

/// Total time spent in [`AppState::LoadScreen`] and whether the world mesh was
/// already reported ready.
#[derive(Resource, Default)]
struct LoadScreenElapsed {
    time: f32,
    world_ready: bool,
}

/// Queues the default world spawn. Called explicitly by the top-level setup
/// and by the main menu's New Game action; replays request their worlds
/// themselves instead.
pub fn request_initial_world(world: &mut World) {
    let _perf = perf_debug!();
    start_loading_screen(world, LOADING_SCREEN_MIN_FRAMES);
    info!("Requesting the default world spawn {START_WORLD}");
    request_world_spawn(world, START_WORLD);
}

fn start_loading_screen(world: &mut World, min_frames: u32) {
    let _perf = perf_debug!();
    world.resource_mut::<LoadingScreenState>().start(min_frames);
    world.resource_mut::<LoadingScreenReady>().0 = false;
    let mut elapsed = world.resource_mut::<LoadScreenElapsed>();
    elapsed.time = 0.0;
    elapsed.world_ready = false;
    if let Some(mut important) = world.get_resource_mut::<ImportantLoadedManager>() {
        important.reset();
    }
}

/// Queues a spawn of `world_name` without touching script state, so it can
/// run before the game script is loaded.
pub fn request_world_spawn(world: &mut World, world_name: &str) {
    let spawn = clean_spawn_request(world_name);
    world
        .resource_mut::<PendingWorldSpawns>()
        .0
        .push_back(spawn);
    *world.resource_mut::<LoadingWorld>() = LoadingWorld(world_name.to_string());
}

/// Requests a player character spawn.
pub fn request_player_spawn(world: &mut World, transform: Transform) {
    let Some(spawns) = world.get_resource::<WorldSpawnMessages>() else {
        warn!("Player spawn requested before the spawn message is registered");
        return;
    };
    spawns.objects.send(SpawnFromSavedObject {
        object: SavedObjectBuilder::new(transform).player().build(),
        residency: None,
    });
}

/// A request for a fresh world without saved state.
fn clean_spawn_request(world_name: &str) -> SpawnWorld {
    SpawnWorld {
        world_name: world_name.to_string(),
        clean_spawn: true,
        player_transform: None,
        start_vob: None,
        restore: None,
    }
}

fn restart_world(world: &mut World) {
    let _perf = perf_debug!();
    let world_name = world.resource::<CurrentWorld>().0.clone();
    if world_name.is_empty() {
        warn!("World restart requested before a world was spawned");
        return;
    }

    let player_transform = {
        let mut query = world.query_filtered::<&Transform, With<PlayerCharacter>>();
        query.iter(world).next().copied()
    };
    begin_world_load(world, &world_name, player_transform, None);
}

fn new_game(world: &mut World) {
    let _perf = perf_debug!();
    begin_world_load(world, START_WORLD, None, None);
}

/// Tears the current world down and requests the next spawn. `restore` carries
/// the save to load; without it the world is rebuilt from scratch.
pub fn begin_world_load(
    world: &mut World,
    world_name: &str,
    player_transform: Option<Transform>,
    restore: Option<Box<SaveGame>>,
) {
    begin_world_load_with(world, world_name, player_transform, None, restore, true);
}

/// Loads another world without resetting the script globals, used by
/// `oCTriggerChangeLevel`. The player is placed at `start_vob` in the new world.
pub fn begin_level_change(world: &mut World, world_name: &str, start_vob: &str) {
    info!(
        world = %world_name,
        start_vob,
        "Loading world after a level change"
    );
    begin_world_load_with(
        world,
        world_name,
        None,
        Some(start_vob.to_string()),
        None,
        false,
    );
}

/// `reset_script` distinguishes a fresh world (new game, debug restart) from a
/// level change, which keeps the script globals and the player instance.
fn begin_world_load_with(
    world: &mut World,
    world_name: &str,
    player_transform: Option<Transform>,
    start_vob: Option<String>,
    restore: Option<Box<SaveGame>>,
    reset_script: bool,
) {
    start_loading_screen(world, LOADING_SCREEN_MIN_FRAMES);
    reset_world_state(world, reset_script);

    if let Some(save) = restore.as_deref() {
        if let Some(camera) = save.camera {
            let mut cameras = world.query_filtered::<&mut Transform, With<Camera3d>>();
            for mut transform in cameras.iter_mut(world) {
                *transform = camera.transform;
            }
        }
        // Loading a save always returns to gameplay third-person control.
        *world.resource_mut::<EditorMode>() = EditorMode::Disabled;
        world
            .resource_mut::<CameraResource>()
            .set_third_person_camera();
        *world.resource_mut::<GameTime>() = save.metadata.game_time;
        *world.resource_mut::<PlayTime>() = PlayTime {
            seconds: save.metadata.play_time_seconds,
        };
    }

    let clean_spawn = restore.is_none();
    *world.resource_mut::<LoadingWorld>() = LoadingWorld(world_name.to_string());
    world
        .resource_mut::<PendingWorldSpawns>()
        .0
        .push_back(SpawnWorld {
            world_name: world_name.to_string(),
            clean_spawn,
            player_transform,
            start_vob,
            restore,
        });
}

/// Tears the current world down without requesting a new one: despawns its
/// entities and clears the per-world resources, so a fresh world can be spawned.
/// `reset_script` also resets the script globals and the game clock, which a
/// level change keeps.
///
/// Scenario replays call this between scenarios, so every scenario starts from
/// the state a new process would have. Asset caches and the script vm stay
/// loaded and only their per-world state is reset.
pub fn reset_world_state(world: &mut World, reset_script: bool) {
    let _perf = perf_debug!();
    if *world.resource::<State<AppState>>().get() != AppState::LoadScreen {
        world
            .resource_mut::<NextState<AppState>>()
            .set(AppState::LoadScreen);
    }

    world.resource::<WorldSpawnMessages>().clear();
    // Spawn messages written straight into the ECS buffers skip the external
    // inbox clear above; do not let them leak into the next world.
    if let Some(mut spawns) = world.get_resource_mut::<Messages<SpawnItem>>() {
        spawns.clear();
    }
    if let Some(mut spawns) = world.get_resource_mut::<Messages<SpawnPlayer>>() {
        spawns.clear();
    }
    if let Some(mut spawns) = world.get_resource_mut::<Messages<SpawnFromSavedObject>>() {
        spawns.clear();
    }

    // `PrintScreen`/`AI_PrintScreen` texts are entities with their own expiry;
    // a scenario reset must not leave the previous world's message on screen.
    crate::gui::screen_messages::clear_screen_messages(world);

    world.resource_mut::<InventoryUiState>().close();
    world.resource_mut::<JournalUiState>().close();
    world.resource_mut::<StatsUiState>().close();
    world.resource_mut::<DialogUiState>().close();
    crate::gui::document::clear_document(world);
    *world.resource_mut::<Selection>() = Selection::default();
    world.resource_mut::<crate::PendingScriptTriggers>().clear();
    world.resource_mut::<crate::areas::ActiveShakes>().clear();
    world.resource_mut::<crate::areas::DefaultFogZone>().0 = None;
    let mut cameras = world.query_filtered::<&mut bevy::pbr::DistanceFog, With<Camera3d>>();
    for mut fog in cameras.iter_mut(world) {
        *fog = crate::areas::hidden_distance_fog();
    }

    let entities: Vec<Entity> = world
        .query_filtered::<Entity, Or<(With<WorldEntityMarker>, With<WorldMesh>)>>()
        .iter(world)
        .collect();
    if let Some(mut manager) = world.get_resource_mut::<ResidencyManager>() {
        manager.clear();
    }
    if let Some(mut movers) = world.get_resource_mut::<crate::movers::MoverManager>() {
        movers.clear();
    }
    if let Some(mut cache) = world.get_resource_mut::<ResidencyCache>() {
        cache.0.clear();
    }
    if let Some(mut load_viewpoint) = world.get_resource_mut::<LoadSpawnViewpoint>() {
        *load_viewpoint = LoadSpawnViewpoint::Current;
    }
    if let Some(mut pending) = world.get_resource_mut::<crate::world_spawn::UnregisteredNpcSpawns>()
    {
        pending.0.clear();
    }
    if let Some(mut cache) = world.get_resource_mut::<crate::world_spawn::WorldVisualTemplates>() {
        cache.clear();
    }
    if let Some(mut handles) = world.get_resource_mut::<EntityResidencyHandles>() {
        handles.0.clear();
    }
    for entity in entities {
        // Descendants are marked too and may already be gone after a parent
        // despawn.
        if world.get_entity(entity).is_ok() {
            world.despawn(entity);
        }
    }
    // Flow bookkeeping maps script instances to the despawned entities; late
    // sim commands would otherwise target dead entities.
    crate::npc_flow::reset_npc_flows(world);

    // Script globals and the player instance survive a level change; a fresh
    // world resets them through the control port, which is drained before the
    // queued world load runs.
    if reset_script {
        if world
            .resource::<SimConnection>()
            .send_control(zengin_protocol::SimControl::RestartWorld)
            .is_err()
        {
            warn!("sim control stream is closed, the world restart cannot reset the script state");
        }
        *world.resource_mut::<GameTime>() = GameTime::default();
        *world.resource_mut::<PlayTime>() = PlayTime::default();
    }
    world.resource_mut::<InstanceIndex>().clear();
}

/// Resets the world state a scenario replay must not carry into the next
/// scenario, including resources a fresh process starts empty with.
pub fn reset_scenario_world(world: &mut World) {
    let _perf = perf_debug!();
    reset_world_state(world, true);
    world.resource_mut::<PendingWorldSpawns>().0.clear();
    *world.resource_mut::<CurrentWorld>() = CurrentWorld::default();
    *world.resource_mut::<LoadingWorld>() = LoadingWorld::default();
    world.resource_mut::<LoadingScreenState>().reset();
    world.resource_mut::<LoadingScreenReady>().0 = true;
    *world.resource_mut::<VobPrototypes>() = VobPrototypes::default();
    // Focus display names are resolved by the sim during a full world spawn;
    // a scenario that only loads prototypes must not inherit them from the
    // previous scenario.
    *world.resource_mut::<MobFocusNames>() = MobFocusNames::default();
    *world.resource_mut::<WayPoints>() = WayPoints::default();
    *world.resource_mut::<Spots>() = Spots::default();
    *world.resource_mut::<WaypointGraph>() = WaypointGraph::default();
    *world.resource_mut::<MusicZones>() = MusicZones::default();
    *world.resource_mut::<NpcSpawnNameFilter>() = NpcSpawnNameFilter::default();
    *world.resource_mut::<SpawnPositionFilter>() = SpawnPositionFilter::default();
    *world.resource_mut::<crate::gui::main_menu::MainMenuState>() =
        crate::gui::main_menu::MainMenuState::default();
    *world.resource_mut::<crate::gui::ChapterScreenState>() =
        crate::gui::ChapterScreenState::default();
    *world.resource_mut::<CameraResource>() = CameraResource::default();
    *world.resource_mut::<crate::gameplay::camera::EditorMode>() =
        crate::gameplay::camera::EditorMode::default();
    // Scenario runs freeze the game clock; a world restart resets the speed to
    // the interactive default, so restore the scenario preset.
    world.resource_mut::<GameTime>().speed = 0.0;
}

/// Fallback for a world mesh that never produces a collider, so a broken asset
/// cannot trap the app on the loading screen.
const LOAD_TIMEOUT: f32 = 100.0;

fn reset_load_screen_elapsed(mut elapsed: ResMut<LoadScreenElapsed>) {
    let _perf = perf_debug!();
    elapsed.time = 0.0;
    elapsed.world_ready = false;
}

/// Marks the world ready once the world mesh collider entities exist. Physics
/// and the character controller stay paused until then, but [`LOAD_TIMEOUT`]
/// resumes them anyway so a missing collider does not block the game forever.
/// The transition also waits for the loading screen minimum frames and all
/// important objects to finish loading.
fn finish_world_load(
    time: Res<Time>,
    mut elapsed: ResMut<LoadScreenElapsed>,
    world_mesh: Query<&Children, (With<WorldMesh>, With<ZenGinModelComponentLoaded>)>,
    colliders: Query<(), With<Collider>>,
    mut loading_screen: ResMut<LoadingScreenState>,
    important: Res<ImportantLoadedManager>,
    mut load_state: ResMut<NextState<AppState>>,
) {
    let _perf = perf_debug!();
    if !elapsed.world_ready {
        elapsed.time += time.delta_secs();
        let has_collider = world_mesh
            .iter()
            .any(|children| children.iter().any(|child| colliders.contains(child)));
        if has_collider {
            info!("World mesh colliders ready, resuming physics");
        } else if elapsed.time >= LOAD_TIMEOUT {
            warn!(
                "World mesh colliders still missing after {LOAD_TIMEOUT}s, resuming physics without them"
            );
        } else {
            return;
        }
        elapsed.world_ready = true;
    }
    loading_screen.mark_world_ready();
    if !loading_screen.is_complete(important.important_pending()) {
        return;
    }
    loading_screen.finish();
    load_state.set(AppState::InGame);
}
