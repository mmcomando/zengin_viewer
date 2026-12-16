use bevy::{
    anti_alias::smaa::Smaa,
    camera_controller::free_camera::{FreeCamera, FreeCameraPlugin, FreeCameraState},
    input::mouse::AccumulatedMouseMotion,
    pbr::{ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel},
    prelude::*,
};

use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};

use crate::AppState;
use crate::PlayerCharacter;
use crate::STATIC_OBJECT;
use crate::dialog::camera::DialogShotPose;
use crate::face_direction_quat;
use crate::gameplay::character::PLAYER_MODEL_ROOT_TO_CAPSULE_CENTER;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use dev_util::perf_debug;
use input_core::{
    CameraSwitchedToThirdPerson, EditorAction, EditorInputMarker, GameplayAction,
    GameplayInputMarker,
};
use leafwing_input_manager::prelude::ActionState;

/// Camera controllers, third-person rotation, dialog shots and editor mode.
pub struct CameraPlugin {
    /// Spawns the main 3D camera at startup. Off when another plugin provides
    /// the camera, e.g. XR.
    pub spawn_camera: bool,
}

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FreeCameraPlugin);
        app.add_message::<CameraSwitchedToThirdPerson>();
        app.insert_resource(CameraResource::default());
        app.init_resource::<EditorMode>();
        app.add_message::<TeleportToLocation>();
        // Apply the editor mode right after the toggle flips it, so the camera
        // consumers of this frame already see the new controller.
        app.add_systems(
            PreUpdate,
            apply_editor_mode
                .after(camera_toggle_input)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            (
                apply_editor_mode,
                sync_free_camera_enabled,
                sync_third_person_cursor,
            )
                .chain(),
        );
        app.add_systems(
            Update,
            (rotate_third_person_camera, rotate_third_person_camera_mouse)
                .before(camera_movement_system)
                .run_if(use_third_person_camera)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            update_dialog_camera
                .run_if(|info: Res<CameraResource>| info.current_camera == CurrentCamera::Dialog),
        );
        app.add_systems(Update, apply_teleport_requests);

        if self.spawn_camera {
            app.add_systems(Startup, spawn_camera);
        }
    }
}

#[derive(Resource, Default)]
pub struct CameraResource {
    current_camera: CurrentCamera,
    /// Fixed camera placement chosen by the dialog shot system.
    dialog_pose: Option<DialogShotPose>,
}

impl CameraResource {
    /// Controller that currently owns the camera transform.
    pub fn current(&self) -> CurrentCamera {
        self.current_camera
    }

    /// Places the camera at the given dialog shot, switching to the dialog
    /// camera controller.
    pub fn set_dialog_shot(&mut self, pose: DialogShotPose) {
        self.current_camera = CurrentCamera::Dialog;
        self.dialog_pose = Some(pose);
    }

    /// Switches to the third person camera following the player.
    pub fn set_third_person_camera(&mut self) {
        self.current_camera = CurrentCamera::ThirdPerson;
    }

    /// Switches to the free camera, the player stops controlling it.
    pub fn set_free_camera(&mut self) {
        self.current_camera = CurrentCamera::Free;
    }

    /// Whether the free (editor) camera currently owns the view.
    pub fn is_free_camera(&self) -> bool {
        self.current_camera == CurrentCamera::Free
    }
}
/// Which controller currently owns the camera transform. The free camera
/// controller is enabled only in `Free` mode and the cursor is locked and
/// hidden in `ThirdPerson`; otherwise the camera modes fight over the
/// transform.
#[derive(Default, PartialEq, Clone, Copy)]
pub enum CurrentCamera {
    #[default]
    Free,
    ThirdPerson,
    Dialog,
}

/// Whether the editor mode is active. It is the source of truth for the free
/// camera: while enabled, [`CameraResource`] always ends up on the free camera,
/// and while disabled the free camera is never left in control.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    /// Debugging with the free camera, no character control.
    #[default]
    Enabled,
    /// Normal gameplay with the third person camera.
    Disabled,
}

impl EditorMode {
    pub fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }

    pub fn toggle(&mut self) {
        *self = match self {
            Self::Enabled => Self::Disabled,
            Self::Disabled => Self::Enabled,
        };
    }
}

