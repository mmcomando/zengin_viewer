use super::*;

use dev_util::{ResidencyHandle, RoughPositionXZ, StreamingProxy};
use zengin_protocol::{SimControl, SimEffect};

use crate::script::protocol_bridge::{SimConnection, SimEffects};

use crate::{
    ResidencyBoost, ResidencyManagedMarker, ResidencyMovingMarker,
    resources::SKINNED_MESH_BOUNDS_MARGIN,
};

/// World load request; `world_name` is the path relative to the worlds
/// directory without the `.ZEN` extension (e.g. `NEWWORLD/NEWWORLD`).
pub struct SpawnWorld {
    pub world_name: String,
    /// World has no saved state, its one-time startup script entry points run.
    pub clean_spawn: bool,
    /// Player position to reuse instead of the default start location.
    pub player_transform: Option<Transform>,
    /// Vob name in `world_name` the player is placed at (level change).
    pub start_vob: Option<String>,
    /// Saved world state to restore. `None` for a normal spawn or a debug
    /// restart.
    pub restore: Option<Box<SaveGame>>,
}

/// World spawn requests waiting for the loading screen; drained by
/// [`spawn_world`].
#[derive(Resource, Default)]
pub struct PendingWorldSpawns(pub(crate) VecDeque<SpawnWorld>);

/// Player character spawn request; `transform` overrides the default start
/// location.
#[derive(Message)]
pub(crate) struct SpawnPlayer {
    pub(crate) transform: Option<Transform>,
}

/// World path of the most recently spawned world.
#[derive(Resource, Default)]
pub struct CurrentWorld(pub String);

/// Case-insensitive substring filters matched against an npc's script symbol
/// and display names. An empty list matches every npc.
#[derive(Resource, Default)]
pub struct NpcSpawnNameFilter(Vec<String>);

impl NpcSpawnNameFilter {
    pub fn add(&mut self, filters: &[String]) {
        self.0
            .extend(filters.iter().map(|filter| filter.to_lowercase()));
    }

    pub(super) fn allows(&self, symbol_name: &str, display_name: Option<&str>) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let symbol_name = symbol_name.to_lowercase();
        let display_name = display_name.map(str::to_lowercase);
        self.0.iter().any(|filter| {
            symbol_name.contains(filter)
                || display_name
                    .as_ref()
                    .is_some_and(|name| name.contains(filter))
        })
    }
}

/// Spawns the player character for every request, skipping duplicates.
pub(crate) fn spawn_player_entities(
    mut requests: MessageReader<SpawnPlayer>,
    mut commands: Commands,
    scripts: Res<ScriptResource>,
    players: Query<(), With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    let mut player_exists = players.iter().next().is_some();
    for request in requests.read() {
        if player_exists {
            warn!("Player character spawn requested, but the player already exists");
            continue;
        }
        let mut script = scripts.lock_script();
        spawn_player(&mut commands, &mut script, request.transform);
        player_exists = true;
        info!("Spawned the player character on request");
    }
}

/// Where a world load waits for the sim to run its entry points.
#[derive(Resource, Default)]
pub(crate) struct PendingWorldLoad(pub(crate) Option<PendingWorldLoadState>);

/// Parsed world data that is only inserted once the sim replies
/// [`SimEffect::WorldLoaded`]. The ZEN is parsed first because the script entry
/// points need the waypoints, and the waypoints need the item symbol ids.
pub(crate) struct PendingWorldLoadState {
    request: u64,
    world_name: String,
    player_transform: Option<Transform>,
    force_player_spawn: bool,
    spawn_default_player: bool,
    way_points: HashMap<String, Transform>,
    prototypes: VobPrototypes,
    spots: HashMap<String, Transform>,
    music_zones: MusicZones,
    waypoint_graph: WaypointGraph,
    /// Saved objects to spawn instead of the world prototypes.
    restore: Option<Vec<SavedObject>>,
}

