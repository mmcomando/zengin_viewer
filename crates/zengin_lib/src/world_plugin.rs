use crate::AppState;
use crate::PlayerCharacter;
use crate::WorldEntityMarker;
use crate::WorldMesh;
use crate::gameplay::camera::CameraResource;
use crate::gameplay::game_time::{GameTime, PlayTime};
use crate::gameplay::residency::{EntityResidencyHandles, ResidencyCache, ResidencyPlugin};
use crate::gui::{InventoryUiState, JournalUiState, StatsUiState};
use crate::instance_index::InstanceIndex;
use crate::interaction::selection::Selection;
use crate::npc_routines::WayPoints;
use crate::npc_visual_spawn::NpcVisualSpawnPlugin;
use crate::resources::{ZenGinInsertResources, ZenGinModelComponentLoaded};
use crate::save::format::{SaveGame, SavedObjectBuilder};
use crate::script::bridge::ScriptChangesApplied;
use crate::script::component::{GameScriptLoaded, ScriptResource};
use crate::script::state::{SpawnItem, SpawnNpc};
use crate::waypoint_graph::{Spots, WaypointGraph};
use crate::world_spawn::{
    CurrentWorld, NpcSpawnNameFilter, PendingWorldSpawns, SpawnFromSavedObject, SpawnPlayer,
    SpawnWorld, VobPrototypes, WorldSpawnMessages, WorldSpawnPlugin, spawn_from_saved_objects,
    spawn_item_entities, spawn_npc_entities, spawn_player_entities, spawn_world,
};
use crate::{DialogUiState, MusicZones};
use avian3d::prelude::*;
use bevy::prelude::*;
use dev_util::ResidencyManager;
use dev_util::perf_debug;

/// Loads the zengin world data and spawns the world and player entities.
pub struct ZenGinWorldPlugin;

impl Plugin for ZenGinWorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ZenGinInsertResources);
        app.add_plugins(WorldSpawnPlugin);
        app.add_plugins(NpcVisualSpawnPlugin);
        app.add_plugins(ResidencyPlugin);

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
            spawn_player_entities
                .after(GameScriptLoaded)
                .after(spawn_world)
                .before(ScriptChangesApplied)
                .run_if(resource_exists::<ScriptResource>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
        app.add_systems(
            Update,
            spawn_world
                .after(GameScriptLoaded)
                .before(ScriptChangesApplied)
                .run_if(crate::loading_screen_ready)
                .run_if(resource_exists::<ScriptResource>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
        app.add_systems(
            PostUpdate,
            finish_world_load
                .run_if(in_state(AppState::LoadScreen))
                // In-game systems assume the game script exists.
                .run_if(resource_exists::<ScriptResource>),
        );
        app.add_systems(
            Update,
            (spawn_npc_entities, spawn_item_entities)
                .chain()
                .after(ScriptChangesApplied)
                .run_if(resource_exists::<ScriptResource>)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
        app.add_systems(
            Update,
            spawn_from_saved_objects
                .after(ScriptChangesApplied)
                .run_if(resource_exists::<ScriptResource>)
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

/// Total time spent in [`AppState::LoadScreen`].
#[derive(Resource, Default)]
struct LoadScreenElapsed(f32);

/// Queues the default world spawn. Called explicitly by the top-level setup
/// and by the main menu's New Game action; replays request their worlds
/// themselves instead.
pub fn request_initial_world(world: &mut World) {
    let _perf = perf_debug!();
    info!("Requesting the default world spawn {START_WORLD}");
    request_world_spawn(world, START_WORLD);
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

    world.resource_mut::<InventoryUiState>().close();
    world.resource_mut::<JournalUiState>().close();
    world.resource_mut::<StatsUiState>().close();
    world.resource_mut::<DialogUiState>().close();
    *world.resource_mut::<Selection>() = Selection::default();

    if let Some(save) = restore.as_deref() {
        world
            .resource_mut::<CameraResource>()
            .set_third_person_camera();
        *world.resource_mut::<GameTime>() = save.metadata.game_time;
        *world.resource_mut::<PlayTime>() = PlayTime {
            seconds: save.metadata.play_time_seconds,
        };
    } else if reset_script {
        *world.resource_mut::<GameTime>() = GameTime::default();
        *world.resource_mut::<PlayTime>() = PlayTime::default();
    }

    let entities: Vec<Entity> = world
        .query_filtered::<Entity, With<WorldEntityMarker>>()
        .iter(world)
        .collect();
    if let Some(mut manager) = world.get_resource_mut::<ResidencyManager>() {
        manager.clear();
    }
    if let Some(mut cache) = world.get_resource_mut::<ResidencyCache>() {
        cache.0.clear();
    }
    if let Some(mut handles) = world.get_resource_mut::<EntityResidencyHandles>() {
        handles.0.clear();
    }
    for entity in entities {
        world.despawn(entity);
    }

    if restore.is_none() {
        if reset_script {
            let scripts = world.resource::<ScriptResource>().clone();
            let (npc_handles, item_handles) = {
                let mut script = scripts.lock_script();
                script.restart_world_state();
                (script.npc_handles(), script.item_handles())
            };
            let mut index = world.resource_mut::<InstanceIndex>();
            index.clear();
            index.replace_npc_handles(npc_handles);
            index.replace_item_handles(item_handles);
        } else {
            // Script globals and the player instance survive a level change;
            // the handles of the new world are re-registered as it spawns.
            world.resource_mut::<InstanceIndex>().clear();
        }
    } else {
        world.resource_mut::<InstanceIndex>().clear();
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

/// Fallback for a world mesh that never produces a collider, so a broken asset
/// cannot trap the app on the loading screen.
const LOAD_TIMEOUT: f32 = 100.0;

fn reset_load_screen_elapsed(mut elapsed: ResMut<LoadScreenElapsed>) {
    let _perf = perf_debug!();
    elapsed.0 = 0.0;
}

/// Marks the world ready once the world mesh collider entities exist. Physics
/// and the character controller stay paused until then, but [`LOAD_TIMEOUT`]
/// resumes them anyway so a missing collider does not block the game forever.
fn finish_world_load(
    time: Res<Time>,
    mut elapsed: ResMut<LoadScreenElapsed>,
    world_mesh: Query<&Children, (With<WorldMesh>, With<ZenGinModelComponentLoaded>)>,
    colliders: Query<(), With<Collider>>,
    mut load_state: ResMut<NextState<AppState>>,
) {
    let _perf = perf_debug!();
    elapsed.0 += time.delta_secs();
    let has_collider = world_mesh
        .iter()
        .any(|children| children.iter().any(|child| colliders.contains(child)));
    if has_collider {
        info!("World mesh colliders ready, resuming physics");
    } else if elapsed.0 >= LOAD_TIMEOUT {
        warn!(
            "World mesh colliders still missing after {LOAD_TIMEOUT}s, resuming physics without them"
        );
    } else {
        return;
    }
    load_state.set(AppState::InGame);
}
