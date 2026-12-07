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

/// Room name encoded in a sector material name, `S:<ROOM>_<TEXTURE>`.
fn sector_room(material_name: &str) -> Option<String> {
    let rest = material_name.strip_prefix("S:")?;
    let (room, _) = rest.split_once('_')?;
    (!room.is_empty()).then(|| room.to_ascii_uppercase())
}

pub fn meshes_from_zengin_mesh(mesh: &zen_kit_rs::mesh::Mesh) -> ZenGinModel {
    let mut meshes: HashMap<(String, Option<String>), MeshData> = HashMap::new();
    let material_rooms: Vec<Option<String>> = (0..mesh.material_count())
        .map(|index| sector_room(&mesh.material(index).name()))
        .collect();

    let polygons_count = mesh.polygon_count();
    for polygon_index in 0..polygons_count {
        let polygon = mesh.polygon(polygon_index);

        if polygon.is_portal() {
            // println!("Skip polygon({polygon_index}) it is portal");
            continue;
        }

        if polygon.is_occluder() {
            // println!("polygon({polygon_index}) is Occluder");
            // continue;
        }
        if polygon.is_sector() {
            // println!("polygon({polygon_index}) is Sector");
            // continue;
        }
        // if polygon.is_ouldRelight() {
        //     println!("polygon({polygon_index}) is ShouldRelight");
        // }
        if polygon.is_outdoor() {
            panic!("polygon({polygon_index}) is Outdoor");
        }
        if polygon.is_ghost_occluder() {
            panic!("polygon({polygon_index}) is GhostOccluder");
        }
        // if polygon.is_DynamicallyLit() {
        //     println!("polygon({polygon_index}) is DynamicallyLit");
        // }
        if polygon.is_lod() {
            panic!("polygon({polygon_index}) is Lod");
        }

        let polygon_indices = polygon.position_indices();
        let polygon_features_indices = polygon.feature_indices();

        assert_eq!(polygon_features_indices.len(), polygon_indices.len());

        let material_index = polygon.material_index();
        let zengin_material = mesh.material(u64::from(material_index));
        let material_color = zengin_material.color();
        let texture_path = zengin_material.texture();

        if texture_path.is_empty() {
            // println!("Skip polygon({polygon_index}) it has empty texture");
            continue;
        }

        let room = if polygon.is_sector() {
            material_rooms
                .get(material_index as usize)
                .cloned()
                .flatten()
        } else {
            None
        };
        let mesh_data = meshes
            .entry((texture_path.clone(), room.clone()))
            .or_default();
        mesh_data.room = room;

        let material_color = Vec4::from_array([
            f32::from(material_color.x) / 255.0,
            f32::from(material_color.y) / 255.0,
            f32::from(material_color.z) / 255.0,
            f32::from(material_color.w) / 255.0,
        ]);

        mesh_data.material = get_standard_material(&zengin_material);
        mesh_data.collides = !zengin_material.disable_collision();

        let triangles_num = polygon_indices.len() - 2;
        let trinagle_indices_num = 3;

        for triangle_index in 0..triangles_num {
            for index in 0..trinagle_indices_num {
                let idx = if index == 0 {
                    0
                } else {
                    triangle_index + index
                };
                let idx_feature = polygon_features_indices[idx];
                let feature = mesh.vertex(u64::from(idx_feature));
                mesh_data.uvs.push(feature.texture.to_glam());
                mesh_data.normals.push(feature.normal.to_glam());
            }
        }

        for triangle_index in 0..triangles_num {
            for index in 0..trinagle_indices_num {
                mesh_data.colors.push(material_color);
                mesh_data.indices.push(mesh_data.indices.len() as u32);

                let idx = if index == 0 {
                    0
                } else {
                    triangle_index + index
                };
                mesh_data.vertices.push(get_world_pos(
                    mesh.position(u64::from(polygon_indices[idx])).to_glam(),
                ));
            }
        }
    }

    let mut bevy_meshes: Vec<ZenGinSubMesh> = Vec::new();

    for ((texture_str, _), mesh_data) in meshes {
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
        bevy_meshes.push(ZenGinSubMesh {
            texture: get_full_texture_path(&texture_str),
            material: mesh_data.material,
            mesh,
            transform: Transform::IDENTITY,
            name: String::new(),
            collides: mesh_data.collides,
            room: mesh_data.room,
            is_skinned: false,
        });
    }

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
