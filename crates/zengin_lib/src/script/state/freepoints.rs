use super::*;

impl ImportCallState {
    /// Nearest freepoint whose name contains `query` within
    /// [`FREEPOINT_SEARCH_RADIUS`] of the npc, skipping points held by another
    /// npc. `next` also excludes the point the npc is standing on.
    pub fn available_freepoint(
        &self,
        npc: InstanceId,
        query: &str,
        next: bool,
    ) -> Option<&ScriptFreePoint> {
        let position = {
            let npc = self.npc_state(npc)?;
            npc.live.position?
        };
        let current = self.npc_freepoint.get(&npc).map(String::as_str);
        let radius_squared = FREEPOINT_SEARCH_RADIUS * FREEPOINT_SEARCH_RADIUS;
        self.freepoints
            .iter()
            .filter(|point| point.name.contains(query))
            .filter(|point| !next || Some(point.name.as_str()) != current)
            .filter(|point| {
                self.freepoint_users
                    .get(&point.name)
                    .is_none_or(|user| *user == npc)
            })
            .map(|point| (point, point.position.distance_squared(position)))
            .filter(|(_, distance)| *distance <= radius_squared)
            .min_by(|(_, left), (_, right)| left.total_cmp(right))
            .map(|(point, _)| point)
    }


    /// Marks a freepoint as used by the npc, releasing its previous one.
    pub fn assign_freepoint(&mut self, npc: InstanceId, point_name: &str) {
        self.release_freepoint(npc);
        self.freepoint_users.insert(point_name.to_string(), npc);
        self.npc_freepoint.insert(npc, point_name.to_string());
    }


    /// Frees the freepoint held by the npc.
    pub fn release_freepoint(&mut self, npc: InstanceId) {
        let Some(point_name) = self.npc_freepoint.remove(&npc) else {
            return;
        };
        self.freepoint_users.remove(&point_name);
    }


    /// Resolves a freepoint for `AI_GotoFP`/`AI_GotoNextFP`, holds it for the
    /// npc and queues the walk.
    pub fn goto_freepoint(&mut self, npc: i32, waypoint: i32, next: bool) {
        let Some(npc_id) = self.symbol_table.instance(npc) else {
            return;
        };
        let Some(query) = self.canon_string_arg(waypoint) else {
            return;
        };
        let Some(point_name) = self
            .available_freepoint(npc_id, query.as_str(), next)
            .map(|point| point.name.clone())
        else {
            bevy::log::debug!("AI_GotoFP npc({npc}) has no free freepoint({query})");
            return;
        };
        self.assign_freepoint(npc_id, &point_name);
        bevy::log::debug!("npc({npc}) AI_GotoFP freepoint({point_name})");
        self.output.send(ScriptOutput::GotoFreepoint {
            instance_id: npc_id,
            point_name: StringCanon::new(point_name),
        });
    }


    /// Freepoint the npc is heading to or standing on.
    pub fn npc_freepoint(&self, npc: InstanceId) -> Option<&str> {
        self.npc_freepoint.get(&npc).map(String::as_str)
    }


    /// `Wld_IsFPAvailable` / `Wld_IsNextFPAvailable` as a script return value.
    pub fn freepoint_available(&self, npc: i32, fp_name: i32, next: bool) -> i32 {
        let Some(npc) = self.symbol_table.instance(npc) else {
            return 0;
        };
        let Some(query) = self.canon_string_arg(fp_name) else {
            return 0;
        };
        i32::from(
            self.available_freepoint(npc, query.as_str(), next)
                .is_some(),
        )
    }


    /// Whether the npc stands on a freepoint whose name contains `query`.
    pub fn npc_is_on_freepoint(&self, npc: InstanceId, query: &str) -> bool {
        let Some(point_name) = self.npc_freepoint(npc) else {
            return false;
        };
        if !point_name.contains(query) {
            return false;
        }
        let Some(point) = self
            .freepoints
            .iter()
            .find(|point| point.name == point_name)
        else {
            return false;
        };
        self.npc_state(npc)
            .and_then(|npc| npc.live.position)
            .is_some_and(|position| point.position.distance(position) <= MAX_AI_USE_DISTANCE)
    }

}
