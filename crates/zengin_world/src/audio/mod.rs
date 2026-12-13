//! Sound and music requests emitted by game code.
//!
//! Gothic-specific resolution (script `C_SFX` names, dialog and SVM voice
//! names, `DirectMusic` themes) lives here; the top-level `audio` module only
//! plays the resulting [`PlaySound`] requests.

pub(crate) mod ambient;
pub(crate) mod music;
pub(crate) mod music_definitions;
pub(crate) mod script_sound;
pub(crate) mod sound_definitions;
pub(crate) mod svm;

use bevy::prelude::*;
use input_core::Options;

use crate::AppState;
use crate::DialogVoice;
use crate::ScriptChangesApplied;

pub(crate) use crate::audio::ambient::{spawn_ambient_sounds, update_ambient_sounds};

pub use crate::audio::sound_definitions::SoundDefinitions;

/// Resolves Gothic sound requests to asset paths and drives `DirectMusic`
/// playback.
pub struct ZenginAudioPlugin;

impl Plugin for ZenginAudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PlaySound>();
        app.add_message::<PlayVoice>();
        app.add_message::<StopVoice>();
        app.init_resource::<PendingMusic>();
        app.init_resource::<svm::SvmPlayback>();
        // `--no-sound` keeps message registration and definitions, but does not
        // spawn the music playback source.
        let no_sound = app
            .world()
            .get_resource::<Options>()
            .is_some_and(Options::no_sound);
        if !no_sound {
            app.add_plugins(music::MusicPlaybackPlugin);
        }
        app.add_systems(
            Startup,
            (
                sound_definitions::load_sound_definitions,
                music_definitions::load_music_definitions,
            )
                .chain(),
        );
        app.add_systems(
            Update,
            (
                dialog_voice_requests,
                svm::handle_svm_lines,
                script_sound::handle_script_sounds
                    .after(ScriptChangesApplied)
                    .run_if(resource_exists::<sound_definitions::SoundDefinitions>),
                update_ambient_sounds
                    .run_if(in_state(AppState::InGame))
                    .run_if(audio_enabled),
            ),
        );
    }
}

/// Asset path of a sound to play.
#[derive(Message)]
pub struct PlaySound {
    pub asset_path: String,
    /// World position of a spatial sound. `None` plays the sound globally, e.g.
    /// a UI cue.
    pub position: Option<Vec3>,
}

/// Asset path of a dialog voice line to play. Only the most recently started
/// voice line can be stopped, unlike [`PlaySound`].
#[derive(Message)]
pub struct PlayVoice {
    pub asset_path: String,
}

/// Stops the most recently started [`PlayVoice`] line.
#[derive(Message)]
pub struct StopVoice;

/// Most recent music request, applied on the next `Update`.
#[derive(Resource, Default)]
pub struct PendingMusic(Option<MusicRequest>);

pub enum MusicRequest {
    Play(String),
    Stop,
}

impl PendingMusic {
    pub fn play(&mut self, name: &str) {
        self.0 = Some(MusicRequest::Play(name.to_string()));
    }

    pub fn stop(&mut self) {
        self.0 = Some(MusicRequest::Stop);
    }

    pub fn take(&mut self) -> Option<MusicRequest> {
        self.0.take()
    }
}

/// `--no-sound` disables `bevy_audio`'s `AudioPlugin`, so no `AudioSource`
/// handle can be allocated; the ambient system must not try to spawn one.
fn audio_enabled(options: Option<Res<Options>>) -> bool {
    !options.as_deref().is_some_and(Options::no_sound)
}

fn dialog_voice_requests(
    mut voices: MessageReader<DialogVoice>,
    mut play_voice: MessageWriter<PlayVoice>,
    mut stop_voice: MessageWriter<StopVoice>,
) {
    for voice in voices.read() {
        match voice {
            DialogVoice::Play { asset_path } => {
                play_voice.write(PlayVoice {
                    asset_path: asset_path.clone(),
                });
            }
            DialogVoice::Stop => {
                stop_voice.write(StopVoice);
            }
        }
    }
}