/// Rotation speed of the third person camera, radians per second.
const THIRD_PERSON_ROTATE_SPEED: f32 = 2.0;
/// Pitch limits of the third person camera, keeps the camera from flipping.
const THIRD_PERSON_PITCH_LIMIT: f32 = 1.4;
/// Rotation speed of the third person camera mouse movement, radians per
/// pixel of mouse movement.
const THIRD_PERSON_MOUSE_SENSITIVITY: f32 = 0.003;
/// Maximum distance of the third person camera from the player.
const MAX_CAM_DISTANCE: f32 = 6.0;
/// Safety margin subtracted from the camera collision distance so the near
/// plane does not touch the hit surface.
const CAM_COLLISION_MARGIN: f32 = 0.3;
/// Smallest allowed camera distance, keeps the camera from reaching the pivot
/// when the player is very close to geometry.
const MIN_CAM_DISTANCE: f32 = 0.5;
/// Height of the camera pivot above the capsule center.
const CAM_PIVOT_BODY_HEIGHT: f32 = 1.3;
/// Height of the camera pivot above the player entity origin (model root).
const CAM_PIVOT_HEIGHT: f32 = CAM_PIVOT_BODY_HEIGHT + PLAYER_MODEL_ROOT_TO_CAPSULE_CENTER;

/// Saved location the debug UI can teleport the player and camera to.
pub struct TeleportLocation {
    pub name: &'static str,
    /// Ground position the player is moved to.
    pub player: Vec3,
    /// Camera position at the location.
    pub camera_position: Vec3,
    /// Point the camera looks at.
    pub camera_look_at: Vec3,
}

/// Saved locations, gathered from the spawn positions tried by hand.
pub const TELEPORT_LOCATIONS: &[TeleportLocation] = &[
    TeleportLocation {
        name: "Xardas Tower",
        player: Vec3::new(-299.0, 52.5, -157.1),
        camera_position: Vec3::new(-299.0, 55.0, -154.5),
        camera_look_at: Vec3::new(-297.4256, 52.482_346, -159.4824),
    },
    TeleportLocation {
        name: "Khorinis",
        player: Vec3::ZERO,
        camera_position: Vec3::new(40.0, 20.0, -10.0),
        camera_look_at: Vec3::ZERO,
    },
    TeleportLocation {
        name: "Khorinis Port",
        player: Vec3::new(-2.0, 0.0, -8.0),
        camera_position: Vec3::new(-3.0, 1.0, -3.0),
        camera_look_at: Vec3::new(-2.0, 0.0, -8.0),
    },
];

/// Teleports the player and camera to the saved location at `index` of
/// [`TELEPORT_LOCATIONS`], sent by the debug UI.
#[derive(Message)]
pub struct TeleportToLocation(pub usize);

fn spawn_camera(mut commands: Commands) {
    let _perf = perf_debug!();
    commands.spawn((
        Smaa::default(),
        Msaa::Off,
        // Msaa::Sample4,
        // TemporalAntiAliasing::default(),
        ScreenSpaceAmbientOcclusion {
            quality_level: ScreenSpaceAmbientOcclusionQualityLevel::Ultra,
            ..default()
        },
        Camera3d::default(),
        crate::areas::hidden_distance_fog(),
        // World units are meters, the ears sit a human head apart so spatial
        // sounds pan by their real direction.
        SpatialListener::new(0.3),
        Transform::from_xyz(-3.0, 1.0, -3.0).looking_at(
            Vec3 {
                x: -2.0,
                y: 0.0,
                z: -8.0,
            },
            Vec3::Y,
        ),
        FreeCamera {
            sensitivity: 0.2,
            friction: 25.0,
            walk_speed: 20.0,
            run_speed: 100.0,
            // Colemak
            key_back: KeyCode::KeyR,
            key_right: KeyCode::KeyS,
            key_up: KeyCode::KeyF,
            ..default()
        },
    ));
}

/// Applies the teleport requests of the debug UI to the player body and the
/// camera.
fn apply_teleport_requests(
    mut teleports: MessageReader<TeleportToLocation>,
    mut player: Query<&mut Transform, (With<PlayerCharacter>, Without<Camera3d>)>,
    mut camera: Query<&mut Transform, (With<Camera3d>, Without<PlayerCharacter>)>,
) {
    let _perf = perf_debug!();
    for teleport in teleports.read() {
        let Some(location) = TELEPORT_LOCATIONS.get(teleport.0) else {
            warn!(
                "Teleport index {} is outside of TELEPORT_LOCATIONS, ignoring",
                teleport.0
            );
            continue;
        };
        apply_teleport_location(location, &mut camera, &mut player);
    }
}

