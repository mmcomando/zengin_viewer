use super::*;
use crate::script::symbol_id::ItemSymbolId;

impl ImportCallState {
    /// Nearest free mob with `scheme` within [`MOB_SEARCH_RADIUS`] of the npc,
    /// the way `Wld_IsMobAvailable`/`Wld_GetMobState` see the world.
    pub fn available_mob(&self, npc: InstanceId, scheme: &str) -> Option<&ScriptMob> {
        let position = {
            let npc = self.npc_state(npc)?;
            npc.live.position?
        };
        nearest_free_mob(self.mobs.get(scheme)?, position)
    }

    /// Count of `item` in the named container, `0` when the container or the
    /// item is unknown. `name` has to be canonical (lowercased).
    pub fn container_item_count(&self, name: &str, item: ItemSymbolId) -> i32 {
        self.containers.get(name).map_or(0, |items| {
            items
                .iter()
                .find(|(entry, _)| *entry == item)
                .map_or(0, |(_, count)| *count)
        })
    }

    /// Canonical (lowercased) scheme of a mob name string id.
    pub fn mob_scheme(&self, raw: i32) -> Option<StringCanon> {
        let id = self.symbol_table.string(raw)?;
        self.get_canon_string(id)
    }
}

/// Nearest unoccupied mob to `position` within [`MOB_SEARCH_RADIUS`].
pub(super) fn nearest_free_mob(mobs: &[ScriptMob], position: Vec3) -> Option<&ScriptMob> {
    let radius_squared = MOB_SEARCH_RADIUS * MOB_SEARCH_RADIUS;
    mobs.iter()
        .filter(|mob| !mob.occupied)
        .map(|mob| (mob, mob.position.distance_squared(position)))
        .filter(|(_, distance)| *distance <= radius_squared)
        .min_by(|(_, left), (_, right)| left.total_cmp(right))
        .map(|(mob, _)| mob)
}
