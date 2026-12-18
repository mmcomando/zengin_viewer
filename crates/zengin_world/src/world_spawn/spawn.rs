use super::*;

use bevy::light::NotShadowCaster;
use bevy::render::render_resource::Face;
use dev_util::{
    ObjectLoadingMarker, ResidencyHandle, ResidencyManager, RoughPositionXZ, StreamingProxy,
    ViewpointPosition, test_log,
};
use zengin_protocol::{SimControl, SimEffect};

use crate::gameplay::residency::{
    LoadSpawnViewpoint, RegisteredSpawn, ResidencyCache, ResidencySpawnParams,
    abort_registered_spawn, register_saved_object,
};
use crate::movers::MoverManager;
use crate::save::format::SavedMoverState;
use crate::sim_bridge::{SimConnection, SimEffects};

use crate::{
    ResidencyBoost, ResidencyMovingMarker, WorldVisualId, resources::SKINNED_MESH_BOUNDS_MARGIN,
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

/// Spawns the player character from the sim-resolved spawn data.
pub(crate) fn spawn_player_entities(
    mut effects: MessageReader<SimEffects>,
    mut pending: ResMut<PendingPlayerSpawns>,
    mut commands: Commands,
) {
    let _perf = perf_debug!();
    for batch in effects.read() {
        for effect in &batch.0 {
            let SimEffect::PlayerSpawnData { request, player } = effect else {
                continue;
            };
            let Some(transform) = pending.0.remove(request) else {
                continue;
            };
            let Some(player) = player else {
                warn!("No npc handle for player instance, player visual skipped");
                continue;
            };
            spawn_player(&mut commands, player, transform);
            info!("Spawned the player character on request");
        }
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
    area_triggers: Vec<crate::common::AreaTrigger>,
    fog_zones: Vec<crate::common::FogZone>,
    default_fog_zone: Option<crate::common::FogZone>,
    touch_damage: Vec<crate::common::TouchDamageArea>,
    earthquakes: Vec<crate::common::EarthquakeArea>,
    ambient_sounds: Vec<crate::common::AmbientSound>,
    decals: Vec<crate::common::Decal>,
    particle_effects: Vec<crate::common::ParticleEffectSpawn>,
    pfx_controllers: Vec<crate::common::PfxControllerSpawn>,
    /// Saved objects to spawn instead of the world prototypes.
    restore: Option<Vec<SavedObject>>,
    restore_movers: Vec<SavedMoverState>,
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
    let restore_script = restore.map(|save| save.script.clone());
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
        area_triggers: std::mem::take(&mut world_data.area_triggers),
        fog_zones: std::mem::take(&mut world_data.fog_zones),
        default_fog_zone: world_data.default_fog_zone.take(),
        touch_damage: std::mem::take(&mut world_data.touch_damage),
        earthquakes: std::mem::take(&mut world_data.earthquakes),
        ambient_sounds: std::mem::take(&mut world_data.ambient_sounds),
        decals: std::mem::take(&mut world_data.decals),
        particle_effects: std::mem::take(&mut world_data.particle_effects),
        pfx_controllers: std::mem::take(&mut world_data.pfx_controllers),
        restore: restore.map(|save| save.objects.clone()),
        restore_movers: restore.map_or_else(Vec::new, |save| save.movers.clone()),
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
    cameras: Query<&Transform, With<Camera3d>>,
    spawns: Res<WorldSpawnMessages>,
    mut load_viewpoint: ResMut<LoadSpawnViewpoint>,
    mut visual_templates: ResMut<WorldVisualTemplates>,
    mut pending_load: ResMut<PendingWorldLoad>,
    mut movers: ResMut<MoverManager>,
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
            area_triggers,
            fog_zones,
            default_fog_zone,
            touch_damage,
            earthquakes,
            ambient_sounds,
            decals,
            particle_effects,
            pfx_controllers,
            restore,
            restore_movers,
            ..
        } = state;

        movers.load_world(&prototypes, &restore_movers);
        let spawn_origin = player_transform
            .or_else(|| spawn_default_player.then(default_player_transform))
            .map(|transform| transform.translation)
            .or_else(|| cameras.iter().next().map(|transform| transform.translation));
        *load_viewpoint = LoadSpawnViewpoint::Load {
            origin: spawn_origin.map(ViewpointPosition::from_world),
        };
        let way_points = WayPoints { points: way_points };
        let spots = Spots(spots);
        commands.insert_resource(music_zones);
        crate::areas::spawn_triggers(&mut commands, area_triggers);
        crate::audio::spawn_ambient_sounds(&mut commands, ambient_sounds);
        queue_world_visuals(
            &spawns,
            &mut visual_templates,
            decals,
            particle_effects,
            pfx_controllers,
        );
        for (order, zone) in fog_zones.into_iter().enumerate() {
            commands.spawn((
                crate::WorldEntityMarker,
                crate::areas::FogZoneVolume { zone, order },
            ));
        }
        commands.insert_resource(crate::areas::DefaultFogZone(default_fog_zone));
        crate::areas::spawn_touch_damage(&mut commands, touch_damage);
        crate::areas::spawn_earthquakes(&mut commands, earthquakes);
        crate::world_spawn::publish_world_facts(
            &mut commands,
            mob_routines,
            item_visuals,
            mob_body_states,
        );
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
                if object.player.is_some() {
                    if spawn_player_entity {
                        spawns.objects.send(SpawnFromSavedObject {
                            object,
                            residency: None,
                        });
                    }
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
        commands.insert_resource(way_points);
        commands.insert_resource(spots);
        commands.insert_resource(prototypes);
        test_log!("World {world_name} scripts loaded, spawning its entities");
    }
}

fn queue_world_visuals(
    spawns: &WorldSpawnMessages,
    templates: &mut WorldVisualTemplates,
    decals: Vec<crate::common::Decal>,
    particle_effects: Vec<crate::common::ParticleEffectSpawn>,
    pfx_controllers: Vec<crate::common::PfxControllerSpawn>,
) {
    for decal in decals {
        queue_world_visual(spawns, templates, WorldVisual::Decal(decal));
    }
    for spawn in particle_effects {
        queue_world_visual(spawns, templates, WorldVisual::ParticleEffect(spawn));
    }
    for spawn in pfx_controllers {
        queue_world_visual(spawns, templates, WorldVisual::PfxController(spawn));
    }
}

fn queue_world_visual(
    spawns: &WorldSpawnMessages,
    templates: &mut WorldVisualTemplates,
    visual: WorldVisual,
) {
    let id = templates.add(visual);
    spawns.objects.send(SpawnFromSavedObject {
        object: SavedObjectBuilder::new(Transform::IDENTITY)
            .visual_id(id)
            .build(),
        residency: None,
    });
}

/// Loads only the spawn prototypes of `world`, without spawning its entities or
/// touching the scenario waypoints/spots.
/// Spawns one `zCDecal` quad; `None` when its texture is missing.
pub(crate) fn spawn_decal(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    visual_assets: &mut WorldVisualAssets,
    asset_server: &AssetServer,
    vfs: &ZenginVfs,
    decal: &crate::common::Decal,
) -> Option<Entity> {
    let Some(texture) = crate::resolve_texture_asset(vfs, &decal.texture) else {
        warn!("Decal texture({}) not found", decal.texture);
        return None;
    };
    let material = visual_assets.decal_material(
        materials,
        DecalMaterialKey {
            texture: texture.clone(),
            alpha_bits: decal.alpha.to_bits(),
            alpha_func: decal.alpha_func,
            two_sided: decal.two_sided,
        },
        || {
            decal_material(
                asset_server.load(texture),
                decal.alpha,
                decal.alpha_func,
                decal.two_sided,
            )
        },
    );
    let mesh = visual_assets.decal_mesh(meshes, decal.dimension);
    // Nudge the quad off the world surface along its normal to avoid
    // z-fighting.
    let normal = decal.rotation * Vec3::Z;
    Some(
        commands
            .spawn((
                crate::DecalMarker,
                Mesh3d(mesh),
                MeshMaterial3d(material),
                NotShadowCaster,
                Visibility::default(),
                Transform::from_translation(decal.position + normal * 0.01)
                    .with_rotation(decal.rotation),
            ))
            .id(),
    )
}

/// Builds the material for a decal quad.
///
/// Additive decals go through an emissive texture on a lit material: Bevy's
/// unlit path outputs `base_color * texture`, which is dark for an additive
/// flare texture, while emissive is added on top of lighting and blends
/// additively. Specular is disabled so the quad itself never shows as a slab.
fn decal_material(
    texture: Handle<Image>,
    alpha: f32,
    alpha_func: zen_kit_rs::misc::AlphaFunction,
    two_sided: bool,
) -> StandardMaterial {
    let alpha_mode = decal_alpha_mode(alpha_func);
    let additive = matches!(alpha_mode, AlphaMode::Add);
    StandardMaterial {
        base_color: if additive {
            Color::BLACK
        } else {
            Color::srgba(1.0, 1.0, 1.0, alpha)
        },
        base_color_texture: (!additive).then(|| texture.clone()),
        emissive: if additive {
            LinearRgba::rgb(alpha, alpha, alpha)
        } else {
            LinearRgba::BLACK
        },
        emissive_texture: additive.then_some(texture),
        alpha_mode,
        unlit: !additive,
        cull_mode: (!two_sided).then_some(Face::Back),
        reflectance: 0.0,
        perceptual_roughness: 1.0,
        ..default()
    }
}

/// Maps the decal's authored blend function to Bevy's material alpha mode.
///
/// `SUBTRACT` has no Bevy equivalent and is rendered additively, matching the
/// engine's fallback; `NONE`/`DEFAULT` use an alpha test so the texture's
/// transparent pixels stay cut out.
fn decal_alpha_mode(func: zen_kit_rs::misc::AlphaFunction) -> AlphaMode {
    use zen_kit_rs::misc::AlphaFunction;
    match func {
        AlphaFunction::BLEND => AlphaMode::Blend,
        AlphaFunction::ADD | AlphaFunction::SUBTRACT => AlphaMode::Add,
        AlphaFunction::MULTIPLY | AlphaFunction::MULTIPLY_ALT => AlphaMode::Multiply,
        AlphaFunction::NONE | AlphaFunction::DEFAULT => AlphaMode::Mask(0.5),
    }
}

/// Spawns one decal from a replay/debug request. `alpha_func` accepts the
/// Gothic blend names (`blend`, `add`, `multiply`, `multiply_alt`, `subtract`,
/// `none`, `default`).
pub fn spawn_debug_decal(
    world: &mut World,
    texture: String,
    translation: Vec3,
    rotation: Quat,
    dimension: Vec2,
    alpha_func: &str,
) {
    let Some(alpha_func) = parse_alpha_function(alpha_func) else {
        warn!("Unknown decal alpha function({alpha_func})");
        return;
    };
    let Some(vfs) = world.get_resource::<crate::ZenginVfs>().cloned() else {
        return;
    };
    let Some(path) = crate::resolve_texture_asset(&vfs, &texture) else {
        warn!("Decal texture({texture}) not found");
        return;
    };
    let asset_server = world.resource::<AssetServer>().clone();
    let mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(dimension.x, dimension.y));
    let texture = asset_server.load(path);
    let material = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(decal_material(texture, 1.0, alpha_func, true));
    let normal = rotation * Vec3::Z;
    world.spawn((
        crate::DecalMarker,
        Mesh3d(mesh),
        MeshMaterial3d(material),
        NotShadowCaster,
        Visibility::default(),
        Transform::from_translation(translation + normal * 0.01).with_rotation(rotation),
    ));
}

