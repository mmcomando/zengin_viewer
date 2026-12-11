use bevy::math::Vec3;
use bevy::shape::Aabb3d;

/// Half-open point-in-box test. [`Aabb3d`] only has volume-vs-volume
/// containment, so zone and trigger areas need this helper.
pub trait Aabb3dExt {
    fn contains_point(&self, point: Vec3) -> bool;
}

impl Aabb3dExt for Aabb3d {
    fn contains_point(&self, point: Vec3) -> bool {
        point.x >= self.min.x
            && point.x < self.max.x
            && point.y >= self.min.y
            && point.y < self.max.y
            && point.z >= self.min.z
            && point.z < self.max.z
    }
}
