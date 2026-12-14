use bevy::prelude::*;
use bevy_hanabi::{EffectSpawner, ParticleEffect};

use crate::GameNpc;
use crate::resources::ZenGinModelComponent;
use dev_util::perf_debug;
use dev_util::statistics::RefreshStatistics;

/// Counts zengin models and npcs for the debug UI.
pub struct StatisticsZenginPlugin;
impl Plugin for StatisticsZenginPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StatisticsZengin>();
        app.add_message::<RefreshStatistics>();
        app.add_systems(
            Update,
            zengin_model_added.run_if(on_message::<RefreshStatistics>),
        );
        app.add_systems(Update, npc_added.run_if(on_message::<RefreshStatistics>));
        app.add_systems(Update, particle_statistics);
    }
}

#[derive(Resource, Default)]
pub struct StatisticsZengin {
    pub zengin_models: i64,
    pub zengin_models_visible: i64,
    pub npcs: i64,
    pub npcs_visible: i64,
    pub particle_emitters: i64,
    pub particle_emitters_visible: i64,
    pub particle_emitters_running: i64,
    pub particles_spawned_per_frame: i64,
}

fn zengin_model_added(
    mut statistics: ResMut<StatisticsZengin>,
    query: Query<&Visibility, With<ZenGinModelComponent>>,
) {
    let _perf = perf_debug!();
    statistics.zengin_models = 0;
    statistics.zengin_models_visible = 0;
    for visibility in &query {
        statistics.zengin_models += 1;
        statistics.zengin_models_visible += i64::from(*visibility != Visibility::Hidden);
    }
}

fn npc_added(mut statistics: ResMut<StatisticsZengin>, query: Query<&Visibility, With<GameNpc>>) {
    let _perf = perf_debug!();
    statistics.npcs = 0;
    statistics.npcs_visible = 0;
    for visibility in &query {
        statistics.npcs += 1;
        statistics.npcs_visible += i64::from(*visibility != Visibility::Hidden);
    }
}

/// Recounts the particle emitters every frame, since emission is transient.
fn particle_statistics(
    mut statistics: ResMut<StatisticsZengin>,
    query: Query<(&Visibility, Option<&EffectSpawner>), With<ParticleEffect>>,
) {
    let _perf = perf_debug!();
    statistics.particle_emitters = 0;
    statistics.particle_emitters_visible = 0;
    statistics.particle_emitters_running = 0;
    statistics.particles_spawned_per_frame = 0;
    for (visibility, spawner) in &query {
        statistics.particle_emitters += 1;
        statistics.particle_emitters_visible += i64::from(*visibility != Visibility::Hidden);
        let Some(spawner) = spawner else {
            continue;
        };
        if spawner.active && !spawner.has_completed() {
            statistics.particle_emitters_running += 1;
        }
        statistics.particles_spawned_per_frame += i64::from(spawner.spawn_count);
    }
}
