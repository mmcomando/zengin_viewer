//! Chest access checks: whether the lock opens, needs a key or a lockpick.

use zengin_sim::ScriptCallError;
use zengin_sim::manager::TALENT_PICKLOCK;
use zengin_world::{ChestAccess, ChestAccessChannel, ChestAccessRequest, ChestAccessResult};

use crate::script::async_runtime::ScriptRuntimeContext;

/// What the player may do with a chest lock.
struct ChestLock {
    locked: bool,
    cracked: bool,
    key_present: bool,
    pick_present: bool,
    has_key: bool,
    can_pick: bool,
}

fn chest_access(lock: ChestLock) -> ChestAccess {
    if !lock.locked || lock.cracked {
        return ChestAccess::Open;
    }
    if lock.has_key {
        return ChestAccess::Key;
    }
    if lock.pick_present && lock.can_pick {
        return ChestAccess::Lockpick;
    }
    if lock.key_present && lock.pick_present {
        return ChestAccess::MissingKeyOrLockpick;
    }
    if lock.key_present {
        return ChestAccess::MissingKey;
    }
    if lock.pick_present {
        return ChestAccess::MissingLockpick;
    }
    ChestAccess::Open
}

fn refusal_function(access: ChestAccess) -> Option<&'static str> {
    match access {
        ChestAccess::MissingKey => Some("player_mob_missing_key"),
        ChestAccess::MissingLockpick => Some("player_mob_missing_lockpick"),
        ChestAccess::MissingKeyOrLockpick => Some("player_mob_missing_key_or_lockpick"),
        ChestAccess::Open | ChestAccess::Key | ChestAccess::Lockpick => None,
    }
}

/// Runs the one-shot chest access checks and reports the result.
pub(crate) async fn chest_access_flow(
    context: ScriptRuntimeContext,
    channel: ChestAccessChannel,
    request: ChestAccessRequest,
) -> Result<(), ScriptCallError> {
    let player = request.player;
    let key = request.key.clone();
    let pick_string = request.pick_string.clone();
    let locked = request.locked;
    let cracked = request.cracked;
    let access = context
        .worker()
        .submit(move |script| {
            let key_present = !key.trim().is_empty();
            let pick_present = !pick_string.trim().is_empty();
            let has_key = key_present
                && script
                    .symbol_object(&key.trim().to_lowercase())
                    .is_some_and(|item| script.item_count(player, item) > 0);
            let can_pick = pick_present
                && script.talent_skill(player, TALENT_PICKLOCK) != 0
                && script.has_lockpick(player);
            let lock = ChestLock {
                locked,
                cracked,
                key_present,
                pick_present,
                has_key,
                can_pick,
            };
            let access = chest_access(lock);
            if let Some(function) = refusal_function(access) {
                script.call_player_refusal(player, function);
            }
            access
        })
        .await?;
    channel.send(ChestAccessResult {
        player_entity: request.player_entity,
        player,
        chest: request.chest,
        access,
        vob_name: request.vob_name,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use zengin_world::ChestAccess;

    use super::{ChestLock, chest_access};

    #[allow(clippy::fn_params_excessive_bools)]
    fn access(
        locked: bool,
        cracked: bool,
        key: bool,
        pick: bool,
        has_key: bool,
        can_pick: bool,
    ) -> ChestAccess {
        chest_access(ChestLock {
            locked,
            cracked,
            key_present: key,
            pick_present: pick,
            has_key,
            can_pick,
        })
    }

    #[test]
    fn unlocked_and_cracked_chests_open() {
        assert_eq!(
            access(false, false, true, true, false, false),
            ChestAccess::Open
        );
        assert_eq!(
            access(true, true, true, true, false, false),
            ChestAccess::Open
        );
    }

    #[test]
    fn a_held_key_wins_over_lockpicking() {
        assert_eq!(
            access(true, false, true, true, true, true),
            ChestAccess::Key
        );
    }

    #[test]
    fn lockpicking_needs_talent_and_a_pick() {
        assert_eq!(
            access(true, false, false, true, false, true),
            ChestAccess::Lockpick
        );
        assert_eq!(
            access(true, false, false, true, false, false),
            ChestAccess::MissingLockpick
        );
    }

    #[test]
    fn missing_key_and_pick_requirements_are_reported() {
        assert_eq!(
            access(true, false, true, false, false, true),
            ChestAccess::MissingKey
        );
        assert_eq!(
            access(true, false, true, true, false, false),
            ChestAccess::MissingKeyOrLockpick
        );
    }

    #[test]
    fn a_lock_without_key_or_pick_opens() {
        assert_eq!(
            access(true, false, false, false, false, false),
            ChestAccess::Open
        );
    }

    #[test]
    fn key_or_pick_data_on_an_unlocked_chest_is_ignored() {
        assert_eq!(
            access(false, false, true, true, false, true),
            ChestAccess::Open
        );
    }
}