fn parse_alpha_function(value: &str) -> Option<zen_kit_rs::misc::AlphaFunction> {
    use zen_kit_rs::misc::AlphaFunction;
    Some(match value.to_ascii_lowercase().as_str() {
        "blend" => AlphaFunction::BLEND,
        "add" => AlphaFunction::ADD,
        "subtract" => AlphaFunction::SUBTRACT,
        "multiply" => AlphaFunction::MULTIPLY,
        "multiply_alt" => AlphaFunction::MULTIPLY_ALT,
        "none" => AlphaFunction::NONE,
        "default" => AlphaFunction::DEFAULT,
        _ => return None,
    })
}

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

fn registration_viewpoint(
    load_viewpoint: &LoadSpawnViewpoint,
    viewpoint: &ViewpointPosition,
) -> Option<RoughPositionXZ> {
    match load_viewpoint {
        LoadSpawnViewpoint::Load { origin } => origin.map(|viewpoint| viewpoint.0),
        LoadSpawnViewpoint::Current => Some(viewpoint.0),
    }
}

fn prototype_residency_radius(prototype: &VobPrototype) -> f32 {
    match prototype {
        VobPrototype::Static(spawn) => spawn.radius,
        VobPrototype::Mob(spawn) => spawn.radius,
        VobPrototype::Item(_) => ITEM_RESIDENCY_RADIUS,
        VobPrototype::Mover(spawn) => spawn.radius,
    }
}

