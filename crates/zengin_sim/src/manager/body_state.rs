//! Body state queries and overrides driven by mob interaction.

use super::ScriptManager;
use crate::state::{MobSchemeLists, body_state_for_scheme};
use crate::symbol_id::InstanceId;

impl ScriptManager {
    /// Body-state scheme lists of the loaded scripts, falling back to the engine
    /// defaults when a script does not declare them.
    pub fn mob_scheme_lists(&mut self) -> MobSchemeLists {
        let mut lists = MobSchemeLists::default();
        for (symbol, list) in [
            ("mob_sit", &mut lists.sit),
            ("mob_lie", &mut lists.lie),
            ("mob_climb", &mut lists.climb),
            ("mob_notinterruptable", &mut lists.not_interruptable),
        ] {
            if let Some(value) = self.string_variable(symbol) {
                *list = value;
            }
        }
        lists
    }

    /// Resolves the body state of a mob from the `MOB_*` scheme lists of the
    /// loaded scripts, falling back to the engine defaults when a script does
    /// not declare them.
    pub fn scheme_body_state(&mut self, scheme: &str) -> i32 {
        let lists = self.mob_scheme_lists();
        body_state_for_scheme(scheme, &lists)
    }

    /// Body state of every scheme listed in the `MOB_*` lists, published once at
    /// world load so the ECS can derive a mob body state without the script lock.
    pub fn mob_body_states(&mut self) -> Vec<(String, i32)> {
        let lists = self.mob_scheme_lists();
        let mut states = Vec::new();
        for list in [
            &lists.sit,
            &lists.lie,
            &lists.climb,
            &lists.not_interruptable,
        ] {
            for scheme in list.split(',') {
                let scheme = scheme.trim();
                if scheme.is_empty() {
                    continue;
                }
                states.push((scheme.to_uppercase(), body_state_for_scheme(scheme, &lists)));
            }
        }
        states
    }

    /// Sets or clears the body state override of an npc.
    pub fn set_npc_body_state(&mut self, npc: InstanceId, body_state: Option<i32>) {
        self.npc_state_mut(npc).live.body_state = body_state;
    }
}
