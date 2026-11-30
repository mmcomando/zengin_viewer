//! Combat damage flow: runs the script damage calculation on the worker and
//! publishes the result for the ECS to apply.

use bevy::log::warn;
use bevy::prelude::*;

use crate::script::async_runtime::{ScriptFlowRuntime, ScriptRuntimeContext};
use crate::script::state::DamageResolved;
use crate::script::worker::ScriptCallError;
use crate::{ScriptDamageEvent, ScriptManager};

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
            context.messages().damage_resolved.send(resolved);
        }
    }
}

fn script_worker(script: &mut ScriptManager, event: ScriptDamageEvent) -> Option<DamageResolved> {
    if !event.is_player
        && script
            .npc_state(event.target_instance)
            .is_some_and(|npc| npc.live.dead)
    {
        return None;
    }
    let shooter_is_player = script.player_instance() == Some(event.shooter);
    let Some(damage) = script.combat_damage(event.shooter, event.target_instance, event.attack)
    else {
        warn!(
            "Damage ignored: no combat stats for attacker({}) or target({})",
            event.shooter.value(),
            event.target_instance.value()
        );
        return None;
    };
    let Some(hitpoints) = script.change_hitpoints(event.target_instance, -damage) else {
        warn!(
            "Damage ignored: no hitpoints data for instance({})",
            event.target_instance.value()
        );
        return None;
    };
    script.npc_state_mut(event.target_instance).live.last_hitter = Some(event.shooter);
    let hitpoints = if event.is_player && hitpoints < 1 {
        script
            .change_hitpoints(event.target_instance, 1 - hitpoints)
            .unwrap_or(hitpoints)
    } else {
        hitpoints
    };
    if !event.is_player && hitpoints > 0 {
        script.run_damage_perception(event.target_instance, event.shooter);
    }
    Some(DamageResolved {
        target: event.target,
        target_instance: event.target_instance,
        shooter: event.shooter,
        damage,
        hitpoints,
        shooter_is_player,
        is_player: event.is_player,
        position: event.position,
    })
}
