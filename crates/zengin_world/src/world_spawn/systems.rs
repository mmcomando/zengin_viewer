use super::*;

use bevy::light::NotShadowCaster;
use dev_util::{ObjectLoadingMarker, RoughPositionXZ, StreamingProxy};

use crate::{DYNAMIC_OBJECT, STATIC_OBJECT};

/// The world-mesh safety floor. It catches characters that fall through the
/// ground: its top sits at `-40`, is `40` units thick and spans `[-1000, 1000]`
/// on both horizontal axes.
const FALL_GUARD_TOP: f32 = -40.0;
const FALL_GUARD_THICKNESS: f32 = 40.0;
const FALL_GUARD_HALF_EXTENT: f32 = 1000.0;

pub(super) fn spawn_world_mesh(
    mut spawns: MessageMutator<SpawnWorldMesh>,
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let _perf = perf_debug!();
    for spawn in spawns.read() {
        let model = std::mem::take(&mut spawn.model);
        commands.spawn((
            Name::new("WorldMesh"),
            Visibility::default(),
            ZenGinModelComponent {
                model_handle: asset_server.add(model),
                trimesh_collider: true,
                ..default()
            },
            Transform::IDENTITY,
            WorldMesh::default(),
        ));
        spawn_fall_guard(&mut commands, &mut meshes, &mut materials);
    }
}

fn spawn_fall_guard(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let center_y = FALL_GUARD_TOP - FALL_GUARD_THICKNESS / 2.0;
    let size = Vec3::new(
        2.0 * FALL_GUARD_HALF_EXTENT,
        FALL_GUARD_THICKNESS,
        2.0 * FALL_GUARD_HALF_EXTENT,
    );
    let mesh = meshes.add(Cuboid::new(size.x, size.y, size.z));
    let material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.2, 0.2, 0.2),
        unlit: true,
        ..default()
    });
    commands.spawn((
        Name::new("WorldFallGuard"),
        Mesh3d(mesh),
        MeshMaterial3d(material),
        NotShadowCaster,
        RigidBody::Static,
        Collider::cuboid(size.x, size.y, size.z),
        CollisionLayers::from_bits(STATIC_OBJECT, DYNAMIC_OBJECT),
        Transform::from_xyz(0.0, center_y, 0.0),
        crate::WorldEntityMarker,
    ));
}

pub(super) fn spawn_static_models(
    mut spawns: MessageReader<SpawnStaticModel>,
    mut commands: Commands,
    mut handles_map: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
) {
    let _perf = perf_debug!();
    for spawn in spawns.read() {
        let model_handle = handles_map.get_model_handle(&asset_server, &spawn.archetype, None);
        let name = std::path::Path::new(&spawn.archetype)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("StaticMesh")
            .to_string();
        let mut entity = commands.spawn((
            Name::new(name.clone()),
            ZenGinModelComponent {
                model_handle,
                convex_colider: spawn.collides,
                ..default()
            },
            Visibility::default(),
            spawn.tr,
            // Static vobs carry a `MobBase` so their identity is saved by the
            // same payload as every other vob-backed object.
            MobBase {
                vob_id: spawn.vob_id,
                vob_name: name,
                focus_name: String::new(),
            },
            StaticMesh,
            ObjectLoadingMarker,
        ));
        if let Some(handle) = spawn.residency {
            entity.insert((
                StreamingProxy::new(handle),
                RoughPositionXZ::from_world(spawn.tr.translation),
            ));
        }
    }
}

