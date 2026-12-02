use crate::AppState;
use crate::script::async_runtime::ScriptFlowRuntime;
use crate::script::output::{ScriptOutputHandle, ScriptOutputResource};
use crate::script::protocol_bridge::SimConnection;
use crate::script::state::ScriptClock;
use crate::script::string_value::StringCanon;
use crate::script::worker::ScriptCallWorker;
use crate::world_spawn::{ItemSymbolIds, WorldMenuText};
use crate::{GameNpc, NpcHandle, VisibilityRefresh, load_fight_ai_tables};
use crate::{
    common::{gothic_dat_path, gothic2_dir},
    script::manager::{ScriptManager, wasm_cache_path},
};
use bevy::ecs::resource::Resource;
use bevy::log::info;
use bevy::prelude::*;
use dev_util::perf_debug;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use zen_kit_rs::cutscene_library::CutsceneLibrary;
use zen_kit_rs::misc::TextEncoding;
use zen_kit_rs::stream::Read;

pub struct GothicScriptsPlugin;

impl Plugin for GothicScriptsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            initialize_game_script
                .in_set(GameScriptLoaded)
                .run_if(in_state(AppState::LoadScreen))
                .run_if(not(resource_exists::<ScriptResource>))
                .run_if(crate::loading_screen_ready),
        );
        app.add_systems(
            Update,
            update_script_npc_state.run_if(resource_exists::<ScriptResource>),
        );
        app.add_systems(
            Last,
            (shutdown_script_flow_runtime, shutdown_script_call_worker).chain(),
        );
        #[cfg(feature = "debug_perf")]
        app.add_systems(Last, flush_script_call_stats);
    }
}

/// Marks the point in `OnEnter(LoadScreen)` after which the game script and
/// dialog texts are available as resources.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct GameScriptLoaded;

/// Loads the game script and dialog texts when entering `LoadScreen`. This keeps
/// the main menu from paying for GOTHIC.DAT conversion or instance setup.
fn initialize_game_script(world: &mut World) {
    let _perf = perf_debug!();
    if world.get_resource::<ScriptResource>().is_some() {
        info!("Game script already loaded, resuming without reload");
        return;
    }
    info!("Load game script");
    let output = world.resource::<ScriptOutputResource>().0.clone();
    let mut script = load_gothic_script_manager(output.clone());
    world.insert_resource(ItemSymbolIds(script.item_symbol_ids()));
    let (guilds, talent_titles, talent_skills) = script.menu_text();
    world.insert_resource(WorldMenuText {
        guilds,
        talent_titles,
        talent_skills,
    });
    world.insert_resource(ScriptResource::from_manager(script));
    let worker = {
        let script = world.resource::<ScriptResource>();
        ScriptCallWorker::spawn(script)
    };
    let worker_handle = worker.handle();
    world.insert_resource(worker);
    let effects = world.get_resource::<SimConnection>().map_or_else(
        || {
            let (sender, _receiver) = zengin_protocol::effect_channel();
            sender
        },
        SimConnection::effect_sender,
    );
    world.insert_resource(ScriptFlowRuntime::spawn(worker_handle, output, effects));
    world.insert_resource(load_fight_ai_tables());
    world.insert_resource(load_dialog_texts());
}

/// Position change in a single update that counts as a teleport, in meters.
/// Walking stays far below it even on a long frame.
const VISIBILITY_JUMP_DISTANCE: f32 = 2.0;

/// Keeps the npc world positions in sync with the world. Uses `GlobalTransform`
/// so npcs that are parented to something are still tracked at their world
/// position; the player visual is a `GameNpc` child and is included. Only npcs
/// whose transform (or handle) changed are visited. Removal is not handled here,
/// dead state will be computed separately.
#[allow(clippy::type_complexity)]
fn update_script_npc_state(
    changed_npcs: Query<
        (&GameNpc, &GlobalTransform),
        Or<(Changed<GlobalTransform>, Changed<GameNpc>)>,
    >,
    scripts: Res<ScriptResource>,
    mut visibility: MessageWriter<VisibilityRefresh>,
) {
    let _perf = perf_debug!();
    let mut script = scripts.lock_script();
    for (npc, transform) in &changed_npcs {
        let Some(handle) = script.npc_handle(npc.instance_id()) else {
            continue;
        };
        let facing = transform.rotation() * Vec3::Z;
        if set_npc_script_position(&handle, Some(transform.translation()), Some(facing)) {
            // A teleport invalidates every observer that saw the npc.
            visibility.write(VisibilityRefresh);
        }
    }
}

