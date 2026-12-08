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

/// Room name encoded in a sector material name, `S:<ROOM>_<TEXTURE>`.
fn sector_room(material_name: &str) -> Option<String> {
    let rest = material_name.strip_prefix("S:")?;
    let (room, _) = rest.split_once('_')?;
    (!room.is_empty()).then(|| room.to_ascii_uppercase())
}

/// Per-material data reused by every polygon that references the material.
struct MaterialInfo {
    texture: String,
    room: Option<String>,
    color: Vec4,
    material: StandardMaterial,
    collides: bool,
}

pub fn meshes_from_zengin_mesh(mesh: &zen_kit_rs::mesh::Mesh) -> ZenGinModel {
    let materials: Vec<MaterialInfo> = (0..mesh.material_count())
        .map(|index| {
            let material = mesh.material(index);
            let color = material.color();
            MaterialInfo {
                texture: material.texture(),
                room: sector_room(&material.name()),
                color: Vec4::from_array([
                    f32::from(color.x) / 255.0,
                    f32::from(color.y) / 255.0,
                    f32::from(color.z) / 255.0,
                    f32::from(color.w) / 255.0,
                ]),
                material: get_standard_material(&material),
                collides: !material.disable_collision(),
            }
        })
        .collect();

    let mut meshes: Vec<MeshData> = Vec::new();
    let mut mesh_keys: Vec<(String, Option<String>)> = Vec::new();
    // A material can feed both sector and non-sector polygons; only sector
    // polygons carry the room from the material name.
    let mut slot_plain = vec![usize::MAX; materials.len()];
    let mut slot_room = vec![usize::MAX; materials.len()];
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
        let cache = if is_sector {
            &mut slot_room
        } else {
            &mut slot_plain
        };
        let slot = if cache[material_index] == usize::MAX {
            let slot = if let Some(slot) = mesh_keys
                .iter()
                .position(|(texture, room)| texture == &info.texture && room.as_deref() == room_key)
            {
                slot
            } else {
                meshes.push(MeshData {
                    room: room_key.map(str::to_owned),
                    ..Default::default()
                });
                mesh_keys.push((info.texture.clone(), room_key.map(str::to_owned)));
                slot_material.push(usize::MAX);
                meshes.len() - 1
            };
            cache[material_index] = slot;
            slot
        } else {
            cache[material_index]
        };
        if slot_material[slot] != material_index {
            slot_material[slot] = material_index;
            meshes[slot].material = info.material.clone();
            meshes[slot].collides = info.collides;
        }

        let polygon_indices = polygon.position_indices();
        let polygon_features_indices = polygon.feature_indices();
        assert_eq!(polygon_features_indices.len(), polygon_indices.len());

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
                mesh_data.colors.push(info.color);
                mesh_data.indices.push(mesh_data.indices.len() as u32);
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
            let mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
            )
            // .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, mesh_data.colors)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh_data.vertices)
            .with_inserted_indices(Indices::U32(mesh_data.indices))
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh_data.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, mesh_data.uvs)
            .with_generated_tangents()
            .unwrap();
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
    use super::sector_room;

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
}
