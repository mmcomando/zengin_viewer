//! Fog zones (`zCZoneZFog`): the zone containing the player drives the camera
//! `DistanceFog`, with the default zone as fallback.

use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy::shape::Aabb3d;

use crate::AppState;
use crate::common::Aabb3dExt;
use crate::common::FogZone;
use crate::world_entity::PlayerCharacter;

pub struct ZonesPlugin;

impl Plugin for ZonesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DefaultFogZone>();
        app.add_systems(Update, apply_fog.run_if(in_state(AppState::InGame)));
    }
}

/// A fog zone spawned from the loaded world.
#[derive(Component, Clone, Debug)]
pub struct FogZoneVolume {
    pub zone: FogZone,
    /// File order; the last zone containing the player wins.
    pub order: usize,
}

/// Fallback used when no fog zone contains the player.
#[derive(Resource, Default, Debug)]
pub struct DefaultFogZone(pub Option<FogZone>);

/// Fog that leaves the scene unchanged. Bevy folds the color alpha into the
/// fog mix, so a transparent color disables it.
pub(crate) fn hidden_distance_fog() -> DistanceFog {
    DistanceFog {
        color: Color::NONE,
        directional_light_color: Color::NONE,
        ..default()
    }
}

/// Time over which a fog-settings change settles (about 95% once elapsed).
const FOG_TRANSITION_SECS: f32 = 10.0;

/// Global scale applied to authored fog distances.
const FOG_DISTANCE_SCALE: f32 = 3.0;

/// Fraction of the fog end distance where the gradient starts.
const FOG_START_RATIO: f32 = 0.5;

#[derive(Clone, Copy)]
struct FogTarget {
    color: Srgba,
    start: f32,
    end: f32,
}

fn apply_fog(
    time: Res<Time>,
    zones: Query<&FogZoneVolume>,
    default: Res<DefaultFogZone>,
    player: Single<&Transform, With<PlayerCharacter>>,
    mut camera: Single<&mut DistanceFog, With<Camera3d>>,
) {
    let active = zones
        .iter()
        .filter(|volume| volume.zone.bounds.contains_point(player.translation))
        .max_by_key(|volume| volume.order)
        .map(|volume| &volume.zone)
        .or(default.0.as_ref());

    let current_color = camera.color.to_srgba();
    let (current_start, current_end) = match &camera.falloff {
        FogFalloff::Linear { start, end } => (*start, *end),
        FogFalloff::Exponential { .. }
        | FogFalloff::ExponentialSquared { .. }
        | FogFalloff::Atmospheric { .. } => (0.0, 100.0),
    };
    let target = match active {
        Some(zone) => {
            let end = (zone_visibility(zone, player.translation) * FOG_DISTANCE_SCALE).max(1.0);
            FogTarget {
                color: zone.color,
                start: end * FOG_START_RATIO,
                end,
            }
        }
        None => FogTarget {
            color: Srgba::NONE,
            start: current_start,
            end: current_end,
        },
    };

    let blend = 1.0 - (-3.0 * time.delta_secs() / FOG_TRANSITION_SECS).exp();
    let lerp = |from: f32, to: f32| from + (to - from) * blend;
    **camera = DistanceFog {
        color: Color::from(Srgba::new(
            lerp(current_color.red, target.color.red),
            lerp(current_color.green, target.color.green),
            lerp(current_color.blue, target.color.blue),
            lerp(current_color.alpha, target.color.alpha),
        )),
        directional_light_color: Color::NONE,
        directional_light_exponent: 0.0,
        falloff: FogFalloff::Linear {
            start: lerp(current_start, target.start),
            end: lerp(current_end, target.end),
        },
    };
}

/// Visibility distance at `position` inside `zone`. `range_center` is the
/// distance at the zone center, `inner_range` the fraction of it left at the
/// zone boundary; the value interpolates linearly between the two.
fn zone_visibility(zone: &FogZone, position: Vec3) -> f32 {
    zone_range(&zone.bounds, zone.range_center, zone.inner_range, position)
}

fn zone_range(bounds: &Aabb3d, range_center: f32, inner_range: f32, position: Vec3) -> f32 {
    let min: Vec3 = bounds.min.into();
    let max: Vec3 = bounds.max.into();
    let center = (min + max) * 0.5;
    let half = (max - min) * 0.5;
    let axis = |offset: f32, half: f32| {
        if half > 1e-3 {
            (offset.abs() / half).min(1.0)
        } else {
            0.0
        }
    };
    let edge = axis(position.x - center.x, half.x).max(axis(position.z - center.z, half.z));
    range_center * (inner_range + (1.0 - inner_range) * (1.0 - edge))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::color::Srgba;
    use bevy::shape::Aabb3d;

    fn zone(range_center: f32, inner_range: f32) -> FogZone {
        FogZone {
            bounds: Aabb3d::from_min_max(Vec3::splat(-10.0), Vec3::splat(10.0)),
            range_center,
            inner_range,
            color: Srgba::WHITE,
            fade_out_sky: false,
            override_color: false,
        }
    }

    #[test]
    fn visibility_is_max_at_the_center_and_inner_at_the_edge() {
        let zone = zone(100.0, 0.5);
        assert!((zone_visibility(&zone, Vec3::ZERO) - 100.0).abs() < 0.01);
        let edge = zone_visibility(&zone, Vec3::new(10.0, 0.0, 0.0));
        assert!((edge - 50.0).abs() < 0.01, "edge={edge}");
    }
}
