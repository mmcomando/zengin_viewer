//! Frame-based settle between two script actions.

use bevy::prelude::*;

use crate::npc_actions::action::ExecutingActionMarker;
use dev_util::perf_debug;

/// Updates a settle lasts. It keeps the npc between two script actions for a few
/// frames so pending sim<->ECS messages can be delivered first. Short enough to
/// stay invisible.
pub const SETTLE_FRAMES: u32 = 3;

/// Holds the action slot for [`SETTLE_FRAMES`] updates, then releases it.
#[derive(Component)]
#[require(ExecutingActionMarker)]
pub struct SettleAction {
    /// Remaining updates.
    pub frames_left: u32,
}

impl Default for SettleAction {
    fn default() -> Self {
        Self {
            frames_left: SETTLE_FRAMES,
        }
    }
}

pub fn run_settle_action(mut commands: Commands, mut settles: Query<(Entity, &mut SettleAction)>) {
    let _perf = perf_debug!();
    for (entity, mut settle) in &mut settles {
        settle.frames_left = settle.frames_left.saturating_sub(1);
        if settle.frames_left == 0 {
            commands.entity(entity).remove::<ExecutingActionMarker>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.add_systems(Update, run_settle_action);
        app
    }

    #[test]
    fn settle_releases_the_marker_after_its_frames() {
        let mut app = app();
        let entity = app
            .world_mut()
            .spawn((SettleAction::default(), ExecutingActionMarker))
            .id();

        for _ in 0..SETTLE_FRAMES {
            app.update();
        }
        assert!(app.world().get::<ExecutingActionMarker>(entity).is_none());
    }
}