fn valid_pre_spawn_radius(radius: f32) -> f32 {
    if radius.is_finite() && radius > 0.0 {
        return radius;
    }
    warn_once!(
        "Invalid pre-spawn residency radius {radius}, assuming {RESIDENCY_FALLBACK_RADIUS}m"
    );
    RESIDENCY_FALLBACK_RADIUS
}

fn valid_pre_spawn_boost(boost: f32) -> f32 {
    if boost.is_finite() && boost > 0.0 {
        return boost;
    }
    warn_once!("Invalid pre-spawn residency boost {boost}, assuming 1.0");
    1.0
}

struct SavedObjectSpawnContext<'a> {
    way_points: &'a WayPoints,
    spots: &'a Spots,
    spawns: &'a WorldSpawnMessages,
    position_filter: &'a SpawnPositionFilter,
    viewpoint: Option<RoughPositionXZ>,
    manager: &'a mut ResidencyManager,
    cache: &'a mut ResidencyCache,
    movers: &'a mut MoverManager,
}

impl SavedObjectSpawnContext<'_> {
    fn register(
        &mut self,
        request: &SpawnFromSavedObject,
        object: &SavedObject,
        transform: Transform,
        prototype: Option<&VobPrototype>,
    ) -> Option<ResidencyHandle> {
        if let Some(handle) = request.residency {
            return Some(handle);
        }
        let (radius, boost) = registration_bounds(object, prototype)?;
        match register_saved_object(
            self.manager,
            self.cache,
            object.clone(),
            RoughPositionXZ::from_world(transform.translation),
            radius,
            boost,
            self.viewpoint,
        ) {
            RegisteredSpawn::Spawn(handle) => Some(handle),
            RegisteredSpawn::Stored(_) | RegisteredSpawn::Rejected => None,
        }
    }
}

fn npc_registration_bounds(radius: Option<f32>, boost: Option<f32>) -> (f32, f32) {
    let radius = radius.unwrap_or_else(|| {
        warn_once!(
            "No pre-spawn residency radius for npc spawn, assuming {RESIDENCY_FALLBACK_RADIUS}m"
        );
        RESIDENCY_FALLBACK_RADIUS
    });
    let boost = boost.unwrap_or(NPC_RESIDENCY_ENTITY_BOOST);
    (valid_pre_spawn_radius(radius), valid_pre_spawn_boost(boost))
}

fn registration_bounds(
    object: &SavedObject,
    prototype: Option<&VobPrototype>,
) -> Option<(f32, f32)> {
    if object.npc.is_some() {
        return Some(npc_registration_bounds(
            object.radius,
            object.residency_boost,
        ));
    }
    let radius = match object.radius {
        Some(radius) => radius,
        None if object.item.is_some() => ITEM_RESIDENCY_RADIUS,
        None => prototype_residency_radius(prototype?),
    };
    let boost = valid_pre_spawn_boost(object.residency_boost.unwrap_or(1.0));
    Some((valid_pre_spawn_radius(radius), boost))
}

