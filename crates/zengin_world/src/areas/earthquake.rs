//! `zCEarthquake` event nodes: name-triggered camera shake with a rumble sound.

use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::AppState;
use crate::common::EarthquakeArea;
use crate::messages::ScriptSound;
use crate::world_entity::{PlayerCharacter, WorldEntityMarker};

use super::VobTrigger;

/// Sound definition played when an earthquake fires.
const EARTHQUAKE_SOUND: &str = "Ravens_Earthquake4";

pub struct EarthquakePlugin;

impl Plugin for EarthquakePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveShakes>();
        app.add_message::<ScriptSound>();
        app.add_systems(Update, start_earthquakes.run_if(in_state(AppState::InGame)));
        app.add_systems(
            PostUpdate,
            apply_shake
                .after(TransformSystems::Propagate)
                .run_if(in_state(AppState::InGame)),
        );
    }
}

#[derive(Component, Clone, Debug)]
pub struct Earthquake {
    name: String,
    origin: Vec3,
    radius: f32,
    duration: f32,
    amplitude: Vec3,
}

struct Shake {
    remaining: f32,
    duration: f32,
    amplitude: Vec3,
}

#[derive(Resource, Default)]
pub(crate) struct ActiveShakes(Vec<Shake>);

impl ActiveShakes {
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

pub(crate) fn spawn_earthquakes(commands: &mut Commands, quakes: Vec<EarthquakeArea>) {
    for quake in quakes {
        commands.spawn((
            WorldEntityMarker,
            Earthquake {
                name: quake.name,
                origin: quake.position,
                radius: quake.radius,
                duration: quake.duration,
                amplitude: quake.amplitude,
            },
        ));
    }
}

fn start_earthquakes(
    mut triggers: MessageReader<VobTrigger>,
    quakes: Query<&Earthquake>,
    players: Query<&Transform, With<PlayerCharacter>>,
    mut shakes: ResMut<ActiveShakes>,
    mut sounds: MessageWriter<ScriptSound>,
) {
    let player = players.iter().next().map(|transform| transform.translation);
    for event in triggers.read() {
        for quake in &quakes {
            if !quake.name.eq_ignore_ascii_case(&event.target) {
                continue;
            }
            if quake.radius > 0.0 {
                let Some(player) = player else {
                    continue;
                };
                if player.distance(quake.origin) > quake.radius {
                    continue;
                }
            }
            shakes.0.push(Shake {
                remaining: quake.duration,
                duration: quake.duration,
                amplitude: quake.amplitude,
            });
            sounds.write(ScriptSound {
                name: EARTHQUAKE_SOUND.to_string(),
                position: Some(quake.origin),
            });
        }
    }
}

/// Adds the shake to the camera's `GlobalTransform` after transform propagation,
/// so the camera controllers keep working on the unshaken `Transform`.
fn apply_shake(
    time: Res<Time>,
    mut shakes: ResMut<ActiveShakes>,
    mut camera: Single<&mut GlobalTransform, With<Camera3d>>,
) {
    let dt = time.delta_secs();
    let mut offset = Vec3::ZERO;
    for shake in &mut shakes.0 {
        shake.remaining -= dt;
        if shake.remaining <= 0.0 {
            continue;
        }
        let elapsed = shake.duration - shake.remaining;
        let fade = (shake.remaining / shake.duration).clamp(0.0, 1.0);
        let wobble = Vec3::new(
            (elapsed * 13.0).sin(),
            (elapsed * 17.0).cos(),
            (elapsed * 11.0).sin(),
        );
        offset += shake.amplitude * wobble * fade;
    }
    shakes.0.retain(|shake| shake.remaining > 0.0);
    if offset.length_squared() > 0.0 {
        let mut transform = camera.compute_transform();
        transform.translation += offset;
        **camera = GlobalTransform::from(transform);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn named_trigger_starts_a_bounded_quake() {
        let mut world = World::new();
        world.init_resource::<Messages<VobTrigger>>();
        world.init_resource::<Messages<ScriptSound>>();
        world.init_resource::<Time>();
        world.init_resource::<ActiveShakes>();
        world.spawn((PlayerCharacter, Transform::IDENTITY));
        world.spawn(Earthquake {
            name: "QUAKE".to_string(),
            origin: Vec3::ZERO,
            radius: 10.0,
            duration: 1.0,
            amplitude: Vec3::ONE,
        });
        world
            .resource_mut::<Messages<VobTrigger>>()
            .write(VobTrigger {
                target: "QUAKE".to_string(),
                emitter: String::new(),
            });

        world.run_system_once(start_earthquakes).unwrap();

        assert_eq!(
            world.resource::<ActiveShakes>().0.len(),
            1,
            "the player is inside the radius"
        );
        assert_eq!(
            world
                .resource::<Messages<ScriptSound>>()
                .iter_current_update_messages()
                .count(),
            1
        );
    }
}
