//! Voice lines requested by `AI_OutputSVM` / `AI_OutputSVM_Overlay`.

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;

use crate::audio::PlaySound;
use crate::get_dialog_sound_path;
use crate::messages::SvmLine;
use crate::{InstanceId, PlayerCharacter, SpeechSounds};
use dev_util::perf_debug;

/// `WorldSound::talkRange` in engine units (2000) expressed in meters: speech
/// outside this distance from the listener is not played.
const SVM_TALK_RANGE: f32 = 20.0;

/// Playback state for script voice lines.
#[derive(Resource, Default)]
pub struct SvmPlayback {
    /// Per-speaker suppression windows for overlay voice lines.
    overlay_barriers: HashMap<InstanceId, f64>,
    /// Regular lines waiting for their turn. The engine voices `AI_OutputSVM`
    /// from the npc ai queues one at a time, so a burst of reactions does not
    /// talk over itself.
    queue: VecDeque<SvmLine>,
    /// When the line currently being voiced ends.
    busy_until: f64,
    /// Voice files that are still playing, with the time each frees up. A
    /// repeated file is dropped instead of layered on the same voice.
    playing: HashMap<String, f64>,
}

impl SvmPlayback {
    /// Queues a regular line unless the same voice file is already queued or
    /// still playing.
    fn enqueue(&mut self, line: SvmLine) {
        if self.queue.iter().any(|queued| queued.sound == line.sound) {
            debug!(
                "Script svm({}) dropped, the same voice line is already pending",
                line.sound
            );
            return;
        }
        let path = get_dialog_sound_path(&line.sound);
        if self.playing.contains_key(&path) {
            debug!(
                "Script svm({}) dropped, the same voice line is still playing",
                line.sound
            );
            return;
        }
        self.queue.push_back(line);
    }

    /// Pops the next line that may be voiced now, arming its playback window.
    /// Returns `None` while the previous line still plays.
    fn take_ready(
        &mut self,
        now: f64,
        listener: Option<Vec3>,
        speech_sounds: Option<&SpeechSounds>,
    ) -> Option<(String, SvmLine)> {
        self.playing.retain(|_, until| *until > now);
        if now < self.busy_until {
            return None;
        }
        while let Some(line) = self.queue.pop_front() {
            if !in_listener_range(listener, line.position) {
                debug!(
                    "Script svm({}) skipped, outside the listener range ({SVM_TALK_RANGE} m)",
                    line.sound
                );
                continue;
            }
            let path = get_dialog_sound_path(&line.sound);
            if self.playing.contains_key(&path) {
                debug!(
                    "Script svm({}) dropped, the same voice line is still playing",
                    line.sound
                );
                continue;
            }
            let duration = speech_sounds
                .and_then(|speech| speech.duration(&path))
                .unwrap_or(0.0);
            let until = now + f64::from(duration);
            self.playing.insert(path.clone(), until);
            self.busy_until = until;
            return Some((path, line));
        }
        None
    }
}

/// Plays the voice lines requested by `AI_OutputSVM`/`AI_OutputSVM_Overlay`,
/// positional at the speaking npc. Regular lines are voiced one at a time, like
/// the engine ai output queue; overlay lines play immediately and are suppressed
/// while the same speaker's previous overlay line plays. Lines outside the
/// listener range are skipped.
pub fn handle_svm_lines(
    time: Res<Time>,
    mut lines: MessageReader<SvmLine>,
    mut play_sound: MessageWriter<PlaySound>,
    speech_sounds: Option<Res<SpeechSounds>>,
    players: Query<&GlobalTransform, With<PlayerCharacter>>,
    mut playback: ResMut<SvmPlayback>,
) {
    let _perf = perf_debug!();
    let now = time.elapsed_secs_f64();
    let listener = players
        .iter()
        .next()
        .map(|transform| transform.translation());

    voice_next(
        &mut playback,
        now,
        listener,
        speech_sounds.as_deref(),
        &mut play_sound,
    );

    for line in lines.read() {
        if !line.overlay {
            playback.enqueue(line.clone());
            continue;
        }
        let path = get_dialog_sound_path(&line.sound);
        if !overlay_allowed(line, &path, now, speech_sounds.as_deref(), &mut playback) {
            continue;
        }
        if !in_listener_range(listener, line.position) {
            debug!(
                "Script svm({}) skipped, outside the listener range ({SVM_TALK_RANGE} m)",
                line.sound
            );
            continue;
        }
        play_sound.write(PlaySound {
            asset_path: path.clone(),
            position: line.position,
        });
        debug!(
            "Script svm({}) -> {path}, positional={}",
            line.sound,
            line.position.is_some()
        );
    }

    voice_next(
        &mut playback,
        now,
        listener,
        speech_sounds.as_deref(),
        &mut play_sound,
    );
}

