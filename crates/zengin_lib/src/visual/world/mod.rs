//! Loads the world zen: the world mesh, static vob objects, items,
//! spots and the way net into [`ZenGinWorldData`].

use bevy::prelude::*;
use bevy::shape::Aabb3d;

use std::collections::HashMap;

use zen_kit_rs::{
    misc::{GameVersion, VisualType, VobType},
    vfs::Vfs,
    vobs::virtual_object::{VirtualObject, Visual},
};

use crate::{
    MobBase,
    common::*,
    loaders::{ZenginMat3ToGlam, ZenginQuatToGlam, ZenginVec3ToGlam, asset_paths::find_mesh_path},
    script::state::SpawnItem,
    script::symbol_id::InstanceId,
    visual::mesh::meshes_from_zengin_mesh,
    waypoint_graph::load_way_net_points,
    world_spawn::{
        ContainerSpawn, InteractiveSpawn, MobSpawnKind, SpawnMob, SpawnMover, SpawnStaticModel,
        SpawnWorldMesh, VobPrototype, WorldSpawnMessages,
    },
};
use dev_util::warn_unimplemented;

mod objects;

use objects::{
    get_obj_tr, handle_container, handle_mob, handle_mover, handle_other_vob, is_interactive_mob,
};

const PLARCEHOLDER_MESH: &str = "/_WORK/DATA/MESHES/_COMPILED/SPHERE.MRM";

pub fn load_zengin_world_data(
    vfs: &Vfs,
    world_path: &str,
    vm_state: &crate::script::state::LoadedState,
    spawns: &WorldSpawnMessages,
    spawn_mesh: bool,
) -> ZenGinWorldData {
    if false {
        print_nodes(&vfs.get_root(), 0);
    }

    let world_node = vfs.resolve_path(world_path).unwrap();
    let world_read = world_node.open().unwrap();
    let world =
        zen_kit_rs::world::World::load_versioned(&world_read, GameVersion::GOTHIC2).unwrap();

    let mut data = ZenGinWorldData::default();
    if spawn_mesh {
        let world_mesh = world.mesh();
        let world_bevy_meshes = meshes_from_zengin_mesh(&world_mesh);
        spawns.world_mesh.send(SpawnWorldMesh {
            model: world_bevy_meshes,
        });
    }

    // Item instance name -> instance id, resolves world vob and armor item names
    let item_ids: HashMap<String, InstanceId> = vm_state
        .items_instances
        .iter()
        .map(|(id, item)| {
            let item = item
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (item.name.to_lowercase(), *id)
        })
        .collect();

    for obj in world.root_objects() {
        load_objects(vfs, &mut data, &item_ids, &obj);
    }
    info!(
        "Loaded {} music zones (default: {:?})",
        data.music_zones.len(),
        data.default_music_zone
            .as_ref()
            .map(|zone| zone.name.as_str())
    );
    let way_net = world.way_net();
    let (waypoint_graph, way_points) = load_way_net_points(&way_net);
    data.waypoint_graph = waypoint_graph;
    data.way_points = way_points;

    if !world.npcs().is_empty() {
        warn_unimplemented!("Loading NPCs from world");
    }

    if world.spawn_location_count() > 0 {
        warn_unimplemented!("Handling spawn locations");
    }

    data
}

fn load_objects(
    vfs: &Vfs,
    data: &mut ZenGinWorldData,
    item_ids: &HashMap<String, InstanceId>,
    obj: &VirtualObject,
) {
    let name = obj.name();
    if !name.is_empty() {
        data.names.entry(name.to_lowercase()).or_insert(obj.id());
    }
    let visual = obj.visual();
    let has_visual = !visual.name().is_empty() && obj.show_visual();

    if obj.get_type() == VobType::zCMover {
        handle_mover(vfs, obj, has_visual, data);
    } else if obj.get_type() == VobType::oCMobContainer {
        handle_container(vfs, item_ids, obj, has_visual, data);
    } else if is_interactive_mob(obj.get_type()) {
        handle_mob(vfs, obj, data);
    } else if has_visual {
        assert_ne!(obj.get_type(), VobType::zCVobLight);
        if let Some(asset_path) = visual_asset_path(vfs, &visual) {
            data.prototypes.insert(
                obj.id(),
                VobPrototype::Static(SpawnStaticModel {
                    vob_id: obj.id(),
                    tr: get_obj_tr(obj),
                    archetype: asset_path,
                    collides: obj.cd_dynamic(),
                    residency: None,
                }),
            );
        }
    } else {
        handle_other_vob(vfs, data, item_ids, obj);
    }
    for child in obj.children() {
        load_objects(vfs, data, item_ids, &child);
    }
}

fn visual_asset_path(vfs: &Vfs, visual: &Visual<'_>) -> Option<String> {
    let visual_name = visual.name();
    match visual.get_type() {
        VisualType::MULTI_RESOLUTION_MESH
        | VisualType::MODEL
        | VisualType::MORPH_MESH
        | VisualType::MESH => {
            if let Some(asset_path) = find_mesh_path(vfs, &visual_name) {
                Some(asset_path)
            } else {
                println!("Failed to find mesh for visual({})", visual_name);
                Some(PLARCEHOLDER_MESH.to_string())
            }
        }
        VisualType::DECAL => {
            warn_unimplemented!("load VisualType::DECAL");
            None
        }
        VisualType::PARTICLE_EFFECT => {
            warn_unimplemented!("load VisualType::PARTICLE_EFFECT");
            None
        }
        VisualType::CAMERA => {
            warn_unimplemented!("load VisualType::CAMERA");
            None
        }
        VisualType::UNKNOWN => {
            warn_unimplemented!("load VisualType::UNKNOWN");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::objects::change_level_world_name;

    #[test]
    fn change_level_names_are_normalized_to_world_paths() {
        assert_eq!(
            change_level_world_name("ADDON\\ADDONWORLD.ZEN"),
            "ADDON/ADDONWORLD"
        );
        assert_eq!(
            change_level_world_name("Newworld\\DragonIsland.zen"),
            "Newworld/DragonIsland"
        );
        assert_eq!(
            change_level_world_name("OLDWORLD/OLDWORLD.ZEN"),
            "OLDWORLD/OLDWORLD"
        );
        assert_eq!(
            change_level_world_name("  OLDWORLD/OLDWORLD.zen  "),
            "OLDWORLD/OLDWORLD"
        );
        assert_eq!(change_level_world_name(""), "");
    }
}
