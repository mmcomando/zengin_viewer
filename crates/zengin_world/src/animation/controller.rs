use bevy::prelude::*;

use super::data::AnimationData;

/// Low level playback state of a skeleton.
///
/// Owned by [`super::AutoAnimSequencer`], which is the only system-level code
/// allowed to change the played animation. What to play and when to switch is
/// decided by the sequencer; the controller only remembers the committed
/// animation.
#[derive(Debug)]
pub struct AnimationController {
    /// Currently played animation
    current: Handle<AnimationData>,
}

impl AnimationController {
    pub fn new(current: Handle<AnimationData>) -> Self {
        Self { current }
    }

    pub fn current(&self) -> &Handle<AnimationData> {
        &self.current
    }

    /// Commits `handle` as the currently played animation.
    pub fn switch_to(&mut self, handle: Handle<AnimationData>) {
        self.current = handle;
    }
}
