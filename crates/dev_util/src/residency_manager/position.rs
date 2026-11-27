use bevy::prelude::*;

/// Integer-meter cell on the world ground plane; the height is ignored.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RoughPositionXZ {
    pub x: i32,
    pub z: i32,
}

impl RoughPositionXZ {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Rounds the world position down to its meter cell.
    pub fn from_world(world: Vec3) -> Self {
        Self {
            x: world.x.floor() as i32,
            z: world.z.floor() as i32,
        }
    }

    pub fn distance_squared(self, other: Self) -> i64 {
        let dx = i64::from(self.x) - i64::from(other.x);
        let dz = i64::from(self.z) - i64::from(other.z);
        dx * dx + dz * dz
    }

    /// Distance in meters between the two cells.
    pub fn distance(self, other: Self) -> f32 {
        (self.distance_squared(other) as f64).sqrt() as f32
    }
}

/// Residency reference point, normally the camera or player position.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewpointPosition(pub RoughPositionXZ);

impl ViewpointPosition {
    pub const fn new(x: i32, z: i32) -> Self {
        Self(RoughPositionXZ::new(x, z))
    }

    pub fn from_world(world: Vec3) -> Self {
        Self(RoughPositionXZ::from_world(world))
    }
}
