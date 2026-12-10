use super::*;

impl ImportCallState {
    /// Rebuilds the guild attitude matrix from a square table symbol
    /// (`GIL_ATTITUDES`): entry `i * side + j` is the attitude of guild `i`
    /// toward guild `j`.
    pub fn exchange_guild_attitudes(&mut self, symbol: u32) {
        let Some(values) = self
            .typed
            .variable(symbol)
            .map(|values| values.words().to_vec())
        else {
            warn!("guild attitude table symbol({symbol}) has no value slot");
            return;
        };
        let side = (values.len() as f64).sqrt() as usize;
        if side == 0 || side * side != values.len() {
            warn!(
                "guild attitude table symbol({symbol}) is not a square table({})",
                values.len()
            );
            return;
        }
        self.guild_attitudes.clear();
        for guild in 0..side {
            for other in 0..side {
                self.guild_attitudes
                    .insert((guild as i32, other as i32), values[guild * side + other]);
            }
        }
    }

    /// Attitude `npc` holds toward `other`: the non-player side's temporary or
    /// permanent attitude, else the guild attitude matrix.
    pub fn npc_attitude(&self, npc: InstanceId, other: InstanceId, temporary: bool) -> i32 {
        let player = self.player_instance;
        let speaker = match (Some(npc) == player, Some(other) == player) {
            (false, true) => Some(npc),
            (true, false) => Some(other),
            _ => None,
        };
        if let Some(speaker) = speaker {
            let attitudes = self
                .npc_state(speaker)
                .map(|speaker| (speaker.social.temp_attitude, speaker.social.attitude));
            if let Some((temp_attitude, attitude)) = attitudes {
                if temporary && let Some(attitude) = temp_attitude {
                    return attitude;
                }
                if let Some(attitude) = attitude {
                    return attitude;
                }
            }
        }

        let guild =
            |instance: InstanceId| self.typed.npc(instance.value() as u32).map(|npc| npc.guild);
        match (guild(npc), guild(other)) {
            (Some(guild_npc), Some(guild_other)) => {
                // Guilds outside the human guild table (monsters) have no row:
                // same guild is friendly, anything else hostile.
                let same_guild = guild_npc == guild_other;
                self.guild_attitudes
                    .get(&(guild_npc, guild_other))
                    .copied()
                    .unwrap_or(if same_guild {
                        crate::host::ATT_FRIENDLY
                    } else {
                        crate::host::ATT_HOSTILE
                    })
            }
            _ => crate::host::ATT_NEUTRAL,
        }
    }

    /// Whether `npc` considers `other` hostile (`Npc::isEnemy`).
    pub fn is_enemy(&self, npc: InstanceId, other: InstanceId) -> bool {
        self.npc_attitude(npc, other, true) == crate::host::ATT_HOSTILE
    }

    /// Nearest live npc `npc` is hostile to and can sense within its
    /// `PERC_ASSESSENEMY` range, the way `Npc::updateNearestEnemy` picks one.
    /// The cached sight set filters candidates when the world side built it;
    /// npcs without a set fall back to distance only.
    pub fn nearest_enemy(&self, npc: InstanceId) -> Option<InstanceId> {
        let (position, seen) = {
            let state = self.npc_state(npc)?;
            if state.live.dead || state.live.knocked_out {
                return None;
            }
            (state.live.position?, state.perception.seen.clone())
        };
        let senses_range = self
            .typed
            .npc(npc.value() as u32)
            .map_or(0, |npc| npc.senses_range);
        let range = self.perc_range(PERC_ASSESSENEMY, senses_range);
        if range <= 0 {
            return None;
        }
        let range_squared = to_world_units(range as f32).powi(2);
        let mut best: Option<(InstanceId, f32)> = None;
        for (&candidate, runtime) in &self.loaded_state.npc_instances {
            let candidate = candidate.instance();
            if candidate == npc {
                continue;
            }
            if seen.as_ref().is_some_and(|seen| !seen.contains(&candidate)) {
                continue;
            }
            let candidate_position = {
                let runtime = runtime.read().unwrap_or_else(PoisonError::into_inner);
                if runtime.live.dead || runtime.live.knocked_out {
                    continue;
                }
                let Some(candidate_position) = runtime.live.position else {
                    continue;
                };
                candidate_position
            };
            let distance = (candidate_position - position).length_squared();
            if distance > range_squared || !self.is_enemy(npc, candidate) {
                continue;
            }
            let better = match best {
                None => true,
                Some((best_id, best_distance)) => match distance.total_cmp(&best_distance) {
                    std::cmp::Ordering::Less => true,
                    std::cmp::Ordering::Equal => candidate < best_id,
                    std::cmp::Ordering::Greater => false,
                },
            };
            if better {
                best = Some((candidate, distance));
            }
        }
        best.map(|(instance, _)| instance)
    }
}
