//! Player mob use: condition and item checks, then the attach/toggle effect.

use bevy::log::info;
use zengin_protocol::{MobUseOutcome, SimEffect};
use zengin_sim::ScriptCallError;
use zengin_world::MobUseRequest;

use crate::script::async_runtime::ScriptRuntimeContext;

/// Applies one mob use: attaches, toggles the state, or just denies it.
pub(crate) async fn mob_use_flow(
    context: ScriptRuntimeContext,
    request: MobUseRequest,
) -> Result<(), ScriptCallError> {
    let player = request.player;
    let target = request.mob_entity;
    let condition_func = request.condition_func.clone();
    let use_with_item = request.use_with_item.clone();
    let denied = context
        .worker()
        .submit(move |script| {
            if !script.mob_condition_allows(player, &condition_func) {
                return Some(true);
            }
            script
                .refuse_missing_mob_item(player, &use_with_item)
                .then_some(false)
        })
        .await?;
    if let Some(by_condition) = denied {
        if by_condition {
            info!(
                "Player({player}) mob({target}) use denied by condition_func({})",
                request.condition_func
            );
        } else {
            info!(
                "Player({player}) mob({target}) use denied: missing item({})",
                request.use_with_item
            );
        }
        context.send_effect(SimEffect::MobUse(MobUseOutcome::Denied { player }));
        return Ok(());
    }

    if request.has_pose {
        context.send_effect(SimEffect::MobUse(MobUseOutcome::Attach {
            player,
            scheme: request.scheme,
            state: request.state,
            auto_end: request.auto_end,
        }));
        return Ok(());
    }

    context.send_effect(SimEffect::MobUse(MobUseOutcome::Toggle {
        player,
        state: request.state,
    }));
    let on_state_func = request.on_state_func;
    let state = request.state;
    context
        .worker()
        .submit(move |script| script.call_mob_state_hook(player, &on_state_func, state))
        .await?;
    Ok(())
}
