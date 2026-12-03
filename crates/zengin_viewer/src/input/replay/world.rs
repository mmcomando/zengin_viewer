use bevy::prelude::*;

use zengin_world::PlayerCharacter;

/// Builds a quaternion from degrees labeled by axis:
/// `(x = pitch, y = yaw, z = roll)`, applied as yaw around Y first, then
/// pitch around X, then roll around Z (the standard camera convention).
pub(super) fn rotation_from_degrees(rotation: Vec3) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        rotation.y.to_radians(),
        rotation.x.to_radians(),
        rotation.z.to_radians(),
    )
}

/// Teleports the player entity to `translation` (model root/feet) with
/// `rotation` in axis-labeled degrees `(x = pitch, y = yaw, z = roll)`.
pub(super) fn teleport_player(
    player: &mut Query<&mut Transform, (With<PlayerCharacter>, Without<Camera3d>)>,
    translation: Vec3,
    rotation: Vec3,
) {
    let Ok(mut transform) = player.single_mut() else {
        warn!("Replay teleport failed: no player character found");
        return;
    };
    transform.translation = translation;
    transform.rotation = rotation_from_degrees(rotation);
}

/// Sets the camera to `translation` with `rotation` in axis labeled degrees
/// `(x = pitch, y = yaw, z = roll)`.
pub(super) fn set_camera_location(
    camera: &mut Query<&mut Transform, (With<Camera3d>, Without<PlayerCharacter>)>,
    translation: Vec3,
    rotation: Vec3,
) {
    let Ok(mut transform) = camera.single_mut() else {
        warn!("Replay set camera location failed: no camera found");
        return;
    };
    transform.translation = translation;
    transform.rotation = rotation_from_degrees(rotation);
}
