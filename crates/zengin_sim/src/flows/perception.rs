//! Perception flow: periodically feeds the seen set into the script runtime and
//! runs the npc perception callback.

use crate::async_runtime::ScriptRuntimeContext;
use crate::symbol_id::InstanceId;
use crate::worker::ScriptCallError;

/// First scan happens a moment after the visual appears, so the routine state
/// start hook had time to register its perception callbacks.
const INITIAL_PERCEPTION_DELAY_SECS: f64 = 1.0;
/// Lower bound of the scan cadence, protects against a zero `Npc_SetPercTime`.
const MIN_PERCEPTION_INTERVAL_SECS: f32 = 0.1;

/// Deterministic fraction of [`INITIAL_PERCEPTION_DELAY_SECS`] that shifts an
/// npc's first scan. Npcs given a visual in the same frame would otherwise run
/// `b_assessplayer` together on every interval tick, and the whole burst would
/// serialize on the script lock, stalling the ECS bridge systems.
fn perception_phase(instance: InstanceId) -> f64 {
    // Odd constant spreads sequential instance ids across the delay.
    let hash = (instance.value() as u32).wrapping_mul(0x9E37_79B9);
    f64::from(hash % 1_000) / 1_000.0 * INITIAL_PERCEPTION_DELAY_SECS
}

/// Runs one npc perception flow until the instance stops perceiving.
pub async fn perception_flow(
    context: ScriptRuntimeContext,
    instance: InstanceId,
) -> Result<(), ScriptCallError> {
    context
        .sleep_real(INITIAL_PERCEPTION_DELAY_SECS + perception_phase(instance))
        .await;
    loop {
        if !context.is_perceiving(instance) {
            return Ok(());
        }
        let Some(seen) = context.perception_seen(instance) else {
            context
                .sleep_real(f64::from(MIN_PERCEPTION_INTERVAL_SECS))
                .await;
            continue;
        };
        context
            .worker()
            .submit(move |script| script.set_perception_seen(instance, seen))
            .await?;
        if !context.is_perceiving(instance) {
            return Ok(());
        }
        let interval = context
            .worker()
            .submit(move |script| script.perception_interval(instance))
            .await?;
        let auto_talk = context.auto_talk();
        context
            .worker()
            .submit(move |script| script.run_perception(instance, auto_talk))
            .await?;
        context
            .sleep_real(f64::from(interval.max(MIN_PERCEPTION_INTERVAL_SECS)))
            .await;
    }
}