fn apply_teleport_location(
    location: &TeleportLocation,
    camera: &mut Query<&mut Transform, (With<Camera3d>, Without<PlayerCharacter>)>,
    player: &mut Query<&mut Transform, (With<PlayerCharacter>, Without<Camera3d>)>,
) {
    if let Ok(mut transform) = camera.single_mut() {
        *transform = Transform::from_translation(location.camera_position)
            .looking_at(location.camera_look_at, Vec3::Y);
    } else {
        warn!("Teleport to {} failed: no camera found", location.name);
    }
    if let Ok(mut transform) = player.single_mut() {
        let direction = (location.camera_look_at - location.camera_position).normalize_or_zero();
        // Teleport locations place the entity origin, which is the model
        // root (feet).
        transform.translation = location.player;
        transform.rotation = face_direction_quat(direction);
    } else {
        warn!(
            "Teleport to {} failed: no player character found",
            location.name
        );
    }
}

pub(crate) fn use_third_person_camera(info: Res<CameraResource>) -> bool {
    info.current_camera == CurrentCamera::ThirdPerson
}

/// Keeps [`CameraResource`] consistent with [`EditorMode`].
fn apply_editor_mode(editor_mode: Res<EditorMode>, mut camera: ResMut<CameraResource>) {
    let _perf = perf_debug!();
    match *editor_mode {
        EditorMode::Enabled => {
            if camera.current() != CurrentCamera::Free {
                camera.set_free_camera();
            }
        }
        EditorMode::Disabled => {
            if camera.current() == CurrentCamera::Free {
                camera.set_third_person_camera();
            }
        }
    }
}

