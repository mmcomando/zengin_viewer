//! Npc armor: replaces the body mesh with the equipped armor's skinned mesh and
//! restores the body when the armor is removed.

use bevy::ecs::system::SystemParam;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;

use crate::ItemHandle;
use crate::ZenginVfs;
use crate::gameplay::objects::NpcModel;
use crate::loaders::asset_paths::mesh_model_path;
use crate::resources::{CachedAssetHandles, ZenGinModelComponent};
use crate::visual::model::ZenGinModel;
use dev_util::perf_debug;

/// Armor equipped by the npc (`EquipItem`/`Mdl_SetVisualBody`), maintained by
/// the script bridge. Always present, `None` when no armor is equipped.
#[derive(Component, Clone)]
pub struct NpcArmorItem(pub Option<ItemHandle>);

/// Armor item visual mirrored for mesh path resolution.
#[derive(Component, Clone, Default, Debug, PartialEq)]
pub struct NpcArmorVisual(pub Option<String>);

/// Body mesh child of an npc.
#[derive(Component)]
pub struct NpcBodyMarker;

/// Armor mesh child of an npc. Carries the data needed to build the skin while
/// the model asset is still loading; `ZenGinModelComponent` is added once the
/// model and the body skeleton are available.
#[derive(Component)]
pub struct ArmorVisual {
    wearer: Entity,
    item: ItemHandle,
    visual: Option<String>,
}

/// Armor whose mesh path could not be resolved, stops the materialize retry.
#[derive(Component)]
pub struct ArmorVisualFailedMarker;

/// Armor visuals still waiting for their model asset or body skeleton.
type PendingArmorVisuals<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static ArmorVisual),
    (
        Without<ZenGinModelComponent>,
        Without<ArmorVisualFailedMarker>,
    ),
>;

/// Asset resources needed to turn an [`ArmorVisual`] into a skinned mesh.
#[derive(SystemParam)]
pub struct ArmorAssets<'w> {
    vfs: Res<'w, ZenginVfs>,
    asset_server: Res<'w, AssetServer>,
    handles: ResMut<'w, CachedAssetHandles>,
    models: Res<'w, Assets<ZenGinModel>>,
    inverse_bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
}

/// Keeps one armor visual child per npc in sync with [`NpcArmorItem`] and hides
/// the body mesh while armor is equipped. Also runs when the body reappears
/// (the visual children are despawned together with it at far distance).
pub fn sync_npc_armor_visual(
    mut commands: Commands,
    changed: Query<Entity, Changed<NpcArmorItem>>,
    new_bodies: Query<&ChildOf, Added<NpcBodyMarker>>,
    npcs: Query<(&NpcArmorItem, Option<&NpcArmorVisual>)>,
    children: Query<&Children>,
    bodies: Query<(), With<NpcBodyMarker>>,
    armors: Query<&ArmorVisual>,
) {
    let _perf = perf_debug!();
    let new_body_parents = new_bodies.iter().map(ChildOf::parent);
    for entity in changed.iter().chain(new_body_parents) {
        let Ok((armor, visual)) = npcs.get(entity) else {
            continue;
        };
        reconcile_npc_armor(
            &mut commands,
            &children,
            &bodies,
            &armors,
            entity,
            armor.0.clone(),
            visual.and_then(|visual| visual.0.clone()),
        );
    }
}

/// Builds the skinned armor mesh of every [`ArmorVisual`] whose model and body
/// skeleton are available. The model is loaded asynchronously, so entries that
/// are not ready yet are retried.
pub fn materialize_armor_visuals(
    mut commands: Commands,
    mut assets: ArmorAssets,
    armors: PendingArmorVisuals,
    npcs: Query<&NpcModel>,
    children: Query<&Children>,
    bodies: Query<&ZenGinModelComponent, With<NpcBodyMarker>>,
) {
    let _perf = perf_debug!();
    for (entity, armor) in &armors {
        let Ok(npc_model) = npcs.get(armor.wearer) else {
            continue;
        };
        let Some(wearer_children) = children.get(armor.wearer).ok() else {
            continue;
        };
        let Some(body) = wearer_children.iter().find(|child| bodies.contains(*child)) else {
            continue;
        };
        let Ok(body_model) = bodies.get(body) else {
            continue;
        };
        let Some(body_bones) = body_model.bones_data.as_ref() else {
            continue;
        };

        let Some(path) = armor
            .visual
            .as_deref()
            .and_then(|visual| mesh_model_path(&assets.vfs, visual))
        else {
            warn!(
                "No armor mesh path for item({})",
                armor.item.instance_id().value()
            );
            commands.entity(entity).insert(ArmorVisualFailedMarker);
            continue;
        };
        let handle = assets.handles.get_model_handle(
            &assets.asset_server,
            &path,
            npc_model.hierarchy.as_deref(),
        );
        let Some(model) = assets.models.get(&handle) else {
            continue;
        };
        let inverse_bindposes = assets.handles.get_inverse_bindposes_handle(
            &mut assets.inverse_bindposes,
            model,
            &handle,
        );
        let joints = model
            .animation_bone_index
            .iter()
            .map(|index| body_bones.joints[*index])
            .collect();

        commands.entity(entity).insert(ZenGinModelComponent {
            model_handle: handle,
            bones_data: Some(SkinnedMesh {
                inverse_bindposes,
                joints,
            }),
            ..default()
        });
        debug!(
            "armor item({}) materialized on npc entity({:?})",
            armor.item.instance_id().value(),
            armor.wearer
        );
    }
}

fn reconcile_npc_armor(
    commands: &mut Commands,
    children: &Query<&Children>,
    bodies: &Query<(), With<NpcBodyMarker>>,
    armors: &Query<&ArmorVisual>,
    entity: Entity,
    item: Option<ItemHandle>,
    visual: Option<String>,
) {
    let wearer_children = children.get(entity).ok();
    let body =
        wearer_children.and_then(|children| children.iter().find(|child| bodies.contains(*child)));
    let armor_child =
        wearer_children.and_then(|children| children.iter().find(|child| armors.contains(*child)));
    let current_item = armor_child
        .and_then(|child| armors.get(child).ok())
        .map(|armor| armor.item.instance_id());
    let item_id = item.as_ref().map(ItemHandle::instance_id);

    if let Some(body) = body {
        let visibility = if item.is_some() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        commands.entity(body).insert(visibility);
    }

    if current_item == item_id {
        return;
    }
    if let Some(child) = armor_child {
        debug!("armor removed from npc entity({entity:?})");
        commands.entity(child).try_despawn();
    }

    let Some(item) = item else {
        return;
    };
    let item_id = item.instance_id();
    commands.spawn((
        Visibility::default(),
        Transform::IDENTITY,
        ChildOf(entity),
        ArmorVisual {
            wearer: entity,
            item,
            visual,
        },
    ));
    debug!(
        "armor item({}) equipped on npc entity({entity:?})",
        item_id.value()
    );
}
