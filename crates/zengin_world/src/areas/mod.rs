//! Generic volume areas: world-space boxes that report when the player or an
//! npc enters and leaves them. Triggers, effect zones and touch damage build on
//! these messages.

use std::collections::HashSet;

use bevy::prelude::*;
use bevy::shape::Aabb3d;

use crate::AppState;
use crate::common::Aabb3dExt;
use crate::world_entity::{GameNpc, PlayerCharacter};

mod earthquake;
mod touch_damage;
mod triggers;
mod zones;

pub(crate) use earthquake::{ActiveShakes, spawn_earthquakes};
pub(crate) use touch_damage::spawn_touch_damage;
pub(crate) use triggers::spawn_triggers;
pub use triggers::{EnableChange, VobEnable, VobTrigger, VobUntrigger};
pub(crate) use zones::{DefaultFogZone, FogZoneVolume, hidden_distance_fog};

pub struct VolumeAreasPlugin;

impl Plugin for VolumeAreasPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingScriptTriggers>();
        app.add_message::<AreaEntered>();
        app.add_message::<AreaLeft>();
        app.add_plugins(triggers::TriggersPlugin);
        app.add_plugins(touch_damage::TouchDamagePlugin);
        app.add_plugins(earthquake::EarthquakePlugin);
        app.add_plugins(zones::ZonesPlugin);
        app.add_systems(
            Update,
            detect_area_transitions
                .in_set(AreaTransitions)
                .run_if(in_state(AppState::InGame)),
        );
    }
}

/// Trigger events produced by the scripts before the world is in game. The
/// message buffers rotate every frame, so a startup `wld_sendtrigger` would be
/// dropped long before the trigger entities can read it.
#[derive(Resource, Default)]
pub struct PendingScriptTriggers {
    pub triggers: Vec<VobTrigger>,
    pub untriggers: Vec<VobUntrigger>,
}

impl PendingScriptTriggers {
    pub fn clear(&mut self) {
        self.triggers.clear();
        self.untriggers.clear();
    }
}

/// Area-transition messages are written in this set, so consumers can run
/// `.after(AreaTransitions)`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AreaTransitions;

/// Npcs farther than this from the player are not tested against areas. The
/// original engine only checks npcs near the player.
const NPC_TOUCH_RANGE: f32 = 30.0;

#[derive(Component, Clone, Debug)]
pub struct VolumeArea {
    /// Raw vob name, empty for unnamed areas.
    #[allow(dead_code, reason = "read by trigger and zone consumers")]
    pub name: String,
    /// World-space AABB in Bevy units.
    pub bounds: Aabb3d,
    /// Vertical offset added to a subject position before the containment test.
    pub body_offset: f32,
}

impl VolumeArea {
    pub fn contains(&self, position: Vec3) -> bool {
        self.bounds
            .contains_point(position + Vec3::Y * self.body_offset)
    }
}

/// Which kinds of subject an area reacts to.
#[derive(Component, Clone, Copy, Debug)]
pub struct AreaSubjects {
    pub player: bool,
    pub npc: bool,
}

impl AreaSubjects {
    #[allow(dead_code, reason = "a zone type may use only one subject kind")]
    pub const PLAYER: Self = Self {
        player: true,
        npc: false,
    };
    #[allow(dead_code, reason = "used by tests and by areas with both subjects")]
    pub const BOTH: Self = Self {
        player: true,
        npc: true,
    };
}

/// Subjects currently inside an area, maintained by [`detect_area_transitions`].
#[derive(Component, Default)]
pub struct AreaOccupants {
    inside: HashSet<Entity>,
}

#[allow(dead_code, reason = "read by trigger and zone consumers")]
#[derive(Message, Debug, Clone, Copy)]
pub struct AreaEntered {
    pub area: Entity,
    pub subject: Entity,
    pub is_player: bool,
    /// Subject position when the transition was detected.
    pub position: Vec3,
}

#[allow(dead_code, reason = "read by trigger and zone consumers")]
#[derive(Message, Debug, Clone, Copy)]
pub struct AreaLeft {
    pub area: Entity,
    pub subject: Entity,
    pub is_player: bool,
    /// Subject position when the transition was detected, zero when the subject
    /// no longer exists.
    pub position: Vec3,
}

