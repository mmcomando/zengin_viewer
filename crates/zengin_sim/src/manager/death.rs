//! Engine side of npc death: runs the `ZS_DEAD` script state the way the
//! engine's `onNoHealth` does, so xp, quest counters and kill flags update.

use tracing::warn;

use crate::{InstanceId, ScriptOutput};
use daedalus_typed::PERC_ASSESSMURDER;

impl super::ScriptManager {
    /// Runs the `ZS_DEAD` state for a dying npc. The engine's `onNoHealth`
    /// discards the previous state without running its end hook
    /// (`clearState` with `noFinalize`), so the dead npc never performs
    /// fight-end behavior. The death state is installed as the current state
    /// and its init and one loop step run.
    ///
    /// The npc position is still valid during the calls so scripts can measure
    /// distances; the caller clears it afterwards. `None` clears `other`, like
    /// the engine's `onNoHealth` with no `lastHit`.
    pub fn call_death_state(&mut self, npc: InstanceId, killer: Option<InstanceId>) {
        match killer {
            Some(killer) => self.set_other(killer),
            None => self.clear_other(),
        }
        self.set_victim(None);

        let death = self.try_get_function_id("zs_dead");

        // Liveness checks (`Npc_IsDead`, `c_npcisdown`) read this.
        let mut state = self.npc_state_mut(npc);
        state.live.dead = true;
        state.live.knocked_out = false;
        drop(state);

        let Some(death) = death else {
            warn!(
                "No zs_dead script function, npc({}) dies without death scripts",
                npc.value()
            );
            return;
        };
        let functions = self.resolve_routine_functions(death);
        self.call_routine_start(npc, functions);
        // The engine keeps looping the dead state while the corpse exists. The
        // viewer despawns the npc, one step is enough for its one-time work.
        self.call_routine_loop(npc, functions);
    }

    /// Installs and starts the `ZS_UNCONSCIOUS` state, the knockout counterpart
    /// of [`Self::call_death_state`]. The previous state's end hook is skipped
    /// like the engine's `onNoHealth`. Returns the state functions so the npc
    /// flow can keep looping it.
    pub fn call_unconscious_state(
        &mut self,
        npc: InstanceId,
        killer: Option<InstanceId>,
    ) -> Option<crate::state::RoutineFunctions> {
        match killer {
            Some(killer) => self.set_other(killer),
            None => self.clear_other(),
        }
        self.set_victim(None);
        self.set_knocked_out(npc, true);

        let state = self.try_get_function_id("zs_unconscious")?;
        let functions = self.resolve_routine_functions(state);
        self.call_routine_start(npc, functions);
        Some(functions)
    }

    /// Kills a knocked-out npc from a finishing move. The downed damage guard
    /// does not apply, the death request goes through the regular
    /// `Npc_ChangeAttribute`-style output so the corpse flow runs normally.
    pub fn finish_knockout(&mut self, npc: InstanceId, killer: Option<InstanceId>) -> bool {
        let Some(hitpoints) = self.npc_data(npc.value() as u32).map(|npc| npc.hitpoints) else {
            return false;
        };
        let Some(state) = self.npc_state(npc) else {
            return false;
        };
        if state.live.dead || !state.live.knocked_out {
            return false;
        }
        drop(state);

        self.npc_state_mut(npc).live.last_hitter = killer;
        self.change_hitpoints(npc, -hitpoints);
        self.pending_changes()
            .npc_deaths
            .entry(npc)
            .or_insert(killer);
        self.output().signals().mark_npc_deaths();
        self.output().send(ScriptOutput::NpcDied {
            instance: npc,
            killer,
            knocked_out: true,
        });
        if let Some(killer) = killer {
            self.broadcast_fight_perception(npc, killer, PERC_ASSESSMURDER);
        }
        true
    }

    /// Runs the death state and clears the state the corpse no longer owns: its
    /// position becomes invalid and the weapons leave its hands.
    pub fn finish_death(&mut self, npc: InstanceId, killer: Option<InstanceId>) {
        self.call_death_state(npc, killer);
        let mut state = self.npc_state_mut(npc);
        state.live.position = None;
        state.live.room = None;
        state.live.knocked_out = false;
        // The corpse keeps its armor visual, but no weapon stays in its hand:
        // the drawn one drops and the rest stays in the inventory.
        state.equipment.melee = None;
        state.equipment.ranged = None;
        state.equipment.weapon_mode = None;
    }
}
