//! Item runtime data mirrored onto item entities and the mesh update driven by
//! it.

use bevy::prelude::*;

use crate::ZenginVfs;
use crate::loaders::asset_paths::mesh_model_path;
use crate::resources::{CachedAssetHandles, ZenGinModelComponent, ZenGinModelComponentLoaded};
use crate::script::bridge::ScriptChangesApplied;
use dev_util::perf_debug;

pub struct ItemVisualPlugin;

impl Plugin for ItemVisualPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, apply_item_visual.after(ScriptChangesApplied));
    }
}

/// Runtime data of an item instance mirrored from the script handle.
///
/// The script bridge fills this component; the visual plugin only consumes it.
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct ItemData {
    /// Instance (symbol) name.
    pub name: String,
    /// Visual set on the item instance.
    pub visual: String,
    /// Visual override (`visual_change`), takes precedence when set.
    pub visual_change: Option<String>,
}

impl ItemData {
    /// Visual used for rendering, the override when set.
    pub fn chosen_visual(&self) -> &str {
        self.visual_change.as_deref().unwrap_or(&self.visual)
    }
}

/// Rebuilds the rendered item mesh when its visual changed.
fn apply_item_visual(
    mut commands: Commands,
    vfs: Res<ZenginVfs>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    mut items: Query<(Entity, &ItemData, &mut ZenGinModelComponent), Changed<ItemData>>,
) {
    let _perf = perf_debug!();
    for (entity, data, mut model) in &mut items {
        let Some(path) = mesh_model_path(&vfs, data.chosen_visual()) else {
            warn!(
                "No mesh path for item({}) visual({})",
                data.name,
                data.chosen_visual()
            );
            continue;
        };
        let handle = handles.get_model_handle(&asset_server, &path, None);
        if model.model_handle == handle {
            continue;
        }
        model.model_handle = handle;
        commands
            .entity(entity)
            .remove::<ZenGinModelComponentLoaded>();
        commands.entity(entity).despawn_children();
    }
}