fn voice_next(
    playback: &mut SvmPlayback,
    now: f64,
    listener: Option<Vec3>,
    speech_sounds: Option<&SpeechSounds>,
    play_sound: &mut MessageWriter<PlaySound>,
) {
    let Some((path, line)) = playback.take_ready(now, listener, speech_sounds) else {
        return;
    };
    play_sound.write(PlaySound {
        asset_path: path.clone(),
        position: line.position,
    });
    debug!(
        "Script svm({}) -> {path}, positional={}",
        line.sound,
        line.position.is_some()
    );
}

/// Overlay lines are suppressed while the same speaker's previous overlay line
/// plays. The barrier is set from the sound duration even when the line is
/// later skipped for being out of range, matching the engine.
fn overlay_allowed(
    line: &SvmLine,
    path: &str,
    now: f64,
    speech_sounds: Option<&SpeechSounds>,
    playback: &mut SvmPlayback,
) -> bool {
    if playback
        .overlay_barriers
        .get(&line.speaker)
        .is_some_and(|until| now < *until)
    {
        debug!(
            "Script svm overlay({}) skipped, the speaker's previous line still plays",
            line.sound
        );
        return false;
    }
    let duration = speech_sounds
        .and_then(|speech| speech.duration(path))
        .unwrap_or(0.0);
    playback
        .overlay_barriers
        .insert(line.speaker, now + f64::from(duration));
    true
}

/// A line without a position is global, and a missing listener disables the
/// range gate (e.g. before the player exists).
fn in_listener_range(listener: Option<Vec3>, position: Option<Vec3>) -> bool {
    match (listener, position) {
        (Some(listener), Some(position)) => listener.distance(position) <= SVM_TALK_RANGE,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(overlay: bool) -> SvmLine {
        SvmLine {
            speaker: InstanceId::new(1).unwrap(),
            sound: "SVM_1_Test".to_string(),
            position: Some(Vec3::ZERO),
            overlay,
        }
    }

    #[test]
    fn overlay_line_blocks_the_next_one_until_the_barrier() {
        let mut playback = SvmPlayback::default();
        let overlay = line(true);

        assert!(overlay_allowed(&overlay, "path", 1.0, None, &mut playback));
        assert!(!overlay_allowed(&overlay, "path", 0.5, None, &mut playback));
        assert!(overlay_allowed(&overlay, "path", 1.0, None, &mut playback));
    }

    #[test]
    fn regular_line_does_not_set_the_overlay_barrier() {
        let mut playback = SvmPlayback::default();

        playback.enqueue(line(false));
        let _ = playback.take_ready(0.0, None, None);

        assert!(playback.overlay_barriers.is_empty());
    }

    #[test]
    fn duplicate_queued_line_is_dropped() {
        let mut playback = SvmPlayback::default();

        playback.enqueue(line(false));
        playback.enqueue(line(false));

        assert_eq!(playback.queue.len(), 1);
    }

    #[test]
    fn distinct_lines_are_voiced_in_order() {
        let mut playback = SvmPlayback::default();
        let mut second = line(false);
        second.sound = "SVM_1_Second".to_string();
        playback.enqueue(line(false));
        playback.enqueue(second);

        let first = playback.take_ready(0.0, None, None);
        let second = playback.take_ready(0.0, None, None);
        assert_eq!(first.map(|(_, line)| line.sound), Some("SVM_1_Test".into()));
        assert_eq!(
            second.map(|(_, line)| line.sound),
            Some("SVM_1_Second".into())
        );
    }
}
