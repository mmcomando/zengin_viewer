//! Player weapon flow: draws or sheathes the equipped weapon on input.

use tracing::{info, warn};

use crate::InstanceId;
use crate::async_runtime::{ScriptInputAction, ScriptRuntimeContext, send_log_line};
use crate::manager::ScriptManager;
use crate::state::WeaponMode;
use crate::worker::ScriptCallError;

/// Input action tags the weapon flow listens for, assigned by the world layer.
#[derive(Debug, Clone, Copy)]
pub struct WeaponFlowKeys {
    /// Equip the melee weapon.
    pub melee: u32,
    /// Equip the ranged weapon.
    pub ranged: u32,
    /// Draw or sheathe the last used weapon.
    pub draw: u32,
}

/// Draws or sheathes the player's weapon on the equip keys and toggles the last
/// used weapon on the draw key.
#[allow(clippy::infinite_loop)]
pub async fn weapon_flow(
    context: ScriptRuntimeContext,
    keys: WeaponFlowKeys,
) -> Result<(), ScriptCallError> {
    let actions = vec![
        ScriptInputAction::Gameplay(keys.melee),
        ScriptInputAction::Gameplay(keys.ranged),
        ScriptInputAction::Gameplay(keys.draw),
    ];
    loop {
        let action = context.next_input(actions.clone()).await;
        let Some(player) = context.player_instance() else {
            continue;
        };
        let ScriptInputAction::Gameplay(action) = action else {
            continue;
        };
        if action == keys.melee {
            toggle_weapon(&context, player, false).await?;
        } else if action == keys.ranged {
            toggle_weapon(&context, player, true).await?;
        } else if action == keys.draw {
            toggle_last_weapon(&context, player).await?;
        }
    }
}

/// Draws the last used weapon when it is sheathed, sheathes it when it is
/// already drawn. Falls back to the melee weapon or fists.
async fn toggle_last_weapon(
    context: &ScriptRuntimeContext,
    player: InstanceId,
) -> Result<(), ScriptCallError> {
    context
        .worker()
        .submit(move |script| apply_toggle_last_weapon(script, player))
        .await
}

fn apply_toggle_last_weapon(script: &mut ScriptManager, player: InstanceId) {
    let Some(target) = script
        .npc_state(player)
        .map(|npc| npc.equipment.last_used_weapon())
    else {
        warn!(
            "No script instance for player({}) on draw weapon",
            player.value()
        );
        return;
    };
    let drawn = script
        .npc_state(player)
        .and_then(|npc| npc.equipment.weapon_mode)
        == Some(target);
    if target == WeaponMode::Fists {
        info!(
            "Player({}) has no weapon to draw, fighting with fists",
            player.value()
        );
        script.sheathe_weapon(player);
        return;
    }
    if drawn {
        script.sheathe_weapon(player);
        return;
    }
    script.draw_weapon(player, target == WeaponMode::Ranged);
}

/// Applies one weapon toggle press for the player.
async fn toggle_weapon(
    context: &ScriptRuntimeContext,
    player: InstanceId,
    ranged: bool,
) -> Result<(), ScriptCallError> {
    let notice = context
        .worker()
        .submit(move |script| apply_toggle_weapon(script, player, ranged))
        .await?;
    if let Some(text) = notice {
        send_log_line(context, text);
    }
    Ok(())
}

fn apply_toggle_weapon(
    script: &mut ScriptManager,
    player: InstanceId,
    ranged: bool,
) -> Option<String> {
    let (equipped, drawn) = {
        let Some(instance) = script.npc_state(player) else {
            warn!(
                "No script instance for player({}) on weapon toggle",
                player.value()
            );
            return None;
        };
        let equipped = if ranged {
            instance.equipment.ranged.is_some()
        } else {
            instance.equipment.melee.is_some()
        };
        let drawn = match instance.equipment.weapon_mode {
            Some(WeaponMode::Melee) => !ranged,
            Some(WeaponMode::Ranged) => ranged,
            _ => false,
        };
        (equipped, drawn)
    };
    let name = if ranged { "ranged" } else { "melee" };
    if !equipped {
        info!(
            "Weapon toggle for player({}) ignored: no {name} weapon equipped",
            player.value()
        );
        return Some(format!("No {name} weapon equipped"));
    }
    if drawn {
        script.sheathe_weapon(player);
    } else {
        script.draw_weapon(player, ranged);
    }
    None
}