/// Turns every queued mob vob into an entity: interactive mobs get `GameMob`,
/// containers get `GameChest` with the loot. Both share `MobBase`, `MobPose` and
/// a selection collider added once the model is loaded.
pub(super) fn spawn_mobs(
    mut spawns: MessageReader<SpawnMob>,
    mut commands: Commands,
    mut handles_map: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    animation_files: Res<AnimationFiles>,
    mob_focus_names: Res<MobFocusNames>,
) {
    let _perf = perf_debug!();
    let mobs: Vec<SpawnMob> = spawns.read().cloned().collect();
    for mob in mobs {
        let SpawnMob {
            base,
            tr,
            archetype,
            visual_hidden,
            collides,
            scheme,
            visual_stem,
            state_num,
            kind,
            residency,
            ..
        } = mob;
        let display_name = if base.focus_name.is_empty() {
            None
        } else {
            // World load publishes the resolved names; test rooms and other
            // direct spawns fall back to the raw focus name, matching
            // `mob_focus_name` when the script has no variable for it.
            Some(
                mob_focus_names
                    .0
                    .get(&base.focus_name)
                    .cloned()
                    .unwrap_or_else(|| base.focus_name.clone()),
            )
        };
        let position = RoughPositionXZ::from_world(tr.translation);
        let no_move = match &kind {
            MobSpawnKind::Interactive(interactive) => interactive.no_move,
            MobSpawnKind::Container(_) => false,
        };
        let model_handle = (!archetype.is_empty())
            .then(|| handles_map.get_model_handle(&asset_server, &archetype, None));
        let name = if base.vob_name.is_empty() {
            base.focus_name.clone()
        } else {
            base.vob_name.clone()
        };
        let mut entity = commands.spawn((
            Name::new(name),
            base,
            MobPose {
                scheme,
                visual_stem: visual_stem.clone(),
                state_num,
                positions: None,
                rendered_origin: Vec3::ZERO,
                no_move,
                state: 0,
            },
            Visibility::default(),
            tr,
        ));
        if let Some(display_name) = display_name {
            entity.insert(DisplayName(display_name));
        }
        if let Some(handle) = residency {
            entity.insert((StreamingProxy::new(handle), position));
        }
        match kind {
            MobSpawnKind::Interactive(interactive) => {
                let InteractiveSpawn {
                    use_with_item,
                    on_state_func,
                    condition_func,
                    rewind,
                    trigger_target,
                    auto_end,
                    ..
                } = interactive;
                entity.insert((
                    GameMob {
                        use_with_item,
                        on_state_func,
                        condition_func,
                        rewind,
                        trigger_target,
                        trigger_fired: false,
                        auto_end,
                    },
                    // Placeholder until the model bounds add the real collider.
                    Collider::sphere(0.5),
                    CollisionLayers::from_bits(SELECTABLE, 0),
                ));
            }
            MobSpawnKind::Container(container) => {
                entity.insert(GameChest {
                    locked: container.locked,
                    key: container.key,
                    pick_string: container.pick_string,
                    cracked: container.cracked,
                    items: container.items,
                });
            }
        }
        if let Some(model_handle) = model_handle {
            // Hidden vobs keep their model only for the `ZS_POS*` attachment
            // nodes: no mesh children, no state animation.
            if visual_hidden {
                entity.insert(MobHiddenModel(model_handle));
                continue;
            }
            let animation_handle = mob_state_animation(
                &animation_files,
                &mut handles_map,
                &asset_server,
                &visual_stem,
                0,
            );
            entity.insert((
                ZenGinModelComponent {
                    model_handle,
                    convex_colider: collides,
                    animation_handle,
                    ..default()
                },
                ObjectLoadingMarker,
            ));
            entity.insert(MobAnimation {
                stem: visual_stem,
                state: 0,
            });
        }
    }
}

/// Publishes named container contents for `Mob_HasItems`. Unnamed chests are
/// skipped, they have no key the scripts could use.
pub(super) fn sync_script_containers(
    connection: Res<crate::SimConnection>,
    chests: Query<(&GameChest, &MobBase)>,
    added: Query<(), Added<GameChest>>,
    changed: Query<(), Changed<GameChest>>,
    mut removed: RemovedComponents<GameChest>,
    mut initialized: Local<bool>,
) {
    let _perf = perf_debug!();
    let dirty =
        !*initialized || !added.is_empty() || !changed.is_empty() || removed.read().count() > 0;
    if !dirty {
        return;
    }
    let containers = chests
        .iter()
        .filter(|(_, base)| !base.vob_name.is_empty())
        .map(|(chest, base)| (base.vob_name.to_lowercase(), chest.items.clone()))
        .collect();
    if connection
        .send_control(zengin_protocol::SimControl::SetContainers { containers })
        .is_err()
    {
        warn!("sim control stream is closed, containers not published");
    }
    *initialized = true;
}

pub(super) fn spawn_movers(
    mut spawns: MessageReader<SpawnMover>,
    mut commands: Commands,
    mut handles_map: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    position_filter: Res<SpawnPositionFilter>,
    mut manager: ResMut<MoverManager>,
) {
    let _perf = perf_debug!();
    for spawn in spawns.read() {
        if !position_filter.allows(spawn.tr.translation) {
            continue;
        }
        let origin = manager.spawn_origin(spawn, spawn.tr);
        let pose = manager.pose_for(spawn.vob_id, origin);
        let model_handle = (!spawn.archetype.is_empty())
            .then(|| handles_map.get_model_handle(&asset_server, &spawn.archetype, None));
        let mut entity = commands.spawn((
            Name::new(spawn.name.clone()),
            MobBase {
                vob_id: spawn.vob_id,
                vob_name: spawn.name.clone(),
                focus_name: String::new(),
            },
            StaticMesh,
            Visibility::default(),
            pose,
            MoverInstance {
                vob_id: spawn.vob_id,
                origin,
            },
        ));
        if let Some(handle) = spawn.residency {
            manager.attach_residency(spawn.vob_id, handle);
            entity.insert((
                StreamingProxy::new(handle),
                RoughPositionXZ::from_world(pose.translation),
            ));
        }
        if let Some(model_handle) = model_handle {
            entity.insert((
                ZenGinModelComponent {
                    model_handle,
                    convex_colider: spawn.collides,
                    ..default()
                },
                ObjectLoadingMarker,
            ));
        }
    }
}
