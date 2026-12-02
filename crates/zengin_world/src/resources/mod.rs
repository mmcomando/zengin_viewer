//! Zengin resources: asset loading setup, cached handles and model entity
//! spawning systems.

pub(crate) mod handles;
pub(crate) mod model_spawn;

use bevy::prelude::*;
use dev_util::ResidencySet;

use crate::AnimationData;
use crate::loaders::animation::ZenGinAnimationLoader;
use crate::loaders::model::ZenGinModelLoader;
use crate::loaders::texture::ZenGinTextureLoader;
use crate::visual::model::ZenGinModel;

pub use handles::{CachedAssetHandles, NamedModels};
pub use model_spawn::{
    ARROW, DYNAMIC_OBJECT, NPC_BODY, SELECTABLE, SKINNED_MESH_BOUNDS_MARGIN, STATIC_OBJECT,
    WAYPOINT, ZenGinModelComponent, ZenGinModelComponentLoaded, create_skinned_mesh_data,
};

#[derive(Default)]
pub struct ZenGinInsertResources;

impl Plugin for ZenGinInsertResources {
    fn build(&self, app: &mut App) {
        app.insert_resource(CachedAssetHandles::default());
        app.init_resource::<NamedModels>();
        app.init_asset::<ZenGinModel>();
        app.init_asset::<AnimationData>();

        app.init_asset_loader::<ZenGinTextureLoader>();
        app.init_asset_loader::<ZenGinModelLoader>();
        app.init_asset_loader::<ZenGinAnimationLoader>();

        app.add_systems(
            Update,
            model_spawn::convert_zengin_model_to_entities
                .run_if(model_spawn::run_convert_zengin_model_to_entities)
                // Residency despawns happen after the tick; queue model inserts
                // before those despawn commands so they apply to a live entity.
                .before(ResidencySet::Tick),
        );
    }
}
