//! `zCVobSound` ambient emitters: looping, one-shot and random sounds gated by
//! the player's distance and the time of day.

use bevy::audio::{PlaybackSettings, SpatialScale, Volume};
use bevy::prelude::*;
use std::collections::HashSet;
use zen_kit_rs::misc::SoundMode;

use crate::areas::{VobTrigger, VobUntrigger};
use crate::audio::sound_definitions::SoundDefinitions;
use crate::common::AmbientSound;
use crate::gameplay::game_time::GameTime;
use crate::world_entity::{PlayerCharacter, WorldEntityMarker};

/// Matches the listener scale of the positional one-shot sounds.
const SPATIAL_SCALE: f32 = 0.15;

/// One ambient emitter loaded from the world.
#[derive(Component, Debug, Clone)]
pub struct AmbientSoundInstance {
    data: AmbientSound,
    phase: AmbientPhase,
    rng: u32,
    /// Whether an `OnTrigger` activated a sound that does not start on load.
    triggered: bool,
}

#[derive(Debug, Clone)]
enum AmbientPhase {
    Idle,
    Looping { entity: Entity, sound: String },
    OncePlayed,
    Waiting { remaining: f32 },
}

impl AmbientSoundInstance {
    fn new(data: AmbientSound) -> Self {
        let rng = data.name.bytes().fold(0x2545_F491u32, |state, byte| {
            state.wrapping_mul(31).wrapping_add(u32::from(byte))
        });
        let mut instance = Self {
            data,
            phase: AmbientPhase::Idle,
            rng,
            triggered: false,
        };
        instance.reset_when_inactive();
        instance
    }

    fn active_sound(&self, hour: f32) -> &str {
        match self.data.daytime {
            Some(window) if !window.contains(hour) => &self.data.night_sound,
            _ => &self.data.sound,
        }
    }

    fn update(
        &mut self,
        dt: f32,
        hour: f32,
        player: Option<Vec3>,
        definitions: &SoundDefinitions,
        asset_server: &AssetServer,
        commands: &mut Commands,
    ) {
        let sound = self.active_sound(hour).to_string();
        let file = definitions.file(&sound).filter(|file| !file.is_empty());
        // Only nearby emitters that are running play: rodio decodes every
        // active source on the audio thread, so starting every sound globally
        // starves it and produces buffer underruns.
        let active = self.in_range(player) && (self.data.initially_playing || self.triggered);
        let Some(file) = file.filter(|_| active) else {
            self.stop(commands);
            self.reset_when_inactive();
            return;
        };
        let path = format!("zengin://{file}");

        match self.data.mode {
            SoundMode::LOOP => {
                let restart = match &self.phase {
                    AmbientPhase::Looping { sound: playing, .. } => *playing != sound,
                    AmbientPhase::Idle
                    | AmbientPhase::OncePlayed
                    | AmbientPhase::Waiting { .. } => true,
                };
                if restart {
                    self.stop(commands);
                    let entity = spawn(commands, asset_server, &path, &self.data, true);
                    self.phase = AmbientPhase::Looping {
                        entity,
                        sound: sound.clone(),
                    };
                }
            }
            SoundMode::ONCE => {
                if matches!(self.phase, AmbientPhase::Idle) {
                    spawn(commands, asset_server, &path, &self.data, false);
                    self.phase = AmbientPhase::OncePlayed;
                }
            }
            SoundMode::RANDOM => {
                let AmbientPhase::Waiting { remaining } = &mut self.phase else {
                    self.reset_when_inactive();
                    return;
                };
                *remaining -= dt;
                if *remaining > 0.0 {
                    return;
                }
                spawn(commands, asset_server, &path, &self.data, false);
                let delay = self.next_delay();
                self.phase = AmbientPhase::Waiting { remaining: delay };
            }
        }
    }

    fn in_range(&self, player: Option<Vec3>) -> bool {
        let Some(position) = player else {
            return false;
        };
        if self.data.radius <= 0.0 {
            return true;
        }
        position.distance(self.data.position) <= self.data.radius
    }

    fn stop(&mut self, commands: &mut Commands) {
        if let AmbientPhase::Looping { entity, .. } = &self.phase {
            commands.entity(*entity).try_despawn();
        }
        self.phase = AmbientPhase::Idle;
    }

