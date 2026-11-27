use bevy::prelude::*;

use super::state::ActionReplay;

/// One absolute pose of a [`CameraCurve`].
#[derive(Clone, Debug)]
pub(super) struct CameraKeyframe {
    /// Frame offset from the frame the `MoveCameraOnCurve` command ran on.
    pub(super) frame: u64,
    pub(super) translation: Vec3,
    pub(super) rotation: Quat,
}

/// Moves the camera through its keyframes over the lifetime of a replay.
#[derive(Component, Clone, Debug)]
pub(super) struct CameraCurve {
    start_frame: u64,
    keyframes: Vec<CameraKeyframe>,
}

impl CameraCurve {
    /// Frames are offsets from `start_frame`. Keyframes are sorted by frame, so
    /// the curve does not depend on the order they were authored in.
    fn new(start_frame: u64, mut keyframes: Vec<CameraKeyframe>) -> Self {
        keyframes.sort_by_key(|keyframe| keyframe.frame);
        Self {
            start_frame,
            keyframes,
        }
    }

    /// Pose at `elapsed` frames after the start, `None` while the curve is
    /// still before its first keyframe.
    fn sample(&self, elapsed: u64) -> Option<Transform> {
        let first = self.keyframes.first()?;
        let last = self.keyframes.last()?;
        if elapsed < first.frame {
            return None;
        }
        if elapsed >= last.frame {
            return Some(last.pose());
        }
        let upper = self
            .keyframes
            .iter()
            .position(|keyframe| keyframe.frame >= elapsed)?;
        if upper == 0 {
            return Some(first.pose());
        }
        let from = &self.keyframes[upper - 1];
        let to = &self.keyframes[upper];
        let span = to.frame - from.frame;
        let progress = if span == 0 {
            1.0
        } else {
            (elapsed - from.frame) as f32 / span as f32
        };
        Some(Transform {
            translation: from.translation.lerp(to.translation, progress),
            rotation: from.rotation.slerp(to.rotation, progress),
            scale: Vec3::ONE,
        })
    }

    /// Whether `elapsed` reached or passed the last keyframe.
    fn finished(&self, elapsed: u64) -> bool {
        self.keyframes
            .last()
            .is_some_and(|last| elapsed >= last.frame)
    }
}

impl CameraKeyframe {
    fn pose(&self) -> Transform {
        Transform::from_translation(self.translation).with_rotation(self.rotation)
    }
}

/// Attaches a [`CameraCurve`] to every main camera. Keyframe frames are offsets
/// from `start_frame`.
pub(super) fn apply_camera_curve(
    start_frame: u64,
    keyframes: Vec<CameraKeyframe>,
    commands: &mut Commands,
) {
    if keyframes.is_empty() {
        warn!("MoveCameraOnCurve needs at least one keyframe, ignoring");
        return;
    }
    let curve = CameraCurve::new(start_frame, keyframes);
    commands.queue(move |world: &mut World| {
        let cameras: Vec<Entity> = world
            .query_filtered::<Entity, With<Camera3d>>()
            .iter(world)
            .collect();
        if cameras.is_empty() {
            warn!("MoveCameraOnCurve: no camera found");
            return;
        }
        for camera in cameras {
            world.entity_mut(camera).insert(curve.clone());
        }
    });
}

/// Places the camera on its curve. Once the last keyframe is reached the
/// component is dropped so the free camera takes over again. A camera without
/// a [`CameraCurve`] is left untouched, so the system skips the whole frame.
pub(super) fn advance_camera_curve(
    mut commands: Commands,
    replay: Option<Res<ActionReplay>>,
    camera: Single<(Entity, &CameraCurve, &mut Transform), With<Camera3d>>,
) {
    let Some(replay) = replay else {
        return;
    };
    let (entity, curve, mut transform) = camera.into_inner();
    let elapsed = replay.frame.saturating_sub(curve.start_frame);
    let Some(pose) = curve.sample(elapsed) else {
        return;
    };
    *transform = pose;
    if curve.finished(elapsed) {
        commands.entity(entity).remove::<CameraCurve>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_keyframes() -> Vec<CameraKeyframe> {
        [0u64, 10, 20]
            .into_iter()
            .enumerate()
            .map(|(index, frame)| CameraKeyframe {
                frame,
                translation: Vec3::new(index as f32 * 10.0, 0.0, 0.0),
                rotation: Quat::IDENTITY,
            })
            .collect()
    }

    #[test]
    fn samples_the_interpolated_position() {
        let curve = CameraCurve::new(100, line_keyframes());
        let sample = |elapsed| curve.sample(elapsed).map(|pose| pose.translation.x);
        assert_eq!(sample(0), Some(0.0));
        assert_eq!(sample(5), Some(5.0));
        assert_eq!(sample(10), Some(10.0));
        assert_eq!(sample(20), Some(20.0));
        assert_eq!(sample(500), Some(20.0));
    }

    #[test]
    fn holds_before_the_first_keyframe() {
        let mut delayed = line_keyframes();
        delayed[0].frame = 4;
        let curve = CameraCurve::new(0, delayed);
        assert_eq!(curve.sample(2).map(|pose| pose.translation.x), None);
        assert_eq!(curve.sample(4).map(|pose| pose.translation.x), Some(0.0));
    }

    #[test]
    fn sorts_keyframes_by_frame() {
        let mut keyframes = line_keyframes();
        keyframes.reverse();
        let curve = CameraCurve::new(0, keyframes);
        assert_eq!(curve.keyframes[0].frame, 0);
        assert_eq!(curve.sample(5).map(|pose| pose.translation.x), Some(5.0));
    }

    #[test]
    fn finishes_at_the_last_keyframe() {
        let curve = CameraCurve::new(100, line_keyframes());
        assert!(!curve.finished(19));
        assert!(curve.finished(20));
        assert!(curve.finished(500));
    }
}
