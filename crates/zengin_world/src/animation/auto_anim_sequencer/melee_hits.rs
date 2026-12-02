use bevy::prelude::*;
use dev_util::perf_debug;

use super::{AutoAnimSequencer, is_melee_attack_animation};
use crate::MeleeHit;
use crate::animation::components::AnimationTrigger;
use crate::animation::controller::AnimationController;

/// Prefix of the model script event tag marking the impact frame of an attack
/// animation (`OPTIMAL_FRAME` plus the item suffix).
const OPTIMAL_FRAME_TRIGGER: &str = "OPTIMAL_FRAME";

/// Emits [`MeleeHit`] when the melee swing animation crosses its optimal
/// frame. The optimal frame is the impact moment of the swing, so the damage
/// lands before the animation ends.
pub(super) fn emit_melee_hits_on_optimal_frame(
    mut triggers: MessageReader<AnimationTrigger>,
    mut hits: MessageWriter<MeleeHit>,
    sequencers: Query<&AnimationController, With<AutoAnimSequencer>>,
) {
    let _perf = perf_debug!();
    for trigger in triggers.read() {
        if !trigger.trigger_name.starts_with(OPTIMAL_FRAME_TRIGGER) {
            continue;
        }
        let Ok(controller) = sequencers.get(trigger.who) else {
            continue;
        };
        if !is_melee_attack_animation(controller.current()) {
            continue;
        }
        hits.write(MeleeHit {
            shooter: trigger.who,
        });
    }
}