/// Mirrors the position and facing into the script runtime and answers whether
/// the position moved farther than [`VISIBILITY_JUMP_DISTANCE`] in one update.
fn set_npc_script_position(
    handle: &NpcHandle,
    position: Option<Vec3>,
    facing: Option<Vec3>,
) -> bool {
    let mut runtime = handle
        .runtime()
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    if runtime.live.dead {
        return false;
    }
    let jumped = match (runtime.live.position, position) {
        (Some(previous), Some(position)) => {
            previous.distance_squared(position) > VISIBILITY_JUMP_DISTANCE.powi(2)
        }
        _ => false,
    };
    runtime.live.position = position;
    runtime.live.facing =
        facing.and_then(|facing| Vec3::new(facing.x, 0.0, facing.z).try_normalize());
    jumped
}

#[cfg(feature = "debug_perf")]
fn flush_script_call_stats(script: Option<Res<ScriptResource>>) {
    let Some(script) = script else {
        return;
    };
    script.lock().flush_call_stats();
}

/// Script symbol name of the instance carried by an entity. Mirrored when the
/// npc spawns so debug tools can match npcs without the script lock.
#[derive(Component, Debug, Clone)]
pub struct ScriptSymbolName(pub String);

/// Bevy resource holding the script vm behind `Arc<Mutex>`. The script worker
/// owns the VM; the ECS side shares the mutex for synchronous reads and writes.
#[derive(Resource, Clone)]
pub struct ScriptResource {
    manager: Arc<Mutex<ScriptManager>>,
    clock: ScriptClock,
}

impl ScriptResource {
    pub fn from_manager(manager: ScriptManager) -> Self {
        let clock = manager.clock();
        Self {
            manager: Arc::new(Mutex::new(manager)),
            clock,
        }
    }

    /// Clock shared with the script host, updated without taking the lock.
    pub fn clock(&self) -> ScriptClock {
        self.clock.clone()
    }

    pub fn lock_script(&self) -> MutexGuard<'_, ScriptManager> {
        self.manager.lock().unwrap()
    }

    pub(crate) fn shared_manager(&self) -> Arc<Mutex<ScriptManager>> {
        Arc::clone(&self.manager)
    }
}

/// Stops and joins the flow runtime when the app exits so flows do not outlive
/// the world.
fn shutdown_script_flow_runtime(
    mut runtime: Option<ResMut<ScriptFlowRuntime>>,
    exits: MessageReader<AppExit>,
) {
    if exits.is_empty() {
        return;
    }
    let Some(runtime) = runtime.as_mut() else {
        return;
    };
    runtime.shutdown();
}

/// Stops and joins the worker thread when the app exits so it does not outlive
/// the world.
fn shutdown_script_call_worker(
    mut worker: Option<ResMut<ScriptCallWorker>>,
    exits: MessageReader<AppExit>,
) {
    if exits.is_empty() {
        return;
    }
    let Some(worker) = worker.as_mut() else {
        return;
    };
    worker.shutdown();
}

/// Loads the compiled script and its global instance data. World-specific
/// script entry points run on world load, see [`ScriptManager::load_world`].
#[allow(clippy::cognitive_complexity)]
fn load_gothic_script_manager(output: ScriptOutputHandle) -> ScriptManager {
    let script_path = gothic_dat_path();
    let cached_wasm_path = wasm_cache_path("gothic.script.wasm");
    let mut script = ScriptManager::from_file_cached(&script_path, &cached_wasm_path, output);

    // Load the symbol table before any script runs, host calls made during
    // initialization already verify typed symbol ids
    info!("Load script symbol table");
    script.load_symbol_table();

    // Instance objects and their init bodies are created lazily by the world
    // entry points and the first script use of a definition symbol.
    // Initial values are seeded on npc spawn, do not replay them as changes.
    script.clear_npc_changes();
    script.clear_item_changes();

    script
}

/// Real texts of dialog lines loaded from Ou.bin, keyed by Ou.bin block name.
/// Script `AI_Output` references the blocks by the string literal passed to it.
#[derive(Resource, Default)]
pub struct DialogTexts {
    texts: HashMap<StringCanon, String>,
}

impl DialogTexts {
    pub fn get(&self, block_name: &StringCanon) -> Option<&String> {
        self.texts.get(block_name)
    }
}

fn load_dialog_texts() -> DialogTexts {
    let path = gothic2_dir() + "/_work/Data/Scripts/CONTENT/CUTSCENE/Ou.bin";
    let Some(bytes) = std::fs::read(&path).ok() else {
        error!("Failed to read cutscene library from {path}, dialog lines will miss real texts");
        return DialogTexts::default();
    };
    let read = Read::from_slice(&bytes).expect("failed to create reader for Ou.bin");
    let Some(library) = CutsceneLibrary::load_with_encoding(&read, TextEncoding::Windows1250)
    else {
        println!("Failed to load cutscene library from {path}, dialog lines will miss real texts");
        return DialogTexts::default();
    };

    let blocks = library.blocks();
    let mut texts = HashMap::with_capacity(blocks.len());
    for block in blocks {
        let Some(message) = block.message() else {
            continue;
        };
        texts.insert(StringCanon::new(block.name()), message.text());
    }

    DialogTexts { texts }
}