/// Phase one of a world load: parse the ZEN and ask the sim to run the world
/// scripts. [`apply_world_loaded`] spawns the entities when it answers.
pub(crate) fn spawn_world(
    mut pending_spawns: ResMut<PendingWorldSpawns>,
    mut commands: Commands,
    vfs: Res<ZenginVfs>,
    item_ids: Res<ItemSymbolIds>,
    connection: Res<SimConnection>,
    mut pending_load: ResMut<PendingWorldLoad>,
    spawns: Res<WorldSpawnMessages>,
    options: Res<Options>,
    mut next_request: Local<u64>,
) {
    let _perf = perf_debug!();
    if pending_spawns.0.is_empty() {
        return;
    }
    // Scenario runs spawn the player character explicitly, an interactive
    // run gets it with the world.
    let spawn_default_player = !options.scenario_enabled();
    for SpawnWorld {
        world_name,
        clean_spawn,
        player_transform,
        start_vob,
        restore,
    } in std::mem::take(&mut pending_spawns.0)
    {
        let request = *next_request;
        *next_request += 1;
        begin_world_load_data(
            &world_name,
            clean_spawn,
            player_transform,
            start_vob.as_deref(),
            restore.as_deref(),
            spawn_default_player,
            request,
            &mut commands,
            &vfs,
            &item_ids.0,
            &connection,
            &spawns,
            &mut pending_load,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn begin_world_load_data(
    world_name: &str,
    clean_spawn: bool,
    player_transform: Option<Transform>,
    start_vob: Option<&str>,
    restore: Option<&SaveGame>,
    spawn_default_player: bool,
    request: u64,
    commands: &mut Commands,
    vfs: &ZenginVfs,
    item_ids: &HashMap<String, ItemSymbolId>,
    connection: &SimConnection,
    spawns: &WorldSpawnMessages,
    pending_load: &mut PendingWorldLoad,
) {
    commands.insert_resource(CurrentWorld(world_name.to_string()));
    let _span = info_span!("spawn_world").entered();
    println!("\n-----LOAD WORLD ZEN DATA-----\n");
    let world_path = format!("/_WORK/DATA/WORLDS/{world_name}.ZEN");
    let mut world_data = {
        let vfs = vfs.0.lock().unwrap();
        load_zengin_world_data(&vfs, &world_path, item_ids, spawns, true)
    };
    // Every spawnable vob was resolved while the ZEN was parsed. Loaded state
    // replaces the world-definition data of the same vob, then the initial
    // world is spawned from the prototypes, which stay available for later
    // respawns.
    let prototypes = VobPrototypes::new(
        std::mem::take(&mut world_data.prototypes),
        std::mem::take(&mut world_data.names),
    );
    // `zCTriggerWorldStart` events are fired once the world is in game, after
    // the movers they address exist. A restored world only fires the triggers
    // that are not limited to the first start.
    let world_start_triggers = world_data
        .world_start_triggers
        .drain(..)
        .filter(|trigger| clean_spawn || !trigger.fire_only_first_time)
        .map(|trigger| trigger.target)
        .collect();
    commands.insert_resource(PendingWorldStartTriggers(world_start_triggers));
    commands.insert_resource(ChangeLevelTriggers(std::mem::take(
        &mut world_data.change_level_triggers,
    )));
    // Keep waypoint positions around for runtime npc routine teleporting,
    // spots take precedence over way points (same lookup order as npc placement).
    let mut way_points = world_data.way_points.clone();
    for (name, tr) in &world_data.spots {
        way_points.insert(name.clone(), *tr);
    }
    // A level change names the vob the player appears at instead of a full
    // transform; spots and way points are keyed by their lowercase name.
    let force_player_spawn = start_vob.is_some();
    let player_transform = start_vob
        .and_then(|name| {
            let tr = way_points.get(&name.to_lowercase()).copied();
            if tr.is_none() {
                warn!("Start vob({name}) of world({world_name}) not found");
            }
            tr
        })
        .or(player_transform);
    if let (true, Some(tr)) = (force_player_spawn, player_transform) {
        info!(
            start_vob = start_vob.unwrap_or_default(),
            position = ?tr.translation,
            "Placing the player at the level start vob"
        );
    }
    // Same table for the script host (`Npc_GetDistToWP`), keys are lowercased.
    let restore_script = restore.map(|save| {
        ron::ser::to_string(&save.script).expect("serialize the script snapshot of a world load")
    });
    let control = SimControl::LoadWorld {
        request,
        name: world_name.to_string(),
        clean_spawn,
        restore: restore_script,
        way_points: way_points
            .iter()
            .map(|(name, tr)| (name.clone(), tr.translation))
            .collect(),
        mob_focus_names: prototypes.mob_focus_names(),
    };
    if connection.send_control(control).is_err() {
        warn!("sim control stream is closed, world({world_name}) cannot load");
    }

    pending_load.0 = Some(PendingWorldLoadState {
        request,
        world_name: world_name.to_string(),
        player_transform,
        force_player_spawn,
        spawn_default_player,
        way_points,
        prototypes,
        spots: std::mem::take(&mut world_data.spots),
        music_zones: MusicZones {
            zones: std::mem::take(&mut world_data.music_zones),
            default: world_data.default_music_zone.take(),
        },
        waypoint_graph: std::mem::take(&mut world_data.waypoint_graph),
        restore: restore.map(|save| save.objects.clone()),
    });
}

/// Phase two of a world load: the sim ran the world scripts, so spawn the
/// parsed entities and the player decision it answered with.
pub(crate) fn apply_world_loaded(
    mut effects: MessageReader<SimEffects>,
    mut commands: Commands,
    mut named_models: ResMut<NamedModels>,
    mut handles_map: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    vfs: Res<ZenginVfs>,
    spawns: Res<WorldSpawnMessages>,
    mut pending_load: ResMut<PendingWorldLoad>,
) {
    for effect in effects.read().flat_map(|batch| batch.0.iter()) {
        let SimEffect::WorldLoaded {
            request,
            has_player_instance,
            item_arrow_visual,
            mob_routines,
            item_visuals,
            mob_body_states,
            mob_focus_names,
        } = effect
        else {
            continue;
        };
        let Some(state) = pending_load.0.take() else {
            continue;
        };
        if state.request != *request {
            pending_load.0 = Some(state);
            continue;
        }
        let PendingWorldLoadState {
            world_name,
            player_transform,
            force_player_spawn,
            spawn_default_player,
            way_points,
            prototypes,
            spots,
            music_zones,
            waypoint_graph,
            restore,
            ..
        } = state;

        commands.insert_resource(WayPoints { points: way_points });
        commands.insert_resource(Spots(spots));
        commands.insert_resource(music_zones);
        commands.insert_resource(crate::mobs::MobSchedule(mob_routines.clone()));
        commands.insert_resource(ItemTypeVisuals {
            by_name: item_visuals
                .iter()
                .map(|item| (item.name.clone(), item.object))
                .collect(),
            by_object: item_visuals
                .iter()
                .map(|item| (item.object, item.visual.clone()))
                .collect(),
        });
        commands.insert_resource(crate::npc_actions::MobBodyStates(
            mob_body_states
                .iter()
                .map(|body| (body.scheme.clone(), body.state))
                .collect(),
        ));
        commands.insert_resource(MobFocusNames(mob_focus_names.iter().cloned().collect()));
        spawn_waypoint_entities(&mut commands, &waypoint_graph);
        commands.insert_resource(waypoint_graph);

        // Handles of models referenced by name in code, resolved once with the
        // loaded scripts. `None` models are skipped at use time.
        named_models.item_arrow = item_arrow_visual
            .as_deref()
            .and_then(|visual| mesh_model_path(&vfs, visual))
            .map(|path| handles_map.get_model_handle(&asset_server, &path, None));
        if named_models.item_arrow.is_none() {
            warn!("No ITRW_ARROW item instance found, arrows will have no visual");
        }

        println!("\n----CREATE ENGINE ENTITIES------\n");
        // Scenarios spawn the player character explicitly with
        // `ZenginSpawnPlayerCharacter`. A clean spawn gets its player here, a
        // restored world gets the player object from the save.
        let spawn_player_entity = (spawn_default_player || player_transform.is_some())
            && (force_player_spawn || !has_player_instance);
        if let Some(objects) = restore {
            for object in objects {
                if object.player.is_some() && !spawn_player_entity {
                    continue;
                }
                spawns.objects.send(SpawnFromSavedObject {
                    object,
                    residency: None,
                });
            }
        } else {
            for object in prototypes.values().filter_map(saved_object_from_prototype) {
                spawns.objects.send(SpawnFromSavedObject {
                    object,
                    residency: None,
                });
            }
            if spawn_player_entity {
                spawns.objects.send(SpawnFromSavedObject {
                    object: SavedObjectBuilder::new(
                        player_transform.unwrap_or_else(default_player_transform),
                    )
                    .player()
                    .build(),
                    residency: None,
                });
            }
        }
        commands.insert_resource(prototypes);
        info!("World {world_name} scripts loaded, spawning its entities");
    }
}

/// Loads only the spawn prototypes of `world`, without spawning its entities or
/// touching the scenario waypoints/spots.
pub fn load_world_prototypes(world: &mut World, world_name: &str) {
    let world_path = format!("/_WORK/DATA/WORLDS/{world_name}.ZEN");
    let data = {
        let (Some(vfs), Some(item_ids), Some(spawns)) = (
            world.get_resource::<ZenginVfs>(),
            world.get_resource::<ItemSymbolIds>(),
            world.get_resource::<WorldSpawnMessages>(),
        ) else {
            warn!("World prototype load requested before the game script or vfs is ready");
            return;
        };
        let vfs = vfs.0.lock().unwrap();
        load_zengin_world_data(&vfs, &world_path, &item_ids.0, spawns, false)
    };
    world.insert_resource(VobPrototypes::new(data.prototypes, data.names));
    info!("Loaded the world prototypes of {world_name}");
}

/// Turns a world prototype into the spawn descriptor a fresh world sends to
/// [`spawn_from_saved_objects`].
pub(super) fn saved_object_from_prototype(prototype: &VobPrototype) -> Option<SavedObject> {
    let object = match prototype {
        VobPrototype::Static(spawn) => SavedObjectBuilder::new(spawn.tr)
            .mob_base(spawn.vob_id)
            .static_object()
            .build(),
        VobPrototype::Mover(spawn) => SavedObjectBuilder::new(spawn.tr)
            .mob_base(spawn.vob_id)
            .static_object()
            .build(),
        VobPrototype::Mob(spawn) => {
            let mut builder = SavedObjectBuilder::new(spawn.tr).mob_base(spawn.base.vob_id);
            if let MobSpawnKind::Container(container) = &spawn.kind {
                builder = builder.chest(SavedChest {
                    locked: container.locked,
                    items: container.items.clone(),
                    cracked: container.cracked,
                });
            }
            builder.build()
        }
        VobPrototype::Item(spawn) => {
            let Some(transform) = spawn.transform else {
                warn!(
                    "Item prototype item({}) has no transform",
                    spawn.instance_id.value()
                );
                return None;
            };
            SavedObjectBuilder::new(transform)
                .item(spawn.instance_id)
                .build()
        }
    };
    Some(object)
}

/// Start position of the player when a world spawn has no explicit one.
fn default_player_transform() -> Transform {
    Transform::from_xyz(-97.0, 5.0, -7.0)
}

pub(crate) fn spawn_from_saved_objects(
    mut requests: MessageReader<SpawnFromSavedObject>,
    way_points: Res<WayPoints>,
    spots: Res<Spots>,
    prototypes: Res<VobPrototypes>,
    spawns: Res<WorldSpawnMessages>,
    mut spawn_npc: MessageWriter<SpawnNpc>,
    mut player_spawn: MessageWriter<SpawnPlayer>,
) {
    let _perf = perf_debug!();
    for request in requests.read() {
        let object = &request.object;
        if object.player.is_some() {
            let Some(transform) = saved_object_transform(object, &way_points, &spots) else {
                continue;
            };
            player_spawn.write(SpawnPlayer {
                transform: Some(transform),
            });
            continue;
        }
        if let Some(npc) = &object.npc {
            spawn_npc.write(npc_spawn_request(npc, object, request.residency));
        }
        if object.item.is_none() && object.mob_base.is_none() {
            continue;
        }
        let Some(transform) = saved_object_transform(object, &way_points, &spots) else {
            continue;
        };
        if let Some(item) = &object.item {
            spawns.items.send(SpawnItem {
                instance_id: item.instance_id,
                transform: Some(transform),
                residency: request.residency,
            });
        }
        let Some(mob_base) = &object.mob_base else {
            continue;
        };
        let Some(prototype) = prototypes.get(mob_base.vob_id) else {
            warn!("No vob prototype for saved object vob({})", mob_base.vob_id);
            continue;
        };
        send_saved_prototype(
            &spawns,
            prototype,
            object.chest.as_ref(),
            transform,
            request.residency,
        );
    }
}

/// An npc spawn keeps the place name so `spawn_npc_entities` can apply the
/// routine waypoint, ground offset and model scale.
fn npc_spawn_request(
    npc: &SavedNpc,
    object: &SavedObject,
    residency: Option<ResidencyHandle>,
) -> SpawnNpc {
    let place = object
        .spawn_at_place
        .as_ref()
        .map(|place| place.place.clone());
    let exact = place.is_none();
    SpawnNpc {
        instance_id: npc.instance_id,
        location_name: place,
        transform: exact.then_some(object.transform),
        exact_transform: exact,
        overlay: object
            .overlay
            .as_ref()
            .and_then(|overlay| overlay.0.clone()),
        residency,
    }
}

/// Placement of a saved object: the named waypoint/spot when present, otherwise
/// its stored transform.
pub(super) fn saved_object_transform(
    object: &SavedObject,
    way_points: &WayPoints,
    spots: &Spots,
) -> Option<Transform> {
    let Some(place) = &object.spawn_at_place else {
        return Some(object.transform);
    };
    let transform = way_points
        .points
        .get(place.place.as_str())
        .or_else(|| spots.0.get(place.place.as_str()));
    let Some(transform) = transform else {
        warn!("No waypoint or spot({}) for saved object", place.place);
        return None;
    };
    Some(*transform)
}

/// Sends the prototype spawn message at `transform`, applying saved container
/// state to the mutable part of a container prototype.
pub(super) fn send_saved_prototype(
    spawns: &WorldSpawnMessages,
    prototype: &VobPrototype,
    chest: Option<&SavedChest>,
    transform: Transform,
    residency: Option<ResidencyHandle>,
) {
    match prototype {
        VobPrototype::Static(spawn) => {
            let mut spawn = spawn.clone();
            spawn.tr = transform;
            spawn.residency = residency;
            spawns.static_models.send(spawn);
        }
        VobPrototype::Mover(spawn) => {
            let mut spawn = spawn.clone();
            spawn.tr = transform;
            spawns.movers.send(spawn);
        }
        VobPrototype::Item(spawn) => {
            let mut spawn = spawn.clone();
            spawn.transform = Some(transform);
            spawn.residency = residency;
            spawns.items.send(spawn);
        }
        VobPrototype::Mob(spawn) => {
            let mut mob = spawn.clone();
            mob.tr = transform;
            mob.residency = residency;
            if let (Some(chest), MobSpawnKind::Container(container)) = (chest, &mut mob.kind) {
                container.items.clone_from(&chest.items);
                container.locked = chest.locked;
                container.cracked = chest.cracked;
            }
            spawns.mobs.send(mob);
        }
    }
}

/// The spawned player's origin is the model root (feet) and its capsule
/// collider is offset up by [`PLAYER_MODEL_ROOT_TO_CAPSULE_CENTER`].
///
/// The player is the `PC_HERO` instance, the `hero` instance global has no data
/// of its own (its stats come from `PC_HERO`).
fn spawn_player(
    commands: &mut Commands,
    gothic_script: &mut ScriptManager,
    transform: Option<Transform>,
) {
    let player_instance = gothic_script
        .symbol_object("pc_hero")
        .expect("player instance pc_hero should be a valid instance symbol");
    gothic_script.set_player_instance(player_instance);
    let Some(handle) = gothic_script.npc_handle(player_instance) else {
        warn!(
            "No npc handle for player instance({}), player visual skipped",
            player_instance.value()
        );
        return;
    };
    let talent_overlay = crate::script::bridge::talent_overlay_for_handle(&handle);

    let capsule_center = Vec3::Y * PLAYER_MODEL_ROOT_TO_CAPSULE_CENTER;
    commands.spawn((
        Name::new("PC_HERO"),
        Visibility::default(),
        CharacterController,
        CharacterMovementSettings::default(),
        CharacterCollisions::default(),
        GroundDetection {
            max_angle: PI / 3.0,
            max_distance: 0.2,
        },
        Collider::compound(vec![(
            capsule_center,
            Quat::IDENTITY,
            Collider::capsule(0.3, 1.2),
        )]),
        TransformInterpolation,
        transform.unwrap_or_else(default_player_transform),
        PlayerCharacter,
        GameNpc::new(handle.instance_id()),
        PlayerMeleeCombo::default(),
        talent_overlay,
        NpcModel {
            hierarchy: Some("zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS.MDH".to_string()),
            body_model: "zengin://_WORK/DATA/ANIMS/_COMPILED/HUM_BODY_NAKED0.MDM".to_string(),
            body_texture: Some(
                "zengin://_WORK/DATA/TEXTURES/_COMPILED/HUM_BODY_NAKED_V9_C0-C.TEX".to_string(),
            ),
            head_model: Some("zengin://_WORK/DATA/ANIMS/_COMPILED/HUM_HEAD_PONY.MMB".to_string()),
            head_texture: Some(
                "zengin://_WORK/DATA/TEXTURES/_COMPILED/HUM_HEAD_V18_C0-C.TEX".to_string(),
            ),
            // armor_model: None,
            // armor_model: Some("zengin://_WORK/DATA/ANIMS/_COMPILED/ARMOR_SLD_H.MDL".to_string()),
            // armor_model: Some("zengin://_WORK/DATA/ANIMS/_COMPILED/ARMOR_PAL_H.MDM".to_string()),
            stand_animation: Some("S_RUN".to_string()),
            animation_scheme: Some("HUMANS".to_string()),
            model_fatness: None,
        },
        NpcAnimations { animation: None },
    ));
}

/// Data needed to spawn one npc entity, extracted from the script state in a
/// single lock.
struct NpcSpawnScript {
    /// Script symbol name, matched by [`NpcSpawnNameFilter`].
    symbol_name: String,
    /// Localized display name, matched by [`NpcSpawnNameFilter`].
    display_name: Option<String>,
    /// Display name with the guest `get-name` fallback, drawn by selection.
    spawn_name: String,
    handle: NpcHandle,
    body_model: String,
    body_texture: Option<String>,
    head_model: Option<String>,
    face_texture: Option<String>,
    hierarchy: Option<String>,
    model_scale: Option<Vec3>,
    model_fatness: Option<f32>,
    /// Active routine entry at spawn time; its waypoint takes precedence over
    /// the spawn location.
    routine_entry: Option<zengin_sim::state::RoutineEntry>,
    /// Full routine schedule mirrored for the minute-change updater.
    routine_schedule: Vec<zengin_sim::state::RoutineEntry>,
    /// Script combat/perception values mirrored for ECS systems.
    script_stats: NpcScriptStats,
    location_name: Option<StringCanon>,
}

fn npc_spawn_script_data(
    scripts: &ScriptResource,
    spawn: &SpawnNpc,
    minutes_of_day: u32,
) -> Option<NpcSpawnScript> {
    let mut script = scripts.lock_script();
    script.ensure_object_initialized(spawn.instance_id);
    // The npc init may have created its armor/weapon item objects; run their
    // queued init bodies so their runtime mirrors (visuals) are ready.
    script.drain_instance_inits();
    let symbol_name = script
        .instance_symbol_name(spawn.instance_id)
        .unwrap_or_default();
    let display_name = script.npc_display_name(spawn.instance_id);
    let spawn_name = display_name
        .clone()
        .unwrap_or_else(|| script.call_get_name_instance(spawn.instance_id));
    let location_name = spawn.location_name.as_deref().map(StringCanon::new);
    let handle = script.npc_handle(spawn.instance_id)?;
    script.ensure_npc_routine(spawn.instance_id);
    let spawn_data = {
        let state = script.get_loaded_state();
        let key = crate::script::symbol_id::NpcObjectId::from_instance(spawn.instance_id)?;
        let instance = state.npc_instances.get(&key)?;
        let instance = instance
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let typed = script
            .store
            .data()
            .typed
            .npc(spawn.instance_id.value().cast_unsigned());
        let (fight_tactic, senses_range) =
            typed.map_or((0, 0.0), |npc| (npc.fight_tactic, npc.senses_range as f32));
        NpcSpawnScript {
            symbol_name,
            display_name,
            spawn_name,
            handle,
            script_stats: NpcScriptStats {
                fight_tactic,
                senses_range,
            },
            body_model: instance.visual.body_model.clone(),
            body_texture: instance.visual.body_texture.clone(),
            head_model: instance.visual.head_model.clone(),
            face_texture: instance.visual.face_texture.clone(),
            hierarchy: instance.visual.hierarchy.clone(),
            model_scale: instance.visual.model_scale,
            model_fatness: instance.visual.model_fatness,
            routine_entry: instance.get_routine_entry(minutes_of_day).cloned(),
            routine_schedule: instance.routine.entries.clone(),
            location_name,
        }
    };
    Some(spawn_data)
}

/// NPC are heavy on CPU so make them spawn closer, static objects can be visible from far away
const NPC_RESIDENCY_BOOST: f32 = 0.75;

/// Spawns a full npc entity for every requested npc, resolving its placement
/// from the routine/spawn location and its visuals from the script state and
/// the shared vfs.
#[allow(clippy::cognitive_complexity)]
pub(crate) fn spawn_npc_entities(
    mut spawns: MessageReader<SpawnNpc>,
    mut commands: Commands,
    gothic_scripts: Res<ScriptResource>,
    vfs: Res<ZenginVfs>,
    way_points: Res<WayPoints>,
    spots: Res<Spots>,
    game_time: Res<GameTime>,
    npc_filter: Res<NpcSpawnNameFilter>,
    position_filter: Res<SpawnPositionFilter>,
) {
    let _perf = perf_debug!();
    for spawn in spawns.read() {
        let Some(script) = npc_spawn_script_data(&gothic_scripts, spawn, game_time.hour() * 60)
        else {
            warn!("No instance state for npc({}) spawn", spawn.instance_id);
            continue;
        };

        if !npc_filter.allows(&script.symbol_name, script.display_name.as_deref()) {
            debug!(
                "Skipping npc({}) {} spawn, filtered by name",
                spawn.instance_id, script.symbol_name
            );
            continue;
        }

        let mut transform = if let Some(tr) = spawn.transform {
            tr
        } else {
            // Routine waypoint takes precedence over the spawn location,
            // spots take precedence over way points
            let name = script
                .routine_entry
                .as_ref()
                .map(|entry| entry.way_point.clone())
                .or(script.location_name)
                .unwrap_or_default();
            let tr = way_points
                .points
                .get(name.as_str())
                .or_else(|| spots.0.get(name.as_str()));
            let Some(tr) = tr else {
                warn!(
                    "No location found for npc({}) on({})",
                    spawn.instance_id, name
                );
                continue;
            };
            *tr
        };
        // Place the visual on the ground, matching the engine placement. A
        // restore spawn uses the saved transform verbatim.
        if !spawn.exact_transform {
            transform.translation.y -= 0.5;
            if let Some(scale) = script.model_scale {
                transform.scale = scale;
            }
        }
        if !position_filter.allows(transform.translation) {
            debug!(
                "Skipping npc({}) {} spawn, outside the spawn position filter",
                spawn.instance_id, script.symbol_name
            );
            continue;
        }

        let Some(body_model) = mesh_body_path(&vfs, &script.body_model) else {
            warn!(
                "No mesh for npc({}) body model({})",
                spawn.instance_id, script.body_model
            );
            continue;
        };
        let head_model = script.head_model.as_deref().and_then(|name| {
            let path = mesh_model_path(&vfs, name);
            if path.is_none() {
                warn!(
                    "No mesh for npc({}) head model({})",
                    spawn.instance_id, name
                );
            }
            path
        });
        let hierarchy = script.hierarchy.as_deref().and_then(|name| {
            let path = mesh_model_path(&vfs, name);
            if path.is_none() {
                warn!("No mesh for npc({}) hierarchy({})", spawn.instance_id, name);
            }
            path
        });

        // Animations of an npc live in the scheme of its visual (`.mds`), the
        // body mesh name is unrelated, e.g. the wolf visual `Wolf.mds` uses
        // `WOLF-*.MAN` while its body mesh is `Wol_Body`.
        let animation_scheme = script.hierarchy.as_deref().map(normalize_mesh_name);
        let stand_animation = animation_scheme
            .as_deref()
            .and_then(|scheme| resolve_stand_animation(&vfs, scheme));

        let npc_name = if script.symbol_name.is_empty() {
            spawn.instance_id.to_string()
        } else {
            script.symbol_name.clone()
        };
        let mut entity = commands.spawn((
            Name::new(npc_name),
            DisplayName(script.spawn_name.clone()),
            Visibility::default(),
            GameNpc::new(script.handle.instance_id()),
            ResidencyManagedMarker,
            ResidencyMovingMarker,
            //
            ResidencyBoost(1.0 / SKINNED_MESH_BOUNDS_MARGIN * NPC_RESIDENCY_BOOST),
            NpcModel {
                hierarchy,
                body_model,
                body_texture: script.body_texture.as_deref().map(get_full_texture_path),
                head_model,
                head_texture: script.face_texture.as_deref().map(get_full_texture_path),
                animation_scheme,
                stand_animation,
                model_fatness: script.model_fatness,
            },
            NpcAnimations::default(),
            transform,
        ));
        if let Some(handle) = spawn.residency {
            entity.insert((
                StreamingProxy::new(handle),
                RoughPositionXZ::from_world(transform.translation),
            ));
        }
        if let Some(entry) = script.routine_entry {
            entity.insert(RoutineEntry(entry));
        }
        entity.insert(NpcRoutineSchedule(script.routine_schedule));
        entity.insert(script.script_stats);
        if let Some(overlay) = &spawn.overlay {
            entity.insert(NpcOverlay(Some(overlay.clone())));
        }
    }
}

/// Item spawns waiting for the sim to resolve their script data.
#[derive(Resource, Default)]
pub(crate) struct PendingItemSpawns(pub(crate) HashMap<u64, Vec<SpawnItem>>);

/// Sends the script data request for every queued item spawn.
pub(crate) fn request_item_spawns(
    mut spawns: MessageReader<SpawnItem>,
    connection: Res<SimConnection>,
    mut pending: ResMut<PendingItemSpawns>,
    mut next_request: Local<u64>,
) {
    let _perf = perf_debug!();
    let queued: Vec<SpawnItem> = spawns.read().cloned().collect();
    if queued.is_empty() {
        return;
    }
    let request = *next_request;
    *next_request += 1;
    let instances = queued.iter().map(|spawn| spawn.instance_id).collect();
    if connection
        .send_control(SimControl::ResolveItemSpawns { request, instances })
        .is_err()
    {
        warn!("sim control stream is closed, item spawns dropped");
        return;
    }
    pending.0.insert(request, queued);
}

/// Spawns an item entity from the sim-resolved spawn data.
#[allow(clippy::cognitive_complexity)]
pub(crate) fn spawn_item_entities(
    mut effects: MessageReader<SimEffects>,
    mut pending: ResMut<PendingItemSpawns>,
    mut handles_map: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    vfs: Res<ZenginVfs>,
    position_filter: Res<SpawnPositionFilter>,
    mut commands: Commands,
) {
    let _perf = perf_debug!();
    for batch in effects.read() {
        for effect in &batch.0 {
            let SimEffect::ItemSpawnData { request, items } = effect else {
                continue;
            };
            let Some(queued) = pending.0.remove(request) else {
                continue;
            };
            for spawn in queued {
                let Some(facts) = items
                    .iter()
                    .find(|item| item.requested == spawn.instance_id)
                else {
                    warn!("No item spawn data for item({})", spawn.instance_id);
                    continue;
                };
                let Some(waypoint_tr) = spawn.transform else {
                    continue;
                };
                if !position_filter.allows(waypoint_tr.translation) {
                    debug!(
                        "Skipping item({}) spawn, outside the spawn position filter",
                        spawn.instance_id
                    );
                    continue;
                }
                let Some(model) = mesh_model_path(&vfs, &facts.visual) else {
                    warn_once!("No mesh path for item({})", spawn.instance_id);
                    continue;
                };
                let model_handle = handles_map.get_model_handle(&asset_server, &model, None);
                let Some(object_id) = crate::ItemObjectId::from_instance(facts.object) else {
                    warn!("No object id for item({})", spawn.instance_id);
                    continue;
                };
                let mut entity = commands.spawn((
                    Name::new(facts.name.clone()),
                    DisplayName(facts.display_name.clone()),
                    ResidencyManagedMarker,
                    ZenGinModelComponent {
                        model_handle,
                        ..default()
                    },
                    Visibility::default(),
                    waypoint_tr,
                    GameItem::new(object_id),
                ));
                if let Some(handle) = spawn.residency {
                    entity.insert((
                        StreamingProxy::new(handle),
                        RoughPositionXZ::from_world(waypoint_tr.translation),
                    ));
                }
            }
        }
    }
}