fn sync_free_camera_enabled(
    info: Res<CameraResource>,
    mut query: Query<&mut FreeCameraState, With<Camera3d>>,
) {
    let _perf = perf_debug!();
    let Ok(mut state) = query.single_mut() else {
        return;
    };
    let enabled = info.current_camera == CurrentCamera::Free;
    if state.enabled != enabled {
        state.enabled = enabled;
    }
}
fn sync_third_person_cursor(
    info: Res<CameraResource>,
    mut windows: Query<(&mut Window, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let _perf = perf_debug!();
    let Ok((_, mut cursor)) = windows.single_mut() else {
        return;
    };
    let third_person = use_third_person_camera(info);
    let locked = cursor.grab_mode == CursorGrabMode::Locked;
    if third_person == locked {
        return;
    }
    if third_person {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    } else {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

/// Rotates the third person camera with the `RotateCamera` action. The
/// camera position follows from its rotation in
/// [`camera_movement_system`].
fn rotate_third_person_camera(
    time: Res<Time>,
    action_state: Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>,
    mut camera_query: Query<&mut Transform, With<Camera3d>>,
) -> Result<(), BevyError> {
    let _perf = perf_debug!();
    let direction = action_state.axis_pair(&GameplayAction::RotateCamera);
    if direction.length_squared() < 0.01 {
        return Ok(());
    }

    let delta = THIRD_PERSON_ROTATE_SPEED * time.delta_secs();
    let mut transform = camera_query.single_mut()?;
    rotate_camera_transform(&mut transform, direction * delta);
    Ok(())
}

/// Rotates the third person camera with mouse movement.
fn rotate_third_person_camera_mouse(
    mouse_motion: Res<AccumulatedMouseMotion>,
    mut camera_query: Query<&mut Transform, With<Camera3d>>,
) -> Result<(), BevyError> {
    let _perf = perf_debug!();
    if mouse_motion.delta == Vec2::ZERO {
        return Ok(());
    }

    let mut transform = camera_query.single_mut()?;
    // TODO seems like y invert should be somewhere in input settings
    // Mouse y is inverted: moving the mouse up should look up. Side rotation
    // (x) keeps its direction.
    rotate_camera_transform(
        &mut transform,
        Vec2::new(mouse_motion.delta.x, -mouse_motion.delta.y) * THIRD_PERSON_MOUSE_SENSITIVITY,
    );
    Ok(())
}

/// Rotates the camera transform by `delta` (x: yaw, y: pitch in radians).
fn rotate_camera_transform(transform: &mut Transform, delta: Vec2) {
    let (yaw, pitch, _roll) = transform.rotation.to_euler(EulerRot::YXZ);
    // Looking right means rotating around Y by a negative angle.
    let yaw = yaw - delta.x;
    // Positive pitch looks up.
    let pitch = (pitch + delta.y).clamp(-THIRD_PERSON_PITCH_LIMIT, THIRD_PERSON_PITCH_LIMIT);
    transform.rotation = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0);
}

pub fn update_dialog_camera(
    info: Res<CameraResource>,
    mut camera_query: Query<&mut Transform, With<Camera3d>>,
) {
    let _perf = perf_debug!();
    let Some(pose) = info.dialog_pose else {
        return;
    };
    let Ok(mut camera_transform) = camera_query.single_mut() else {
        return;
    };
    camera_transform.translation = pose.camera;
    camera_transform.look_at(pose.look_at, Vec3::Y);
}

/// Toggles [`EditorMode`]. Leaving editor mode places the player at the free
/// camera position so gameplay continues where the camera was looking.
#[allow(clippy::type_complexity)]
pub fn camera_toggle_input(
    mut editor_mode: ResMut<EditorMode>,
    action_state: Single<&ActionState<EditorAction>, With<EditorInputMarker>>,
    camera_query: Query<&GlobalTransform, (With<Camera3d>, Without<PlayerCharacter>)>,
    mut player: Query<&mut Transform, (With<PlayerCharacter>, Without<Camera3d>)>,
    mut switches: MessageWriter<CameraSwitchedToThirdPerson>,
) {
    let _perf = perf_debug!();
    if !action_state.just_pressed(&EditorAction::ToggleEditorMode) {
        return;
    }
    editor_mode.toggle();
    if editor_mode.is_enabled() {
        return;
    }
    // Player starts where the free camera was looking
    if let (Ok(camera_transform), Ok(mut player_transform)) =
        (camera_query.single(), player.single_mut())
    {
        place_player_at_free_camera(camera_transform, &mut player_transform);
        switches.write(CameraSwitchedToThirdPerson(*camera_transform));
    }
}

/// Places the player at the free camera position, facing the camera's look
/// direction.
fn place_player_at_free_camera(
    camera_transform: &GlobalTransform,
    player_transform: &mut Transform,
) {
    player_transform.translation = camera_transform.translation();
    let forward = camera_transform.forward();
    let dir = Vec3::new(forward.x, 0.0, forward.z);
    if dir.length_squared() > f32::EPSILON {
        let dir = dir.normalize();
        player_transform.rotation = Quat::from_rotation_y(dir.x.atan2(dir.z));
    }
}

#[allow(clippy::type_complexity)]
pub fn camera_movement_system(
    player_query: Single<(&Transform, Entity), (With<PlayerCharacter>, Without<Camera3d>)>,
    mut camera_transform: Single<&mut Transform, (With<Camera3d>, Without<PlayerCharacter>)>,
    spatial_query: SpatialQuery,
) {
    let _perf = perf_debug!();
    let (player_transform, player_entity) = *player_query;

    let offset_direction = camera_transform.rotation * Vec3::Z;
    let pivot = player_transform.translation + Vec3::Y * CAM_PIVOT_HEIGHT;
    let Ok(ray_direction) = Dir3::new(offset_direction) else {
        warn!(
            "Third person camera offset direction is not a valid unit direction: {:?}",
            offset_direction
        );
        return;
    };

    // Cast a ray from the pivot towards the camera position and clamp the
    // distance so the camera never goes behind static world geometry.
    let distance = match spatial_query.cast_ray(
        pivot,
        ray_direction,
        MAX_CAM_DISTANCE,
        false,
        &SpatialQueryFilter::from_excluded_entities([player_entity]).with_mask(STATIC_OBJECT),
    ) {
        Some(hit) => (hit.distance - CAM_COLLISION_MARGIN).max(MIN_CAM_DISTANCE),
        None => MAX_CAM_DISTANCE,
    };

    camera_transform.translation = pivot + offset_direction * distance;
}
