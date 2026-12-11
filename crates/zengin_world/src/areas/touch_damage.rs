//! `oCTouchDamage` areas: damage every subject inside them on a repeat timer.

use std::collections::HashMap;

use bevy::prelude::*;
use zengin_protocol::{AttackKind, HitEvent};

use crate::AppState;
use crate::common::TouchDamageArea;
use crate::sim_port::{SimPort, SimRequest};
use crate::world_entity::{GameNpc, PlayerCharacter, WorldEntityMarker};

use super::{AreaEntered, AreaLeft, AreaOccupants, AreaSubjects, AreaTransitions, VolumeArea};

pub struct TouchDamagePlugin;

impl Plugin for TouchDamagePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (on_area_entered, on_area_left, apply_touch_damage)
                .chain()
                .after(AreaTransitions)
                .run_if(in_state(AppState::InGame)),
        );
    }
}

/// Repeat timer of one `oCTouchDamage` area, per subject inside it.
#[derive(Component)]
pub struct TouchDamage {
    damage: i32,
    repeat_delay: f32,
    timers: HashMap<Entity, f32>,
}

/// Areas with a non-positive damage are skipped while loading.
pub(crate) fn spawn_touch_damage(commands: &mut Commands, areas: Vec<TouchDamageArea>) {
    for area in areas {
        commands.spawn((
            WorldEntityMarker,
            VolumeArea {
                name: area.name,
                bounds: area.bounds,
                body_offset: 0.0,
            },
            AreaSubjects::BOTH,
            AreaOccupants::default(),
            TouchDamage {
                damage: area.damage,
                repeat_delay: area.repeat_delay.max(0.05),
                timers: HashMap::new(),
            },
        ));
    }
}

fn on_area_entered(mut events: MessageReader<AreaEntered>, mut areas: Query<&mut TouchDamage>) {
    for event in events.read() {
        let Ok(mut area) = areas.get_mut(event.area) else {
            continue;
        };
        // Zero means the subject is hit on this frame's apply pass.
        area.timers.entry(event.subject).or_insert(0.0);
    }
}

fn on_area_left(mut events: MessageReader<AreaLeft>, mut areas: Query<&mut TouchDamage>) {
    for event in events.read() {
        let Ok(mut area) = areas.get_mut(event.area) else {
            continue;
        };
        area.timers.remove(&event.subject);
    }
}

fn apply_touch_damage(
    time: Res<Time>,
    mut areas: Query<&mut TouchDamage>,
    subjects: Query<(&Transform, &GameNpc, Has<PlayerCharacter>)>,
    port: Res<SimPort>,
) {
    let dt = time.delta_secs();
    for mut area in &mut areas {
        let damage = area.damage;
        let repeat_delay = area.repeat_delay;
        if damage <= 0 || area.timers.is_empty() {
            continue;
        }
        for (subject, timer) in &mut area.timers {
            *timer -= dt;
            if *timer > 0.0 {
                continue;
            }
            let Ok((transform, npc, is_player)) = subjects.get(*subject) else {
                continue;
            };
            port.send(SimRequest::ForwardDamage(HitEvent {
                target: npc.instance_id(),
                shooter: npc.instance_id(),
                attack: AttackKind::Melee,
                is_player,
                position: transform.translation,
                damage: Some(damage),
            }));
            *timer = repeat_delay;
        }
        area.timers
            .retain(|subject, _| subjects.get(*subject).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use zengin_protocol::InstanceId;

    #[test]
    fn entering_subject_is_hit_once() {
        let mut world = World::new();
        world.init_resource::<Messages<AreaEntered>>();
        world.init_resource::<Time>();
        let (sender, receiver) = crate::sim_port::sim_port_channel();
        world.insert_resource(SimPort::new(sender));
        let area = world
            .spawn((
                TouchDamage {
                    damage: 7,
                    repeat_delay: 1.0,
                    timers: HashMap::new(),
                },
                AreaOccupants::default(),
            ))
            .id();
        let subject = world
            .spawn((
                Transform::from_xyz(0.5, 0.5, 0.5),
                GameNpc::new(InstanceId::first()),
                PlayerCharacter,
            ))
            .id();
        world
            .resource_mut::<Messages<AreaEntered>>()
            .write(AreaEntered {
                area,
                subject,
                is_player: true,
                position: Vec3::ZERO,
            });

        world.run_system_once(on_area_entered).unwrap();
        world.run_system_once(apply_touch_damage).unwrap();

        let SimRequest::ForwardDamage(hit) = receiver.try_recv().unwrap() else {
            panic!("expected a damage request");
        };
        assert_eq!(hit.damage, Some(7));
        assert_eq!(hit.target, InstanceId::first());
    }
}
