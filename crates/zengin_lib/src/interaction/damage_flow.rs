//! Combat damage flow: runs the script damage calculation on the worker and
//! publishes the result for the ECS to apply.

use bevy::log::warn;
use bevy::prelude::*;

use crate::ScriptManager;
use crate::script::async_runtime::{ScriptFlowRuntime, ScriptRuntimeContext};
use crate::script::worker::ScriptCallError;
use zengin_protocol::{DamageOutcome, HitEvent, SimEffect};

/// Starts the single damage flow once the runtime exists.
pub fn seed_damage_flow(mut started: Local<bool>, runtime: Option<Res<ScriptFlowRuntime>>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(damage_flow(runtime.context()));
    *started = true;
}

async fn damage_flow(context: ScriptRuntimeContext) -> Result<(), ScriptCallError> {
    loop {
        let event = context.next_damage_event().await;
        let resolved = context
            .worker()
            .submit(move |script| script_worker(script, event))
            .await?;
        if let Some(resolved) = resolved {
            context.send_effect(SimEffect::ApplyDamage(resolved));
        }
    }
}

fn script_worker(script: &mut ScriptManager, event: HitEvent) -> Option<DamageOutcome> {
    if !event.is_player
        && script
            .npc_state(event.target)
            .is_some_and(|npc| npc.live.dead)
    {
        return None;
    }
    let shooter_is_player = script.player_instance() == Some(event.shooter);
    let Some(damage) = script.combat_damage(event.shooter, event.target, event.attack) else {
        warn!(
            "Damage ignored: no combat stats for attacker({}) or target({})",
            event.shooter.value(),
            event.target.value()
        );
        return None;
    };
    let Some(hitpoints) = script.change_hitpoints(event.target, -damage) else {
        warn!(
            "Damage ignored: no hitpoints data for instance({})",
            event.target.value()
        );
        return None;
    };
    script.npc_state_mut(event.target).live.last_hitter = Some(event.shooter);
    let hitpoints = if event.is_player && hitpoints < 1 {
        script
            .change_hitpoints(event.target, 1 - hitpoints)
            .unwrap_or(hitpoints)
    } else {
        hitpoints
    };
    if !event.is_player && hitpoints > 0 {
        script.run_damage_perception(event.target, event.shooter);
    }
    Some(DamageOutcome {
        target: event.target,
        shooter: event.shooter,
        damage,
        hitpoints,
        shooter_is_player,
        is_player: event.is_player,
        position: event.position,
    })
}
