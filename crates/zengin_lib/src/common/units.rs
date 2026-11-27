use bevy::prelude::*;

/// zenkit cords have mirrored X compared to bevy
pub const MIRROR_X: bool = true;

/// Zentg (Gothic) game units per Bevy world unit (meter). World positions are
/// scaled down by this when loaded.
pub const ZENGIN_UNITS_PER_WORLD_UNIT: f32 = 100.0;

/// Converts a Bevy length (world units/meters) to engine (zengin) game units.
pub fn to_zengin_units(world_units: f32) -> f32 {
    world_units * ZENGIN_UNITS_PER_WORLD_UNIT
}

/// Converts an engine (zengin) length to Bevy world units (meters).
pub fn to_world_units(zengin_units: f32) -> f32 {
    zengin_units / ZENGIN_UNITS_PER_WORLD_UNIT
}

pub fn get_world_transform(zengin_mat: Mat4) -> Transform {
    let tr = Transform::from_matrix(zengin_mat);
    let pos = get_world_pos(tr.translation);
    let rot = get_world_quat(tr.rotation);
    Transform::from_translation(pos).with_rotation(rot)
}

pub fn get_world_pos(mut zengin_pos: Vec3) -> Vec3 {
    // X cords are mirrored
    if MIRROR_X {
        zengin_pos.x = -zengin_pos.x;
    }
    // World units are different
    zengin_pos.map(to_world_units)
}

pub fn get_world_quat(mut quat: Quat) -> Quat {
    if MIRROR_X {
        // Do to X cords being mirrored we also have to modify rotation
        quat.y = -quat.y;
        quat.z = -quat.z;
    }
    quat
}

pub fn get_world_rot(rot_mat: Mat3) -> Quat {
    let quat = Quat::from_mat3(&rot_mat);
    get_world_quat(quat)
}

/// Rotation facing the given 2D direction (gothic X, Z), following the Gothic
/// NPC angle convention facing angle is "90deg + atan2(z, x)" ("-90deg" for a zero direction) and the model is
/// rotated by "180deg - angle" around Y.
pub fn get_world_dir_quat(dir_2d: Vec2) -> Quat {
    let yaw = dir_2d.to_angle() - std::f32::consts::FRAC_PI_2;
    // `get_world_quat` negates the Y rotation, hence the negated yaw passed in.
    get_world_quat(Quat::from_rotation_y(-yaw))
}

/// Offset from `from` to `to` with the vertical component dropped.
pub fn horizontal_offset(from: Vec3, to: Vec3) -> Vec3 {
    let offset = to - from;
    Vec3::new(offset.x, 0.0, offset.z)
}

/// Rotation making an npc model face the given Bevy-space horizontal direction
/// (from the npc toward its target). Uses the same convention as waypoint
/// placement, so it only produces a yaw.
pub fn face_direction_quat(direction: Vec3) -> Quat {
    let x = if MIRROR_X { -direction.x } else { direction.x };
    get_world_dir_quat(Vec2::new(x, direction.z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_direction_quat_faces_the_given_direction() {
        let directions = [
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::X,
            Vec3::NEG_X,
            Vec3::new(1.0, 0.0, 1.0).normalize(),
            Vec3::new(-3.0, 0.0, 2.0).normalize(),
        ];
        for direction in directions {
            let facing = face_direction_quat(direction) * Vec3::Z;
            assert!(
                facing.abs_diff_eq(direction, 1e-4),
                "facing {facing:?} does not match {direction:?}"
            );
        }
    }

    #[test]
    fn mover_keyframe_rotation_matches_the_vob_rest_pose() {
        use crate::loaders::ZenginQuatToGlam;

        // NW_MISC_WINDMILL_ROTOR_01: the vob rotation and keyframe 0 describe
        // the same orientation. The keyframe quaternion is transposed relative
        // to the vob matrix, hence the conjugation.
        let vob = Mat3::from_cols(
            Vec3::new(0.017, -0.105, 0.994),
            Vec3::new(0.002, 0.995, 0.105),
            Vec3::new(-1.000, 0.000, 0.017),
        );
        let keyframe = zen_kit_rs::misc::Quat::from_xyzw(-0.037, 0.700, 0.037, 0.712);

        let from_vob = get_world_rot(vob);
        let from_keyframe = get_world_quat(keyframe.to_glam().conjugate());
        assert!(
            from_vob.dot(from_keyframe).abs() > 0.9995,
            "keyframe rotation must match the vob rest pose: {from_vob:?} vs {from_keyframe:?}"
        );
    }
}
