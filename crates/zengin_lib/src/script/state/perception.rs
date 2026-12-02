use super::*;

impl ImportCallState {
    /// Perception range in engine units, `default` when the script did not set
    /// one (`Perc_SetRange` runs from `initperceptions` at world load).
    pub fn perc_range(&self, perception: i32, default: i32) -> i32 {
        self.perc_ranges
            .get(&perception)
            .copied()
            .unwrap_or(default)
    }

    /// Sight radius of `npc` in world units: the `senses_range` the engine uses
    /// for `Npc_CanSeeNpc`, the default when the script left it unset.
    pub fn sight_range(&self, npc: InstanceId) -> f32 {
        self.typed
            .npc(npc.value() as u32)
            .map(|npc| to_world_units(npc.senses_range as f32))
            .filter(|range| *range > 0.0)
            .unwrap_or(DEFAULT_SIGHT_RANGE_METERS)
    }

    /// Rebuilds the cached set of npcs `npc` can see: every live npc within
    /// [`sight_range`](Self::sight_range) for which `blocked` reports no static
    /// geometry between the two roots.
    pub fn refresh_visibility(
        &mut self,
        npc: InstanceId,
        blocked: &mut dyn FnMut(Vec3, Vec3) -> bool,
    ) {
        let Some(position) = self.npc_state(npc).and_then(|npc| npc.live.position) else {
            // Without an entity (dead, not spawned) there is nothing to see.
            self.store_seen(npc, HashSet::new());
            return;
        };
        let range = self.sight_range(npc);
        let range_squared = range * range;
        let mut seen = HashSet::new();
        for (&candidate, runtime) in &self.loaded_state.npc_instances {
            let candidate = candidate.instance();
            if candidate == npc {
                continue;
            }
            let candidate_position = {
                let runtime = runtime.read().unwrap_or_else(PoisonError::into_inner);
                if runtime.live.dead {
                    continue;
                }
                let Some(candidate_position) = runtime.live.position else {
                    continue;
                };
                candidate_position
            };
            if (candidate_position - position).length_squared() > range_squared {
                continue;
            }
            if blocked(position, candidate_position) {
                continue;
            }
            seen.insert(candidate);
        }
        self.store_seen(npc, seen);
    }

    /// Stores a sight set computed by the ECS publisher.
    pub(crate) fn set_perception_seen(&mut self, npc: InstanceId, seen: HashSet<InstanceId>) {
        self.store_seen(npc, seen);
    }

    /// Cached answer to whether `npc` sees `other`, `None` when no set was built
    /// for this npc yet.
    pub fn cached_sight(&self, npc: InstanceId, other: InstanceId) -> Option<bool> {
        self.npc_state(npc)?
            .perception
            .seen
            .as_ref()
            .map(|seen| seen.contains(&other))
    }

    /// Whether `other` is inside the npc ±100° view cone (`Npc_CanSeeNpc`).
    /// `true` when the facing or a position is unknown, so the cone never hides
    /// an npc the world side did not describe.
    pub fn in_view_cone(&self, npc: InstanceId, other: InstanceId) -> bool {
        let Some((facing, position)) = self
            .npc_state(npc)
            .and_then(|state| Some((state.live.facing?, state.live.position?)))
        else {
            return true;
        };
        let Some(other_position) = self.npc_state(other).and_then(|state| state.live.position)
        else {
            return true;
        };
        let Some(to_other) = horizontal_offset(position, other_position).try_normalize() else {
            return true;
        };
        facing.dot(to_other) > VIEW_CONE_COS
    }

    /// Whether `npc` sees `other`: the refreshed sight set (with the view cone
    /// unless `free_los`) or, for npcs never scanned, distance only.
    pub fn can_see(&self, npc: InstanceId, other: InstanceId, free_los: bool) -> bool {
        if let Some(seen) = self.cached_sight(npc, other) {
            return seen && (free_los || self.in_view_cone(npc, other));
        }
        let positions = (
            self.npc_state(npc).and_then(|npc| npc.live.position),
            self.npc_state(other).and_then(|npc| npc.live.position),
        );
        let (Some(npc_position), Some(other_position)) = positions else {
            return false;
        };
        (npc_position - other_position).length() <= self.sight_range(npc)
    }

    /// Writes the visibility cache without recording the npc as changed, it is
    /// scratch data the ECS side mirrors nothing from.
    fn store_seen(&mut self, npc: InstanceId, seen: HashSet<InstanceId>) {
        let Some(key) = crate::script::symbol_id::NpcObjectId::from_instance(npc) else {
            return;
        };
        let Some(runtime) = self.loaded_state.npc_instances.get(&key) else {
            return;
        };
        let mut runtime = runtime.write().unwrap_or_else(PoisonError::into_inner);
        runtime.perception.seen = Some(seen);
    }
}
