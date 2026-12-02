//! Engine/world unit conversion shared with the world layer.

use glam::Vec3;

/// Zentg (Gothic) game units per world unit (meter). World positions are
/// scaled down by this when loaded.
pub const ZENGIN_UNITS_PER_WORLD_UNIT: f32 = 100.0;

/// Converts a world length (meters) to engine (zengin) game units.
pub fn to_zengin_units(world_units: f32) -> f32 {
    world_units * ZENGIN_UNITS_PER_WORLD_UNIT
}

/// Converts an engine (zengin) length to world units (meters).
pub fn to_world_units(zengin_units: f32) -> f32 {
    zengin_units / ZENGIN_UNITS_PER_WORLD_UNIT
}

/// Horizontal (XZ) offset from `from` to `to`.
pub fn horizontal_offset(from: Vec3, to: Vec3) -> Vec3 {
    let offset = to - from;
    Vec3::new(offset.x, 0.0, offset.z)
}
