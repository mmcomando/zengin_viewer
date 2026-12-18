//! Tracks in-game visual loads and how many important ones are still pending.

use bevy::prelude::*;
use dev_util::{
    ImportantLoadConfig, ImportantLoadedManager, ObjectLoadingMarker, ResidencySet,
    track_important_loading,
};

use crate::AppState;
use crate::AutoAnimSequencer;

use crate::gameplay::residency::RESIDENCY_SPAWN_SIGNIFICANCE;
use crate::npc_visual_spawn::NpcVisualSpawnedMarker;
use crate::resources::{ZenGinModelComponent, ZenGinModelComponentLoaded};

const IMPORTANT_DISTANCE_RATIO: f32 = 0.5;

pub(crate) struct ImportantLoadingPlugin;

impl Plugin for ImportantLoadingPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ImportantLoadedManager::new(ImportantLoadConfig {
            important_significance: RESIDENCY_SPAWN_SIGNIFICANCE * IMPORTANT_DISTANCE_RATIO,
        }));
        app.add_systems(
            Update,
            (
                finish_direct_model_loading,
                finish_npc_loading,
                cancel_failed_npc_animation,
                track_important_loading,
            )
                .chain()
                .after(ResidencySet::Tick)
                .run_if(in_state(AppState::LoadScreen).or_else(in_state(AppState::InGame))),
        );
        app.add_systems(OnExit(AppState::InGame), reset_important_loading);
    }
}

fn finish_direct_model_loading(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    loading: Query<
        (
            Entity,
            &ZenGinModelComponent,
            Has<ZenGinModelComponentLoaded>,
        ),
        With<ObjectLoadingMarker>,
    >,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, model, loaded) in &loading {
        if loaded || asset_server.load_state(model.model_handle.id()).is_failed() {
            commands.entity(entity).remove::<ObjectLoadingMarker>();
        }
    }
}

#[allow(clippy::type_complexity)]
fn finish_npc_loading(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    loading: Query<(Entity, Option<&Children>), With<ObjectLoadingMarker>>,
    npc_visual_spawned: Query<(), With<NpcVisualSpawnedMarker>>,
    children_query: Query<&Children>,
    models: Query<(&ZenGinModelComponent, Has<ZenGinModelComponentLoaded>)>,
    direct_models: Query<(), With<ZenGinModelComponent>>,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, children) in &loading {
        if npc_visual_spawned.get(entity).is_err() || direct_models.get(entity).is_ok() {
            continue;
        }
        let still_loading = children.is_some_and(|children| {
            any_descendant_model_loading(children, &children_query, &models, &asset_server)
        });
        if !still_loading {
            commands.entity(entity).remove::<ObjectLoadingMarker>();
        }
    }
}

#[allow(clippy::type_complexity)]
fn cancel_failed_npc_animation(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    loading: Query<
        (Entity, &AutoAnimSequencer),
        (
            With<ObjectLoadingMarker>,
            Without<NpcVisualSpawnedMarker>,
            Without<ZenGinModelComponent>,
        ),
    >,
) {
    let _perf = dev_util::perf_debug!();
    for (entity, sequencer) in &loading {
        if asset_server
            .load_state(sequencer.current_animation().id())
            .is_failed()
        {
            commands.entity(entity).remove::<ObjectLoadingMarker>();
        }
    }
}

fn reset_important_loading(mut manager: ResMut<ImportantLoadedManager>) {
    manager.reset();
}

fn any_descendant_model_loading(
    children: &Children,
    children_query: &Query<&Children>,
    models: &Query<(&ZenGinModelComponent, Has<ZenGinModelComponentLoaded>)>,
    asset_server: &AssetServer,
) -> bool {
    children.iter().any(|child| {
        let model_loading = models.get(child).is_ok_and(|(model, loaded)| {
            !loaded && !asset_server.load_state(model.model_handle.id()).is_failed()
        });
        model_loading
            || children_query.get(child).is_ok_and(|child_children| {
                any_descendant_model_loading(child_children, children_query, models, asset_server)
            })
    })
}
