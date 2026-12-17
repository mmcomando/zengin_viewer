//! Tracks visual objects whose models are still loading, counting the nearby
//! ones that are important enough to drive the streaming loading indicator.

use bevy::prelude::*;

use crate::perf_debug;
use crate::residency_manager::{
    DEFAULT_BOOST, DEFAULT_RADIUS, ResidencyManager, RoughPositionXZ, StreamingProxy,
    ViewpointPosition,
};

/// Significance threshold for important pending loads.
#[derive(Debug, Clone, Copy)]
pub struct ImportantLoadConfig {
    /// Significance (`distance / (radius * boost)`) below which a pending
    /// object counts as important.
    pub important_significance: f32,
}

/// Marker of a visual entity whose model has not finished loading.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ObjectLoadingMarker;

/// Pending visual loads and how many of them are currently important.
#[derive(Resource, Debug, Clone, Copy)]
pub struct ImportantLoadedManager {
    important_significance_squared: f32,
    important_pending: usize,
    total_pending: usize,
}

impl ImportantLoadedManager {
    pub fn new(config: ImportantLoadConfig) -> Self {
        let significance = config.important_significance;
        Self {
            important_significance_squared: significance * significance,
            important_pending: 0,
            total_pending: 0,
        }
    }

    pub fn important_pending(&self) -> usize {
        self.important_pending
    }

    pub fn total_pending(&self) -> usize {
        self.total_pending
    }

    pub fn is_active(&self) -> bool {
        self.important_pending > 0
    }

    pub fn reset(&mut self) {
        self.set_counts(0, 0);
    }

    fn set_counts(&mut self, important: usize, total: usize) {
        self.important_pending = important;
        self.total_pending = total;
    }
}

/// Recomputes the pending counters from [`ObjectLoadingMarker`] entities.
#[allow(clippy::type_complexity)]
pub fn track_important_loading(
    viewpoint: Res<ViewpointPosition>,
    residency: Res<ResidencyManager>,
    mut manager: ResMut<ImportantLoadedManager>,
    loading: Query<
        (
            Option<&RoughPositionXZ>,
            &Transform,
            Option<&StreamingProxy>,
        ),
        With<ObjectLoadingMarker>,
    >,
) {
    let _perf = perf_debug!();
    let threshold_squared = manager.important_significance_squared;
    let viewpoint = viewpoint.0;
    let mut important_pending = 0;
    let mut total_pending = 0;
    for (rough_position, transform, proxy) in &loading {
        total_pending += 1;
        let position = rough_position
            .copied()
            .unwrap_or_else(|| RoughPositionXZ::from_world(transform.translation));
        let (radius, boost) = proxy
            .and_then(|proxy| {
                Some((
                    residency.radius(proxy.handle)?,
                    residency.boost(proxy.handle)?,
                ))
            })
            .unwrap_or((DEFAULT_RADIUS, DEFAULT_BOOST));
        let effective_radius = radius * boost;
        let significance_squared =
            (position.distance_squared(viewpoint) as f32) / (effective_radius * effective_radius);
        if significance_squared < threshold_squared {
            important_pending += 1;
        }
    }
    manager.set_counts(important_pending, total_pending);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::residency_manager::{ResidencyConfig, TierConfig};

    fn test_residency_manager() -> ResidencyManager {
        ResidencyManager::new(ResidencyConfig {
            despawn_significance: 10.0,
            spawn_significance: 9.0,
            tier_hysteresis: 0.0,
            tiers: vec![TierConfig {
                max_significance: f32::INFINITY,
                period_frames: 1,
            }],
        })
    }

    fn tracker_app(important_significance: f32) -> App {
        let mut app = App::new();
        app.insert_resource(test_residency_manager());
        app.init_resource::<ViewpointPosition>();
        app.insert_resource(ImportantLoadedManager::new(ImportantLoadConfig {
            important_significance,
        }));
        app.add_systems(Update, track_important_loading);
        app
    }

    #[test]
    fn counts_important_and_total_pending_objects() {
        let mut app = tracker_app(10.0);
        app.world_mut()
            .spawn((ObjectLoadingMarker, Transform::from_xyz(15.0, 0.0, 0.0)));
        app.world_mut()
            .spawn((ObjectLoadingMarker, Transform::from_xyz(30.0, 0.0, 0.0)));

        app.update();

        let manager = app.world().resource::<ImportantLoadedManager>();
        assert_eq!(manager.important_pending(), 1);
        assert_eq!(manager.total_pending(), 2);
    }

    #[test]
    fn uses_residency_radius_and_boost() {
        let mut app = tracker_app(10.0);
        let handle = app
            .world_mut()
            .resource_mut::<ResidencyManager>()
            .add_present(RoughPositionXZ::new(8, 0));
        app.world_mut()
            .resource_mut::<ResidencyManager>()
            .set_radius(handle, 1.0);
        app.world_mut()
            .resource_mut::<ResidencyManager>()
            .set_boost(handle, 0.5);
        app.world_mut().spawn((
            ObjectLoadingMarker,
            StreamingProxy::new(handle),
            RoughPositionXZ::new(8, 0),
            Transform::from_xyz(8.0, 0.0, 0.0),
        ));

        app.update();

        let manager = app.world().resource::<ImportantLoadedManager>();
        assert_eq!(manager.important_pending(), 0);
        assert_eq!(manager.total_pending(), 1);
    }

    #[test]
    fn removing_the_marker_clears_the_counts() {
        let mut app = tracker_app(10.0);
        let entity = app
            .world_mut()
            .spawn((ObjectLoadingMarker, Transform::from_xyz(1.0, 0.0, 0.0)))
            .id();
        app.update();
        assert!(app.world().resource::<ImportantLoadedManager>().is_active());

        app.world_mut()
            .entity_mut(entity)
            .remove::<ObjectLoadingMarker>();
        app.update();

        let manager = app.world().resource::<ImportantLoadedManager>();
        assert_eq!(manager.important_pending(), 0);
        assert_eq!(manager.total_pending(), 0);
    }
}
