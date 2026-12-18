use std::collections::HashMap;

use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};

use crate::{
    common::*,
    loaders::{ZenginVec2ToGlam, ZenginVec3ToGlam},
    visual::{material::get_standard_material, model::*},
};

/// Edge length, in meters, of the grid cells the world mesh is split into so
/// the renderer can frustum-cull off-screen parts of it.
const WORLD_MESH_CELL_SIZE: f32 = 64.0;

/// Room name encoded in a sector material name, `S:<ROOM>_<TEXTURE>`.
fn sector_room(material_name: &str) -> Option<String> {
    let rest = material_name.strip_prefix("S:")?;
    let (room, _) = rest.split_once('_')?;
    (!room.is_empty()).then(|| room.to_ascii_uppercase())
}

fn mesh_cell(position: Vec3) -> (i32, i32) {
    (
        (position.x / WORLD_MESH_CELL_SIZE).floor() as i32,
        (position.z / WORLD_MESH_CELL_SIZE).floor() as i32,
    )
}

/// Per-material data reused by every polygon that references the material.
struct MaterialInfo {
    texture: String,
    room: Option<String>,
    material: StandardMaterial,
    collides: bool,
}

pub fn meshes_from_zengin_mesh(mesh: &zen_kit_rs::mesh::Mesh) -> ZenGinModel {
    let materials: Vec<MaterialInfo> = (0..mesh.material_count())
        .map(|index| {
            let material = mesh.material(index);
            MaterialInfo {
                texture: material.texture(),
                room: sector_room(&material.name()),
                material: get_standard_material(&material),
                collides: !material.disable_collision(),
            }
        })
        .collect();

    let mut meshes: Vec<MeshData> = Vec::new();
    let mut mesh_keys: Vec<(String, Option<String>)> = Vec::new();
    // A material can feed both sector and non-sector polygons; only sector
    // polygons carry the room from the material name. Each (texture, room)
    // group is further split into spatial cells so every sub mesh stays local.
    let mut group_keys: Vec<(String, Option<String>)> = Vec::new();
    let mut group_cells: Vec<HashMap<(i32, i32), usize>> = Vec::new();
    let mut material_group_plain = vec![usize::MAX; materials.len()];
    let mut material_group_room = vec![usize::MAX; materials.len()];
    let mut slot_material = Vec::new();

    let polygons_count = mesh.polygon_count();
    for polygon_index in 0..polygons_count {
        let polygon = mesh.polygon(polygon_index);

        if polygon.is_portal() {
            continue;
        }
        if polygon.is_outdoor() {
            panic!("polygon({polygon_index}) is Outdoor");
        }
        if polygon.is_ghost_occluder() {
            panic!("polygon({polygon_index}) is GhostOccluder");
        }
        if polygon.is_lod() {
            panic!("polygon({polygon_index}) is Lod");
        }

        let Ok(material_index) = usize::try_from(polygon.material_index()) else {
            continue;
        };
        let info = &materials[material_index];
        if info.texture.is_empty() {
            continue;
        }

        let is_sector = polygon.is_sector();
        let room_key = if is_sector {
            info.room.as_deref()
        } else {
            None
        };
        let group_cache = if is_sector {
            &mut material_group_room
        } else {
            &mut material_group_plain
        };
        let group = if group_cache[material_index] == usize::MAX {
            let group = if let Some(group) = group_keys
                .iter()
                .position(|(texture, room)| texture == &info.texture && room.as_deref() == room_key)
            {
                group
            } else {
                group_keys.push((info.texture.clone(), room_key.map(str::to_owned)));
                group_cells.push(HashMap::new());
                group_keys.len() - 1
            };
            group_cache[material_index] = group;
            group
        } else {
            group_cache[material_index]
        };

        let polygon_indices = polygon.position_indices();
        let polygon_features_indices = polygon.feature_indices();
        assert_eq!(polygon_features_indices.len(), polygon_indices.len());

        let mut centroid = Vec3::ZERO;
        for &index in polygon_indices {
            centroid += get_world_pos(mesh.position(u64::from(index)).to_glam());
        }
        let centroid = centroid / polygon_indices.len() as f32;
        let cell = mesh_cell(centroid);

        let slot = if let Some(&slot) = group_cells[group].get(&cell) {
            slot
        } else {
            let slot = meshes.len();
            let (texture, room) = &group_keys[group];
            meshes.push(MeshData {
                room: room.clone(),
                ..Default::default()
            });
            mesh_keys.push((texture.clone(), room.clone()));
            slot_material.push(usize::MAX);
            group_cells[group].insert(cell, slot);
            slot
        };
        if slot_material[slot] != material_index {
            slot_material[slot] = material_index;
            meshes[slot].material = info.material.clone();
            meshes[slot].collides = info.collides;
        }

        let mesh_data = &mut meshes[slot];
        let triangles_num = polygon_indices.len() - 2;
        for triangle_index in 0..triangles_num {
            for corner in 0..3 {
                let idx = if corner == 0 {
                    0
                } else {
                    triangle_index + corner
                };
                let feature = mesh.vertex(u64::from(polygon_features_indices[idx]));
                mesh_data.uvs.push(feature.texture.to_glam());
                mesh_data.normals.push(feature.normal.to_glam());
                mesh_data.vertices.push(get_world_pos(
                    mesh.position(u64::from(polygon_indices[idx])).to_glam(),
                ));
            }
        }
    }

    let bevy_meshes: Vec<ZenGinSubMesh> = meshes
        .into_iter()
        .zip(mesh_keys)
        .map(|(mesh_data, (texture, _))| {
            let indices: Vec<u32> = (0..mesh_data.vertices.len())
                .map(|index| index as u32)
                .collect();
            let mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
            )
            // .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, mesh_data.colors)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh_data.vertices)
            .with_inserted_indices(Indices::U32(indices))
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh_data.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, mesh_data.uvs);
            // .with_generated_tangents().unwrap(); // We don't use normal maps so it is not needed
            ZenGinSubMesh {
                texture: get_full_texture_path(&texture),
                material: mesh_data.material,
                mesh,
                transform: Transform::IDENTITY,
                name: String::new(),
                collides: mesh_data.collides,
                room: mesh_data.room,
                is_skinned: false,
            }
        })
        .collect();

    ZenGinModel {
        sub_meshes: bevy_meshes,
        final_tr: vec![],
        node_names: vec![],
        nodes: vec![],
        inverse_bindposes: vec![],
        parents: vec![],
        animation_bone_index: vec![],
        root_translation: Vec3::ZERO,
        has_skinned_meshes: false,
    }
}

#[cfg(test)]
mod tests {
    use super::{mesh_cell, sector_room};
    use bevy::prelude::Vec3;

    #[test]
    fn sector_room_parses_only_sector_materials() {
        assert_eq!(
            sector_room("S:FARM03_NW_CITY_WOOD_01").as_deref(),
            Some("FARM03")
        );
        assert_eq!(sector_room("P:KLOSTER01_KLOSTER02"), None);
        assert_eq!(sector_room("NW_NATURE_STEIN_07"), None);
        assert_eq!(sector_room("S:_TEXTURE"), None);
    }

    #[test]
    fn mesh_cell_uses_floor_for_negative_coordinates() {
        assert_eq!(mesh_cell(Vec3::ZERO), (0, 0));
        assert_eq!(
            mesh_cell(Vec3::new(63.9, 0.0, 64.0)),
            (0, 1),
            "max edge belongs to the next cell"
        );
        assert_eq!(
            mesh_cell(Vec3::new(-0.1, 0.0, -64.1)),
            (-1, -2),
            "negative positions round toward -inf"
        );
    }
}
