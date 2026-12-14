use avian3d::prelude::LinearVelocity;
use bevy::prelude::*;
use dev_util::perf_debug;

use crate::NpcWeaponMode;
use crate::common::face_direction_quat;
use zengin_protocol::WeaponMode;

use super::AutoAnimSequencer;
use super::selection::DesiredAnimation;

/// Yaw turn speed of the model while following the movement intent, radians
/// per second.
const TURN_SPEED: f32 = 6.0;

/// Yaw turn speed while turning in place with fists, radians per second
/// (Gothic's 90 degrees).
const TURN_IN_PLACE_SPEED_FISTS: f32 = std::f32::consts::FRAC_PI_2;

/// Yaw turn speed while turning in place with a weapon drawn, radians per
/// second (Gothic's 180 degrees).
const TURN_IN_PLACE_SPEED_ARMED: f32 = std::f32::consts::PI;

/// Rotates the entity towards its stored movement direction. The capsule is
/// symmetric, so driving the physics body's yaw for facing is safe.
pub(super) fn update_model_facing(
    time: Res<Time>,
    mut sequencers: Query<(
        &AutoAnimSequencer,
        &mut Transform,
        Option<&NpcWeaponMode>,
        Option<&mut LinearVelocity>,
    )>,
) {
    let perf = perf_debug!();
    let delta = time.delta_secs();
    for (seq, mut tr, weapon_mode, velocity) in &mut sequencers {
        perf.increment_tag("sequencers", 1);
        if let Some(direction) = seq.direction {
            let target = face_direction_quat(direction);
            let speed = model_turn_speed(seq, weapon_mode);
            tr.rotation = tr.rotation.slerp(target, (speed * delta).min(1.0));
        }
        if let Some(mut velocity) = velocity {
            velocity.x = 0.0;
            velocity.z = 0.0;
        }
    }
}

/// Yaw turn speed of the model: idle turning follows the camera slowly, the
/// movement intent turns fast.
fn model_turn_speed(seq: &AutoAnimSequencer, weapon_mode: Option<&NpcWeaponMode>) -> f32 {
    match seq.desired {
        Some(DesiredAnimation::Stand | DesiredAnimation::Turn(_)) => {
            match weapon_mode.map(|mode| mode.0) {
                Some(WeaponMode::Melee | WeaponMode::Ranged) => TURN_IN_PLACE_SPEED_ARMED,
                Some(WeaponMode::Fists) | None => TURN_IN_PLACE_SPEED_FISTS,
            }
        }
        Some(
            DesiredAnimation::Run
            | DesiredAnimation::Walk
            | DesiredAnimation::Sneak
            | DesiredAnimation::MoveBack
            | DesiredAnimation::Fire
            | DesiredAnimation::Dead
            | DesiredAnimation::Unconscious
            | DesiredAnimation::MeleeAttack(_)
            | DesiredAnimation::Parade
            | DesiredAnimation::StrafeLeft
            | DesiredAnimation::StrafeRight,
        )
        | None => TURN_SPEED,
    }
}