    fn reset_when_inactive(&mut self) {
        self.phase = match self.data.mode {
            SoundMode::RANDOM => AmbientPhase::Waiting {
                remaining: self.next_delay(),
            },
            SoundMode::LOOP | SoundMode::ONCE => AmbientPhase::Idle,
        };
    }

    fn next_delay(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let unit = (self.rng >> 8) as f32 / (1u32 << 24) as f32;
        let deviation = (unit * 2.0 - 1.0) * self.data.random_delay_var.max(0.0);
        (self.data.random_delay + deviation).max(0.5)
    }
}

fn spawn(
    commands: &mut Commands,
    asset_server: &AssetServer,
    path: &str,
    data: &AmbientSound,
    looping: bool,
) -> Entity {
    let settings = if looping {
        PlaybackSettings::LOOP
    } else {
        PlaybackSettings::DESPAWN
    }
    .with_volume(Volume::Linear(data.volume))
    .with_spatial(true)
    .with_spatial_scale(SpatialScale::new(SPATIAL_SCALE));
    commands
        .spawn((
            WorldEntityMarker,
            AudioPlayer::new(asset_server.load(path.to_string())),
            settings,
            Transform::from_translation(data.position),
        ))
        .id()
}

/// Turns the world's ambient emitters into components.
pub(crate) fn spawn_ambient_sounds(commands: &mut Commands, sounds: Vec<AmbientSound>) {
    for data in sounds {
        commands.spawn((WorldEntityMarker, AmbientSoundInstance::new(data)));
    }
}

pub(crate) fn update_ambient_sounds(
    mut triggers: MessageReader<VobTrigger>,
    mut untriggers: MessageReader<VobUntrigger>,
    time: Res<Time>,
    game_time: Res<GameTime>,
    definitions: Option<Res<SoundDefinitions>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
    players: Query<&GlobalTransform, With<PlayerCharacter>>,
    mut instances: Query<&mut AmbientSoundInstance>,
) {
    let Some(definitions) = definitions else {
        return;
    };
    let mut enabled = HashSet::new();
    for event in triggers.read() {
        enabled.insert(event.target.to_lowercase());
    }
    let mut disabled = HashSet::new();
    for event in untriggers.read() {
        disabled.insert(event.target.to_lowercase());
    }
    let player = players
        .iter()
        .next()
        .map(|transform| transform.translation());
    let dt = time.delta_secs();
    for mut instance in &mut instances {
        let name = instance.data.name.to_lowercase();
        if enabled.contains(&name) {
            instance.triggered = true;
        }
        if disabled.contains(&name) {
            instance.triggered = false;
        }
        instance.update(
            dt,
            game_time.total_hours,
            player,
            &definitions,
            &asset_server,
            &mut commands,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::DaytimeWindow;

    fn sound(mode: SoundMode, radius: f32) -> AmbientSound {
        AmbientSound {
            name: "S".to_string(),
            sound: "DAY".to_string(),
            night_sound: "NIGHT".to_string(),
            daytime: Some(DaytimeWindow {
                start: 8.0,
                end: 18.0,
            }),
            position: Vec3::ZERO,
            radius,
            volume: 1.0,
            mode,
            random_delay: 1.0,
            random_delay_var: 0.0,
            initially_playing: false,
        }
    }

    #[test]
    fn picks_the_sound_matching_the_time_of_day() {
        let instance = AmbientSoundInstance::new(sound(SoundMode::LOOP, 0.0));
        assert_eq!(instance.active_sound(12.0), "DAY");
        assert_eq!(instance.active_sound(20.0), "NIGHT");
    }

    #[test]
    fn radius_gates_activity() {
        let instance = AmbientSoundInstance::new(sound(SoundMode::LOOP, 5.0));
        assert!(instance.in_range(Some(Vec3::new(4.0, 0.0, 0.0))));
        assert!(!instance.in_range(Some(Vec3::new(6.0, 0.0, 0.0))));

        let unbounded = AmbientSoundInstance::new(sound(SoundMode::LOOP, 0.0));
        assert!(unbounded.in_range(Some(Vec3::new(1000.0, 0.0, 0.0))));
    }
}
