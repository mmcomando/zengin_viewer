//! Combat damage flow: runs the script damage calculation on the worker and
//! publishes the result as an effect.

use tracing::warn;

use crate::async_runtime::ScriptRuntimeContext;
use crate::manager::ScriptManager;
use crate::worker::ScriptCallError;
use daedalus_typed::{
    PERC_ASSESSDEFEAT, PERC_ASSESSFIGHTSOUND, PERC_ASSESSMURDER, PERC_ASSESSOTHERSDAMAGE,
};
use zengin_protocol::{DamageOutcome, HitEvent, SimEffect};

/// Runs the single damage flow until the channel closes.
pub async fn damage_flow(context: ScriptRuntimeContext) -> Result<(), ScriptCallError> {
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
            .is_some_and(|npc| npc.live.dead || npc.live.knocked_out)
    {
        return None;
    }
    let shooter_is_player = script.player_instance() == Some(event.shooter);
    let combat_hit = event.damage.is_none();
    let damage = match event.damage {
        Some(damage) => damage,
        None => {
            let Some(damage) = script.combat_damage(event.shooter, event.target, event.attack)
            else {
                warn!(
                    "Damage ignored: no combat stats for attacker({}) or target({})",
                    event.shooter.value(),
                    event.target.value()
                );
                return None;
            };
            damage
        }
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
    let knocked_out = !event.is_player
        && script.is_knockout(event.target, event.shooter, event.attack, hitpoints);
    let hitpoints = if knocked_out {
        script
            .change_hitpoints(event.target, 1 - hitpoints)
            .unwrap_or(1)
    } else {
        hitpoints
    };
    if knocked_out {
        script.set_knocked_out(event.target, true);
    }
    if combat_hit {
        if !event.is_player && hitpoints > 0 {
            script.run_damage_perception(event.target, event.shooter);
        }
        script.broadcast_fight_perception(event.target, event.shooter, PERC_ASSESSFIGHTSOUND);
        let reaction = if knocked_out {
            PERC_ASSESSDEFEAT
        } else if hitpoints <= 0 {
            PERC_ASSESSMURDER
        } else {
            PERC_ASSESSOTHERSDAMAGE
        };
        script.broadcast_fight_perception(event.target, event.shooter, reaction);
    }
    Some(DamageOutcome {
        target: event.target,
        shooter: event.shooter,
        damage,
        hitpoints,
        knocked_out,
        shooter_is_player,
        is_player: event.is_player,
        position: event.position,
    })
}