pub(crate) fn spawn_from_saved_objects(
    mut requests: MessageReader<SpawnFromSavedObject>,
    way_points: Res<WayPoints>,
    spots: Res<Spots>,
    prototypes: Res<VobPrototypes>,
    spawns: Res<WorldSpawnMessages>,
    templates: Res<WorldVisualTemplates>,
    mut visuals: WorldVisualSpawner,
    asset_server: Res<AssetServer>,
    vfs: Res<ZenginVfs>,
    mut residency: ResidencySpawnParams,
    mut movers: ResMut<MoverManager>,
    mut commands: Commands,
    mut spawn_npc: MessageWriter<SpawnNpc>,
    mut unregistered_npcs: ResMut<UnregisteredNpcSpawns>,
    mut player_spawn: MessageWriter<SpawnPlayer>,
) {
    let _perf = perf_debug!();
    let viewpoint = registration_viewpoint(&residency.load_viewpoint, &residency.viewpoint);
    let mut context = SavedObjectSpawnContext {
        way_points: &way_points,
        spots: &spots,
        spawns: &spawns,
        position_filter: &residency.position_filter,
        viewpoint,
        manager: &mut residency.manager,
        cache: &mut residency.cache,
        movers: &mut movers,
    };
    for request in requests.read() {
        let object = &request.object;
        if let Some(id) = object.visual_id {
            spawn_visual_request(
                &mut context,
                request,
                id,
                &templates,
                &mut visuals,
                &mut commands,
                &asset_server,
                &vfs,
            );
        } else if object.player.is_some() {
            spawn_player_request(&context, object, &mut player_spawn);
        } else {
            spawn_resident_object_request(
                &mut context,
                request,
                &prototypes,
                &mut spawn_npc,
                &mut unregistered_npcs,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_visual_request(
    context: &mut SavedObjectSpawnContext<'_>,
    request: &SpawnFromSavedObject,
    id: WorldVisualId,
    templates: &WorldVisualTemplates,
    visuals: &mut WorldVisualSpawner,
    commands: &mut Commands,
    asset_server: &AssetServer,
    vfs: &ZenginVfs,
) {
    let Some(visual) = templates.get(id) else {
        warn!("No world visual template for id {}", id.0);
        if let Some(handle) = request.residency {
            abort_registered_spawn(context.manager, context.cache, handle);
        }
        return;
    };
    let handle = if let Some(handle) = request.residency {
        handle
    } else {
        let outcome = register_saved_object(
            context.manager,
            context.cache,
            request.object.clone(),
            RoughPositionXZ::from_world(visual.position()),
            valid_pre_spawn_radius(visual.residency_radius()),
            visual.residency_boost(),
            context.viewpoint,
        );
        let RegisteredSpawn::Spawn(handle) = outcome else {
            return;
        };
        handle
    };
    if visuals
        .spawn(commands, asset_server, vfs, visual, id, Some(handle))
        .is_none()
    {
        warn!("Failed to spawn world visual id {}", id.0);
        abort_registered_spawn(context.manager, context.cache, handle);
    }
}

fn spawn_player_request(
    context: &SavedObjectSpawnContext<'_>,
    object: &SavedObject,
    player_spawn: &mut MessageWriter<SpawnPlayer>,
) {
    let Some(transform) = saved_object_transform(object, context.way_points, context.spots) else {
        return;
    };
    player_spawn.write(SpawnPlayer {
        transform: Some(transform),
    });
}

fn spawn_resident_object_request(
    context: &mut SavedObjectSpawnContext<'_>,
    request: &SpawnFromSavedObject,
    prototypes: &VobPrototypes,
    spawn_npc: &mut MessageWriter<SpawnNpc>,
    unregistered_npcs: &mut UnregisteredNpcSpawns,
) {
    let object = &request.object;
    if object.npc.is_none() && object.item.is_none() && object.mob_base.is_none() {
        return;
    }
    if let Some(npc) = &object.npc
        && request.residency.is_none()
        && (object.radius.is_none() || object.spawn_at_place.is_some())
    {
        unregistered_npcs.0.push(UnregisteredNpcSpawn {
            spawn: npc_spawn_request(npc, object, None),
            object: object.clone(),
            viewpoint: context.viewpoint,
        });
        return;
    }
    let Some(transform) = saved_object_transform(object, context.way_points, context.spots) else {
        return;
    };
    if object.npc.is_none() && !context.position_filter.allows(transform.translation) {
        return;
    }
    let prototype = match &object.mob_base {
        Some(mob_base) => {
            let Some(prototype) = prototypes.get(mob_base.vob_id) else {
                warn!("No vob prototype for saved object vob({})", mob_base.vob_id);
                return;
            };
            if let VobPrototype::Mover(spawn) = prototype
                && object.item.is_none()
                && object.npc.is_none()
            {
                spawn_mover_request(context, request, spawn, object, transform);
                return;
            }
            Some(prototype)
        }
        None => None,
    };
    let Some(handle) = context.register(request, object, transform, prototype) else {
        return;
    };
    if let Some(npc) = &object.npc {
        spawn_npc.write(npc_spawn_request(npc, object, Some(handle)));
    }
    if let Some(item) = &object.item {
        context.spawns.items.send(SpawnItem {
            instance_id: item.instance_id,
            transform: Some(transform),
            residency: Some(handle),
        });
    }
    if let Some(prototype) = prototype {
        send_saved_prototype(
            context.spawns,
            prototype,
            object.chest.as_ref(),
            transform,
            Some(handle),
        );
    }
}

fn spawn_mover_request(
    context: &mut SavedObjectSpawnContext<'_>,
    request: &SpawnFromSavedObject,
    prototype: &SpawnMover,
    object: &SavedObject,
    transform: Transform,
) {
    let origin = context.movers.spawn_origin(prototype, transform);
    let pose = context.movers.pose_for(prototype.vob_id, origin);
    let (handle, should_spawn) = if let Some(handle) = request.residency {
        (handle, true)
    } else {
        let radius = object.radius.unwrap_or(prototype.radius);
        let boost = valid_pre_spawn_boost(object.residency_boost.unwrap_or(1.0));
        let outcome = register_saved_object(
            context.manager,
            context.cache,
            object.clone(),
            RoughPositionXZ::from_world(pose.translation),
            valid_pre_spawn_radius(radius),
            boost,
            context.viewpoint,
        );
        match outcome {
            RegisteredSpawn::Spawn(handle) => (handle, true),
            RegisteredSpawn::Stored(handle) => (handle, false),
            RegisteredSpawn::Rejected => return,
        }
    };
    context.movers.attach_residency(prototype.vob_id, handle);
    if !should_spawn {
        return;
    }
    let mut spawn = prototype.clone();
    spawn.tr = origin;
    spawn.residency = Some(handle);
    context.spawns.movers.send(spawn);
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
            spawn.residency = residency;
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
    player: &zengin_protocol::PlayerSpawnFacts,
    transform: Option<Transform>,
) {
    let talent_overlay =
        crate::npc_routines::talent_overlay(player.one_hand_skill, player.two_hand_skill);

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
        GameNpc::with_script_instance(player.instance, player.script_instance),
        PlayerMeleeCombo::default(),
        talent_overlay,
        NpcModel {
            hierarchy: Some("zengin://_WORK/DATA/ANIMS/_COMPILED/HUMANS.MDH".to_string()),
            body_model: "zengin://_WORK/DATA/ANIMS/_COMPILED/HUM_BODY_NAKED0.MDM".to_string(),
            body_texture: Some(
                "zengin://_WORK/DATA/TEXTURES/_COMPILED/HUM_BODY_NAKED_V9_C0-C.TEX".to_string(),
            ),
            body_texture_variation: 0,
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

/// NPC are heavy on CPU so make them spawn closer, static objects can be visible from far away
const NPC_RESIDENCY_BOOST: f32 = 0.75;
const NPC_RESIDENCY_ENTITY_BOOST: f32 = 1.0 / SKINNED_MESH_BOUNDS_MARGIN * NPC_RESIDENCY_BOOST;

struct PreparedNpcSpawn<'a> {
    spawn: &'a SpawnNpc,
    facts: &'a zengin_protocol::NpcSpawnFacts,
    transform: Transform,
    npc_name: String,
    body_model: String,
    head_model: Option<String>,
    hierarchy: Option<String>,
    animation_scheme: Option<String>,
    stand_animation: Option<String>,
}

fn normalized_npc_object(mut object: SavedObject, transform: Transform) -> SavedObject {
    object.transform = transform;
    object.spawn_at_place = None;
    object
}

/// Spawns every npc from the sim-resolved spawn data.
#[allow(clippy::cognitive_complexity)]
pub(crate) fn spawn_npc_entities(
    mut effects: MessageReader<SimEffects>,
    mut pending: ResMut<PendingNpcSpawns>,
    mut commands: Commands,
    vfs: Res<ZenginVfs>,
    way_points: Res<WayPoints>,
    spots: Res<Spots>,
    npc_filter: Res<NpcSpawnNameFilter>,
    position_filter: Res<SpawnPositionFilter>,
    mut residency: ResidencySpawnParams,
) {
    let _perf = perf_debug!();
    for batch in effects.read() {
        for effect in &batch.0 {
            let SimEffect::NpcSpawnData { request, npcs } = effect else {
                continue;
            };
            let Some(queued) = pending.0.remove(request) else {
                continue;
            };
            for entry in queued {
                let PendingNpcSpawn {
                    spawn,
                    registration,
                } = entry;
                let handle = spawn.residency;
                let Some(facts) = npcs.iter().find(|npc| npc.requested == spawn.instance_id) else {
                    warn!("No instance state for npc({}) spawn", spawn.instance_id);
                    if let Some(handle) = handle {
                        abort_registered_spawn(
                            &mut residency.manager,
                            &mut residency.cache,
                            handle,
                        );
                    }
                    continue;
                };
                let Some(prepared) = prepare_npc_spawn(
                    &spawn,
                    facts,
                    &vfs,
                    &way_points,
                    &spots,
                    &npc_filter,
                    &position_filter,
                ) else {
                    if let Some(handle) = handle {
                        abort_registered_spawn(
                            &mut residency.manager,
                            &mut residency.cache,
                            handle,
                        );
                    }
                    continue;
                };
                let Some(registration) = registration else {
                    spawn_npc_entity(&mut commands, prepared, handle);
                    continue;
                };
                let (radius, boost) = npc_registration_bounds(
                    registration.object.radius,
                    registration.object.residency_boost,
                );
                let object = normalized_npc_object(registration.object, prepared.transform);
                let outcome = register_saved_object(
                    &mut residency.manager,
                    &mut residency.cache,
                    object,
                    RoughPositionXZ::from_world(prepared.transform.translation),
                    radius,
                    boost,
                    registration.viewpoint,
                );
                let RegisteredSpawn::Spawn(handle) = outcome else {
                    continue;
                };
                spawn_npc_entity(&mut commands, prepared, Some(handle));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_npc_spawn<'a>(
    spawn: &'a SpawnNpc,
    facts: &'a zengin_protocol::NpcSpawnFacts,
    vfs: &ZenginVfs,
    way_points: &WayPoints,
    spots: &Spots,
    npc_filter: &NpcSpawnNameFilter,
    position_filter: &SpawnPositionFilter,
) -> Option<PreparedNpcSpawn<'a>> {
    if !npc_filter.allows(&facts.symbol_name, facts.display_name.as_deref()) {
        debug!(
            "Skipping npc({}) {} spawn, filtered by name",
            facts.script_instance, facts.symbol_name
        );
        return None;
    }

    let transform = resolve_npc_transform(spawn, facts, way_points, spots)?;
    if !position_filter.allows(transform.translation) {
        debug!(
            "Skipping npc({}) {} spawn, outside the spawn position filter",
            facts.script_instance, facts.symbol_name
        );
        return None;
    }

    let Some(body_model) = mesh_body_path(vfs, &facts.body_model) else {
        warn!(
            "No mesh for npc({}) body model({})",
            facts.script_instance, facts.body_model
        );
        return None;
    };
    let head_model = facts.head_model.as_deref().and_then(|name| {
        let path = mesh_model_path(vfs, name);
        if path.is_none() {
            warn!(
                "No mesh for npc({}) head model({})",
                facts.script_instance, name
            );
        }
        path
    });
    let hierarchy = facts.hierarchy.as_deref().and_then(|name| {
        let path = mesh_model_path(vfs, name);
        if path.is_none() {
            warn!(
                "No mesh for npc({}) hierarchy({})",
                facts.script_instance, name
            );
        }
        path
    });

    // Animations of an npc live in the scheme of its visual (`.mds`), the body
    // mesh name is unrelated, e.g. the wolf visual `Wolf.mds` uses `WOLF-*.MAN`
    // while its body mesh is `Wol_Body`.
    let animation_scheme = facts.hierarchy.as_deref().map(normalize_mesh_name);
    let stand_animation = animation_scheme
        .as_deref()
        .and_then(|scheme| resolve_stand_animation(vfs, scheme));

    let npc_name = if facts.symbol_name.is_empty() {
        spawn.instance_id.to_string()
    } else {
        facts.symbol_name.clone()
    };
    Some(PreparedNpcSpawn {
        spawn,
        facts,
        transform,
        npc_name,
        body_model,
        head_model,
        hierarchy,
        animation_scheme,
        stand_animation,
    })
}

fn resolve_npc_transform(
    spawn: &SpawnNpc,
    facts: &zengin_protocol::NpcSpawnFacts,
    way_points: &WayPoints,
    spots: &Spots,
) -> Option<Transform> {
    let mut transform = if let Some(tr) = spawn.transform {
        tr
    } else {
        // Routine waypoint takes precedence over the spawn location,
        // spots take precedence over way points.
        let name = facts
            .routine_entry
            .as_ref()
            .map(|entry| entry.way_point.clone())
            .or_else(|| spawn.location_name.as_deref().map(StringCanon::new))
            .unwrap_or_default();
        let transform = way_points
            .points
            .get(name.as_str())
            .or_else(|| spots.0.get(name.as_str()))
            .copied();
        let Some(transform) = transform else {
            warn!(
                "No location found for npc({}) on({})",
                facts.script_instance, name
            );
            return None;
        };
        transform
    };
    // Place the visual on the ground, matching the engine placement. A restore
    // spawn uses the saved transform verbatim.
    if !spawn.exact_transform {
        transform.translation.y -= 0.5;
        if let Some(scale) = facts.model_scale {
            transform.scale = scale;
        }
    }
    Some(transform)
}

fn spawn_npc_entity(
    commands: &mut Commands,
    prepared: PreparedNpcSpawn<'_>,
    residency: Option<ResidencyHandle>,
) {
    let PreparedNpcSpawn {
        spawn,
        facts,
        transform,
        npc_name,
        body_model,
        head_model,
        hierarchy,
        animation_scheme,
        stand_animation,
    } = prepared;
    let mut entity = commands.spawn((
        Name::new(npc_name),
        DisplayName(facts.spawn_name.clone()),
        Visibility::default(),
        GameNpc::with_script_instance(facts.instance, facts.script_instance),
        ResidencyMovingMarker,
        ResidencyBoost(NPC_RESIDENCY_ENTITY_BOOST),
        NpcModel {
            hierarchy,
            body_model,
            body_texture: None,
            body_texture_variation: facts.body_texture_index,
            head_model,
            head_texture: facts.face_texture.as_deref().map(get_full_texture_path),
            animation_scheme,
            stand_animation,
            model_fatness: facts.model_fatness,
        },
        NpcAnimations::default(),
        ObjectLoadingMarker,
        transform,
    ));
    if let Some(handle) = residency {
        entity.insert((
            StreamingProxy::new(handle),
            RoughPositionXZ::from_world(transform.translation),
        ));
    }
    if let Some(entry) = &facts.routine_entry {
        entity.insert(RoutineEntry(sim_routine(entry)));
    }
    entity.insert(NpcRoutineSchedule(
        facts.routine_schedule.iter().map(sim_routine).collect(),
    ));
    entity.insert(NpcScriptStats {
        fight_tactic: facts.fight_tactic,
        senses_range: facts.senses_range,
    });
    if let Some(overlay) = &spawn.overlay {
        entity.insert(NpcOverlay(Some(overlay.clone())));
    }
}

/// Converts a protocol routine entry into the sim value the ECS components hold.
fn sim_routine(entry: &zengin_protocol::NpcSpawnRoutine) -> zengin_protocol::RoutineEntry {
    zengin_protocol::RoutineEntry {
        start_h: entry.start_h,
        start_m: entry.start_m,
        stop_h: entry.stop_h,
        stop_m: entry.stop_m,
        way_point: entry.way_point.clone(),
        way_point_id: entry.way_point_id,
        state_fn: entry.state_fn,
    }
}

/// Item spawns waiting for the sim to resolve their script data.
#[derive(Resource, Default)]
pub(crate) struct PendingItemSpawns(pub(crate) HashMap<u64, Vec<SpawnItem>>);

pub(crate) struct PendingNpcSpawn {
    spawn: SpawnNpc,
    registration: Option<PendingNpcRegistration>,
}

struct PendingNpcRegistration {
    object: SavedObject,
    viewpoint: Option<RoughPositionXZ>,
}

pub(crate) struct UnregisteredNpcSpawn {
    spawn: SpawnNpc,
    object: SavedObject,
    viewpoint: Option<RoughPositionXZ>,
}

/// Unregistered npc spawns waiting for the next sim spawn-fact request.
#[derive(Resource, Default)]
pub(crate) struct UnregisteredNpcSpawns(pub(crate) Vec<UnregisteredNpcSpawn>);

/// Npc spawns waiting for the sim to resolve their script data.
#[derive(Resource, Default)]
pub(crate) struct PendingNpcSpawns(pub(crate) HashMap<u64, Vec<PendingNpcSpawn>>);

/// Player spawns waiting for the sim to resolve their script data.
#[derive(Resource, Default)]
pub(crate) struct PendingPlayerSpawns(pub(crate) HashMap<u64, Option<Transform>>);

/// Sends the script data request for every queued npc spawn.
pub(crate) fn request_npc_spawns(
    mut spawns: MessageReader<SpawnNpc>,
    connection: Res<SimConnection>,
    game_time: Res<GameTime>,
    mut pending: ResMut<PendingNpcSpawns>,
    mut unregistered: ResMut<UnregisteredNpcSpawns>,
    mut next_request: Local<u64>,
) {
    let _perf = perf_debug!();
    let mut queued: Vec<PendingNpcSpawn> = spawns
        .read()
        .map(|spawn| PendingNpcSpawn {
            spawn: spawn.clone(),
            registration: None,
        })
        .collect();
    queued.extend(unregistered.0.drain(..).map(|entry| PendingNpcSpawn {
        spawn: entry.spawn,
        registration: Some(PendingNpcRegistration {
            object: entry.object,
            viewpoint: entry.viewpoint,
        }),
    }));
    if queued.is_empty() {
        return;
    }
    let request = *next_request;
    *next_request += 1;
    let instances = queued.iter().map(|entry| entry.spawn.instance_id).collect();
    let control = SimControl::ResolveNpcSpawns {
        request,
        instances,
        minutes_of_day: game_time.hour() * 60,
    };
    if connection.send_control(control).is_err() {
        warn!("sim control stream is closed, npc spawns dropped");
        return;
    }
    pending.0.insert(request, queued);
}

/// Sends a player spawn request while no player exists.
pub(crate) fn send_player_spawn_request(
    mut requests: MessageReader<SpawnPlayer>,
    connection: Res<SimConnection>,
    players: Query<(), With<PlayerCharacter>>,
    mut pending: ResMut<PendingPlayerSpawns>,
    mut next_request: Local<u64>,
) {
    let _perf = perf_debug!();
    let mut player_exists = !players.is_empty();
    for request in requests.read() {
        if player_exists || !pending.0.is_empty() {
            warn!("Player character spawn requested, but the player already exists");
            continue;
        }
        let request_id = *next_request;
        *next_request += 1;
        if connection
            .send_control(SimControl::ResolvePlayerSpawn {
                request: request_id,
            })
            .is_err()
        {
            warn!("sim control stream is closed, player spawn dropped");
            continue;
        }
        pending.0.insert(request_id, request.transform);
        player_exists = true;
    }
}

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
    mut residency: ResidencySpawnParams,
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
                let handle = spawn.residency;
                let Some(facts) = items
                    .iter()
                    .find(|item| item.requested == spawn.instance_id)
                else {
                    warn!("No item spawn data for item({})", spawn.instance_id);
                    if let Some(handle) = handle {
                        abort_registered_spawn(
                            &mut residency.manager,
                            &mut residency.cache,
                            handle,
                        );
                    }
                    continue;
                };
                let Some(waypoint_tr) = spawn.transform else {
                    warn!("No transform for item({}) spawn", facts.script_instance);
                    if let Some(handle) = handle {
                        abort_registered_spawn(
                            &mut residency.manager,
                            &mut residency.cache,
                            handle,
                        );
                    }
                    continue;
                };
                let Some(model) = mesh_model_path(&vfs, &facts.visual) else {
                    warn_once!("No mesh path for item({})", facts.script_instance);
                    if let Some(handle) = handle {
                        abort_registered_spawn(
                            &mut residency.manager,
                            &mut residency.cache,
                            handle,
                        );
                    }
                    continue;
                };
                let model_handle = handles_map.get_model_handle(&asset_server, &model, None);
                let Some(object_id) = crate::ItemObjectId::from_instance(facts.object) else {
                    warn!("No object id for item({})", facts.script_instance);
                    if let Some(handle) = handle {
                        abort_registered_spawn(
                            &mut residency.manager,
                            &mut residency.cache,
                            handle,
                        );
                    }
                    continue;
                };
                let mut entity = commands.spawn((
                    Name::new(facts.name.clone()),
                    DisplayName(facts.display_name.clone()),
                    ZenGinModelComponent {
                        model_handle,
                        ..default()
                    },
                    ObjectLoadingMarker,
                    Visibility::default(),
                    waypoint_tr,
                    GameItem::new(object_id),
                ));
                if let Some(handle) = handle {
                    entity.insert((
                        StreamingProxy::new(handle),
                        RoughPositionXZ::from_world(waypoint_tr.translation),
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zen_kit_rs::misc::AlphaFunction;

    #[test]
    fn decal_alpha_modes_match_the_authored_blend_functions() {
        assert!(matches!(
            decal_alpha_mode(AlphaFunction::BLEND),
            AlphaMode::Blend
        ));
        assert!(matches!(
            decal_alpha_mode(AlphaFunction::ADD),
            AlphaMode::Add
        ));
        assert!(matches!(
            decal_alpha_mode(AlphaFunction::SUBTRACT),
            AlphaMode::Add
        ));
        assert!(matches!(
            decal_alpha_mode(AlphaFunction::MULTIPLY),
            AlphaMode::Multiply
        ));
        assert!(matches!(
            decal_alpha_mode(AlphaFunction::MULTIPLY_ALT),
            AlphaMode::Multiply
        ));
        assert!(matches!(
            decal_alpha_mode(AlphaFunction::NONE),
            AlphaMode::Mask(_)
        ));
        assert!(matches!(
            decal_alpha_mode(AlphaFunction::DEFAULT),
            AlphaMode::Mask(_)
        ));
    }

    #[test]
    fn npc_routine_waypoint_overrides_location_and_applies_ground_offset() {
        let instance = InstanceId::new(1).expect("instance id");
        let spawn = SpawnNpc {
            instance_id: instance,
            location_name: Some("spot".to_string()),
            transform: None,
            exact_transform: false,
            overlay: None,
            residency: None,
        };
        let facts = npc_facts(
            Some(zengin_protocol::NpcSpawnRoutine {
                start_h: 0,
                start_m: 0,
                stop_h: 24,
                stop_m: 0,
                way_point: StringCanon::new("wp"),
                way_point_id: 0,
                state_fn: None,
            }),
            Some(Vec3::splat(2.0)),
        );
        let way_points = WayPoints {
            points: HashMap::from([("wp".to_string(), Transform::from_xyz(10.0, 5.0, 0.0))]),
        };
        let spots = Spots(HashMap::from([(
            "spot".to_string(),
            Transform::from_xyz(99.0, 99.0, 99.0),
        )]));

        let transform =
            resolve_npc_transform(&spawn, &facts, &way_points, &spots).expect("waypoint transform");

        assert_eq!(transform.translation, Vec3::new(10.0, 4.5, 0.0));
        assert_eq!(transform.scale, Vec3::splat(2.0));
    }

    #[test]
    fn exact_saved_npc_transform_is_used_verbatim() {
        let instance = InstanceId::new(1).expect("instance id");
        let saved = Transform::from_xyz(1.0, 2.0, 3.0).with_scale(Vec3::splat(3.0));
        let spawn = SpawnNpc {
            instance_id: instance,
            location_name: None,
            transform: Some(saved),
            exact_transform: true,
            overlay: None,
            residency: None,
        };
        let facts = npc_facts(None, Some(Vec3::splat(2.0)));
        let way_points = WayPoints {
            points: HashMap::from([("wp".to_string(), Transform::from_xyz(10.0, 5.0, 0.0))]),
        };

        let transform = resolve_npc_transform(&spawn, &facts, &way_points, &Spots::default())
            .expect("saved transform");

        assert_eq!(transform, saved);
    }

    #[test]
    fn registration_viewpoint_prefers_the_world_load_origin() {
        let current = ViewpointPosition::new(1, 2);
        assert_eq!(
            registration_viewpoint(
                &LoadSpawnViewpoint::Load {
                    origin: Some(ViewpointPosition::new(10, 20)),
                },
                &current,
            ),
            Some(RoughPositionXZ::new(10, 20))
        );
        assert_eq!(
            registration_viewpoint(&LoadSpawnViewpoint::Load { origin: None }, &current,),
            None
        );
        assert_eq!(
            registration_viewpoint(&LoadSpawnViewpoint::Current, &current),
            Some(RoughPositionXZ::new(1, 2))
        );
    }

    #[test]
    fn saved_radius_takes_precedence_over_prototype_radius() {
        let prototype = VobPrototype::Static(SpawnStaticModel {
            radius: 3.0,
            ..default()
        });
        let object = SavedObjectBuilder::new(Transform::IDENTITY)
            .radius(7.0)
            .mob_base(1)
            .static_object()
            .build();

        assert_eq!(
            registration_bounds(&object, Some(&prototype)),
            Some((7.0, 1.0))
        );
    }

    #[test]
    fn saved_npc_radius_skips_the_fallback_size() {
        let instance = InstanceId::new(1).expect("instance id");
        let object = SavedObjectBuilder::new(Transform::IDENTITY)
            .radius(4.0)
            .residency_boost(0.5)
            .npc(instance)
            .build();

        assert_eq!(registration_bounds(&object, None), Some((4.0, 0.5)));
    }

    #[test]
    fn normalized_npc_object_uses_final_transform_and_clears_place() {
        let instance = InstanceId::new(1).expect("instance id");
        let object = SavedObjectBuilder::new(Transform::IDENTITY)
            .spawn_at_place("WP".to_string())
            .npc(instance)
            .build();
        let transform = Transform::from_xyz(1.0, 2.0, 3.0);

        let normalized = normalized_npc_object(object, transform);

        assert_eq!(normalized.transform, transform);
        assert!(normalized.spawn_at_place.is_none());
        assert_eq!(
            normalized.npc.as_ref().map(|npc| npc.instance_id),
            Some(instance)
        );
    }

    fn npc_facts(
        routine_entry: Option<zengin_protocol::NpcSpawnRoutine>,
        model_scale: Option<Vec3>,
    ) -> zengin_protocol::NpcSpawnFacts {
        let instance = InstanceId::new(1).expect("instance id");
        zengin_protocol::NpcSpawnFacts {
            requested: instance,
            instance,
            script_instance: instance,
            symbol_name: "npc".to_string(),
            display_name: None,
            spawn_name: "Npc".to_string(),
            body_model: String::new(),
            body_texture_index: 0,
            head_model: None,
            face_texture: None,
            hierarchy: None,
            model_scale,
            model_fatness: None,
            fight_tactic: 0,
            senses_range: 0.0,
            routine_entry,
            routine_schedule: Vec::new(),
        }
    }
}