#[allow(clippy::type_complexity)]
fn detect_area_transitions(
    mut areas: Query<(Entity, &VolumeArea, &AreaSubjects, &mut AreaOccupants)>,
    players: Query<(Entity, &Transform), With<PlayerCharacter>>,
    npcs: Query<(Entity, &Transform), (With<GameNpc>, Without<PlayerCharacter>)>,
    mut entered: MessageWriter<AreaEntered>,
    mut left: MessageWriter<AreaLeft>,
    mut current: Local<HashSet<Entity>>,
    mut nearby_npcs: Local<Vec<(Entity, Vec3)>>,
) {
    let player_position = players.iter().next().map(|(_, tr)| tr.translation);
    let range_squared = NPC_TOUCH_RANGE * NPC_TOUCH_RANGE;
    nearby_npcs.clear();
    for (subject, transform) in &npcs {
        if let Some(origin) = player_position
            && transform.translation.distance_squared(origin) > range_squared
        {
            continue;
        }
        nearby_npcs.push((subject, transform.translation));
    }
    for (area_entity, area, subjects, mut occupants) in &mut areas {
        if !subjects.player && !subjects.npc {
            continue;
        }
        current.clear();
        if subjects.player {
            for (subject, transform) in &players {
                if area.contains(transform.translation) {
                    current.insert(subject);
                }
            }
        }
        if subjects.npc {
            for &(subject, position) in &*nearby_npcs {
                if area.contains(position) {
                    current.insert(subject);
                }
            }
        }

        for &subject in occupants.inside.difference(&current) {
            let position = subject_position(subject, &players, &npcs);
            left.write(AreaLeft {
                area: area_entity,
                subject,
                is_player: players.get(subject).is_ok(),
                position,
            });
        }
        for &subject in current.difference(&occupants.inside) {
            let position = subject_position(subject, &players, &npcs);
            entered.write(AreaEntered {
                area: area_entity,
                subject,
                is_player: players.get(subject).is_ok(),
                position,
            });
        }
        std::mem::swap(&mut occupants.inside, &mut current);
    }
}

#[allow(clippy::type_complexity)]
fn subject_position(
    subject: Entity,
    players: &Query<(Entity, &Transform), With<PlayerCharacter>>,
    npcs: &Query<(Entity, &Transform), (With<GameNpc>, Without<PlayerCharacter>)>,
) -> Vec3 {
    players
        .get(subject)
        .map(|(_, transform)| transform.translation)
        .or_else(|_| {
            npcs.get(subject)
                .map(|(_, transform)| transform.translation)
        })
        .unwrap_or(Vec3::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    fn area_world() -> (World, Entity, Entity) {
        let mut world = World::new();
        world.init_resource::<Messages<AreaEntered>>();
        world.init_resource::<Messages<AreaLeft>>();
        let area = world
            .spawn((
                VolumeArea {
                    name: "AREA".to_string(),
                    bounds: Aabb3d::from_min_max(Vec3::ZERO, Vec3::ONE),
                    body_offset: 0.0,
                },
                AreaSubjects::BOTH,
                AreaOccupants::default(),
            ))
            .id();
        let subject = world
            .spawn((PlayerCharacter, Transform::from_xyz(0.5, 0.5, 0.5)))
            .id();
        (world, area, subject)
    }

    #[test]
    fn enter_and_leave_are_emitted_once_per_transition() {
        let (mut world, area, subject) = area_world();
        world.run_system_once(detect_area_transitions).unwrap();
        assert_eq!(entered(&world), vec![(area, subject)]);

        world.resource_mut::<Messages<AreaEntered>>().clear();
        world.run_system_once(detect_area_transitions).unwrap();
        assert!(
            entered(&world).is_empty(),
            "still inside is not a new enter"
        );

        world
            .entity_mut(subject)
            .get_mut::<Transform>()
            .unwrap()
            .translation = Vec3::splat(5.0);
        world.run_system_once(detect_area_transitions).unwrap();
        let left: Vec<_> = world
            .resource::<Messages<AreaLeft>>()
            .iter_current_update_messages()
            .map(|event| (event.area, event.subject))
            .collect();
        assert_eq!(left, vec![(area, subject)]);
    }

    fn entered(world: &World) -> Vec<(Entity, Entity)> {
        world
            .resource::<Messages<AreaEntered>>()
            .iter_current_update_messages()
            .map(|event| (event.area, event.subject))
            .collect()
    }
}
