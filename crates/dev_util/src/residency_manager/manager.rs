use std::collections::{HashSet, VecDeque};

use bevy::prelude::Resource;
use slotmap::SlotMap;

use crate::perf_debug;

use super::config::ResidencyConfig;
use super::handle::ResidencyHandle;
use super::position::RoughPositionXZ;
use super::state::{ResidencyRequest, ResidencyState};

/// Schedules managed handles and turns significance into spawn/despawn
/// requests.
///
/// Each handle lives in exactly one significance tier. Every tick a tier pops
/// up to `len / period + 1` entries, capped by the tier length, from its front
/// and pushes each current handle to the back of its new tier. The extra entry
/// covers the remainder, so every handle is revisited in about `period` frames
/// without remainder bookkeeping.
/// Queue entries carry a serial; changing a handle's tier or inputs out of turn
/// makes the old entry stale instead of removing it from the deque.
///
/// A request flips the handle's state immediately. The caller must apply the
/// requests in the order returned by [`take_requests`](Self::take_requests), and
/// tolerate entities that are already gone or not spawned yet.
#[derive(Resource)]
pub struct ResidencyManager {
    entries: SlotMap<ResidencyHandle, Entry>,
    queues: Vec<VecDeque<Scheduled>>,
    immediate: Vec<ResidencyHandle>,
    immediate_set: HashSet<ResidencyHandle>,
    requests: VecDeque<ResidencyRequest>,
    config: ResidencyConfig,
    next_serial: u64,
    viewpoint: RoughPositionXZ,
}

struct Entry {
    state: ResidencyState,
    position: RoughPositionXZ,
    radius: f32,
    significance: Option<f32>,
    tier: usize,
    serial: u64,
}

impl Entry {
    fn significance_at(&self, viewpoint: RoughPositionXZ) -> f32 {
        self.position.distance(viewpoint) / self.radius
    }
}

#[derive(Clone, Copy)]
struct Scheduled {
    handle: ResidencyHandle,
    serial: u64,
}

/// Bounding radius in meters used until the caller sets another one.
const DEFAULT_RADIUS: f32 = 1.0;

// Perf field names for the first eight tiers; extra tiers share the fallback
// names returned by the helpers below.
const TIER_LEN_FIELDS: [&str; 8] = [
    "tier0_len",
    "tier1_len",
    "tier2_len",
    "tier3_len",
    "tier4_len",
    "tier5_len",
    "tier6_len",
    "tier7_len",
];

const TIER_EVAL_FIELDS: [&str; 8] = [
    "tier0_eval",
    "tier1_eval",
    "tier2_eval",
    "tier3_eval",
    "tier4_eval",
    "tier5_eval",
    "tier6_eval",
    "tier7_eval",
];

impl ResidencyManager {
    /// Creates a manager with `config` and one empty queue per tier.
    ///
    /// The configuration is trusted in release builds; invalid tiers can panic
    /// on the first tick.
    pub fn new(config: ResidencyConfig) -> Self {
        debug_assert!(
            !config.tiers.is_empty(),
            "residency config needs at least one tier"
        );
        debug_assert!(
            config.tiers.iter().all(|tier| tier.period_frames > 0),
            "residency tier periods must be at least one frame"
        );
        debug_assert!(
            config
                .tiers
                .windows(2)
                .all(|pair| pair[0].max_significance < pair[1].max_significance),
            "residency tier thresholds must be strictly ascending"
        );
        debug_assert!(
            config.despawn_significance >= config.spawn_significance,
            "residency despawn threshold must not be below the spawn threshold"
        );

        let queues = config.tiers.iter().map(|_| VecDeque::new()).collect();
        Self {
            entries: SlotMap::with_key(),
            queues,
            immediate: Vec::new(),
            immediate_set: HashSet::new(),
            requests: VecDeque::new(),
            config,
            next_serial: 0,
            viewpoint: RoughPositionXZ::default(),
        }
    }

    /// Registers a handle whose entity already exists. The radius starts at
    /// one meter; call [`set_radius`](Self::set_radius) before the first tick
    /// when the object has different bounds.
    pub fn add_present(&mut self, position: RoughPositionXZ) -> ResidencyHandle {
        self.insert(ResidencyState::Present, position)
    }

    /// Registers a handle whose entity is not spawned yet. The radius starts at
    /// one meter; call [`set_radius`](Self::set_radius) before the first tick
    /// when the object has different bounds.
    pub fn add_stored(&mut self, position: RoughPositionXZ) -> ResidencyHandle {
        self.insert(ResidencyState::Stored, position)
    }

    /// Removes the handle and all of its scheduling state.
    pub fn remove(&mut self, handle: ResidencyHandle) -> bool {
        self.immediate_set.remove(&handle);
        self.entries.remove(handle).is_some()
    }

    /// Updates the rough position and evaluates the handle on the next tick.
    pub fn set_position(&mut self, handle: ResidencyHandle, position: RoughPositionXZ) -> bool {
        {
            let Some(entry) = self.entries.get_mut(handle) else {
                return false;
            };
            if entry.position == position {
                return true;
            }
            entry.position = position;
        }
        self.schedule_immediate(handle);
        true
    }

    /// Updates the bounding radius and evaluates the handle on the next tick.
    ///
    /// Returns `false` when the handle is missing or `radius` is not positive
    /// and finite.
    pub fn set_radius(&mut self, handle: ResidencyHandle, radius: f32) -> bool {
        if !(radius.is_finite() && radius > 0.0) {
            debug_assert!(
                false,
                "residency radius must be positive and finite, got {radius}"
            );
            return false;
        }
        {
            let Some(entry) = self.entries.get_mut(handle) else {
                return false;
            };
            if entry.radius == radius {
                return true;
            }
            entry.radius = radius;
        }
        self.schedule_immediate(handle);
        true
    }

    /// Drops every handle, queued request and cached significance while keeping
    /// the configuration.
    pub fn clear(&mut self) {
        self.entries.clear();
        for queue in &mut self.queues {
            queue.clear();
        }
        self.immediate.clear();
        self.immediate_set.clear();
        self.requests.clear();
        self.next_serial = 0;
        self.viewpoint = RoughPositionXZ::default();
    }

    /// Takes the queued spawn/despawn requests in the order they were decided.
    /// Handles removed in the meantime are dropped.
    pub fn take_requests(&mut self) -> Vec<ResidencyRequest> {
        let mut requests = Vec::new();
        while let Some(request) = self.requests.pop_front() {
            if self.entries.contains_key(request.handle()) {
                requests.push(request);
            }
        }
        requests
    }

    pub fn state(&self, handle: ResidencyHandle) -> Option<ResidencyState> {
        self.entries.get(handle).map(|entry| entry.state)
    }

    pub fn position(&self, handle: ResidencyHandle) -> Option<RoughPositionXZ> {
        self.entries.get(handle).map(|entry| entry.position)
    }

    /// `None` when the handle is missing. The value is positive and finite.
    pub fn radius(&self, handle: ResidencyHandle) -> Option<f32> {
        self.entries.get(handle).map(|entry| entry.radius)
    }

    /// Significance from the last evaluation, `None` until the handle has been
    /// evaluated.
    pub fn significance(&self, handle: ResidencyHandle) -> Option<f32> {
        self.entries
            .get(handle)
            .and_then(|entry| entry.significance)
    }

    /// Distance in meters from the current viewpoint to the stored rough
    /// position.
    pub fn distance(&self, handle: ResidencyHandle) -> Option<f32> {
        self.entries
            .get(handle)
            .map(|entry| entry.position.distance(self.viewpoint))
    }

    pub fn tier(&self, handle: ResidencyHandle) -> Option<usize> {
        self.entries.get(handle).map(|entry| entry.tier)
    }

    pub fn config(&self) -> &ResidencyConfig {
        &self.config
    }

    pub fn viewpoint(&self) -> RoughPositionXZ {
        self.viewpoint
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn handles(&self) -> impl Iterator<Item = ResidencyHandle> + '_ {
        self.entries.keys()
    }

    pub fn iter(&self) -> impl Iterator<Item = (ResidencyHandle, ResidencyState)> + '_ {
        self.entries
            .iter()
            .map(|(handle, entry)| (handle, entry.state))
    }

    /// Advances one frame at `viewpoint`, evaluating newly changed and scheduled
    /// handles.
    pub fn tick(&mut self, viewpoint: RoughPositionXZ) {
        let perf = perf_debug!();
        self.viewpoint = viewpoint;

        let immediate = std::mem::take(&mut self.immediate);
        perf.record_count("immediate", immediate.len());
        self.immediate_set.clear();
        for handle in immediate {
            self.evaluate(handle);
        }

        for tier in 0..self.queues.len() {
            let len = self.queues[tier].len();
            perf.record_count(tier_len_field(tier), len);
            let chunk = tier_chunk(len, self.config.tiers[tier].period_frames);
            let mut evaluated = 0;
            for _ in 0..chunk {
                let Some(scheduled) = self.queues[tier].pop_front() else {
                    break;
                };
                let current = self
                    .entries
                    .get(scheduled.handle)
                    .is_some_and(|entry| entry.serial == scheduled.serial);
                if current {
                    self.evaluate(scheduled.handle);
                    evaluated += 1;
                }
            }
            perf.record_count(tier_eval_field(tier), evaluated);
        }
    }

    fn insert(&mut self, state: ResidencyState, position: RoughPositionXZ) -> ResidencyHandle {
        let handle = self.entries.insert(Entry {
            state,
            position,
            radius: DEFAULT_RADIUS,
            significance: None,
            tier: 0,
            serial: 0,
        });
        self.schedule_immediate(handle);
        handle
    }

    fn schedule_immediate(&mut self, handle: ResidencyHandle) {
        if self.immediate_set.insert(handle) {
            self.immediate.push(handle);
        }
    }

    fn evaluate(&mut self, handle: ResidencyHandle) {
        let Some((state, tier)) = self
            .entries
            .get(handle)
            .map(|entry| (entry.state, entry.tier))
        else {
            return;
        };
        let significance = self.refresh_significance(handle);
        match state {
            ResidencyState::Present if significance > self.config.despawn_significance => {
                self.request(handle, ResidencyState::Stored);
            }
            ResidencyState::Stored if significance < self.config.spawn_significance => {
                self.request(handle, ResidencyState::Present);
            }
            _ => {}
        }

        self.enqueue(handle, significance, tier);
    }

    fn refresh_significance(&mut self, handle: ResidencyHandle) -> f32 {
        let viewpoint = self.viewpoint;
        let Some(entry) = self.entries.get_mut(handle) else {
            return f32::INFINITY;
        };
        let significance = entry.significance_at(viewpoint);
        entry.significance = Some(significance);
        significance
    }

    fn request(&mut self, handle: ResidencyHandle, state: ResidencyState) {
        let request = match state {
            ResidencyState::Stored => ResidencyRequest::Despawn(handle),
            ResidencyState::Present => ResidencyRequest::Spawn(handle),
        };
        let serial = self.take_serial();
        {
            let Some(entry) = self.entries.get_mut(handle) else {
                return;
            };
            entry.state = state;
            entry.serial = serial;
        }
        self.requests.push_back(request);
    }

    fn enqueue(&mut self, handle: ResidencyHandle, significance: f32, current_tier: usize) {
        let tier = self.target_tier(significance, current_tier);
        let serial = self.take_serial();
        let Some(entry) = self.entries.get_mut(handle) else {
            return;
        };
        entry.serial = serial;
        entry.tier = tier;
        self.queues[tier].push_back(Scheduled { handle, serial });
    }

    /// Keeps the current tier unless the new tier's edge was crossed by at least
    /// the hysteresis margin.
    fn target_tier(&self, significance: f32, current: usize) -> usize {
        let last_tier = self.config.tiers.len().saturating_sub(1);

        let nominal = self.nominal_tier(significance);
        if nominal == current || current >= self.config.tiers.len() {
            return nominal.min(last_tier);
        }

        let hysteresis = self.config.tier_hysteresis.clamp(0.0, 0.5);
        if hysteresis == 0.0 {
            return nominal;
        }

        if nominal < current {
            let boundary = self.config.tiers[nominal].max_significance;
            if significance < boundary * (1.0 - hysteresis) {
                nominal
            } else {
                current
            }
        } else {
            let boundary = self.config.tiers[current].max_significance;
            if significance > boundary * (1.0 + hysteresis) {
                nominal
            } else {
                current
            }
        }
    }

    fn nominal_tier(&self, significance: f32) -> usize {
        self.config
            .tiers
            .iter()
            .position(|tier| significance <= tier.max_significance)
            .unwrap_or_else(|| self.config.tiers.len().saturating_sub(1))
    }

    fn take_serial(&mut self) -> u64 {
        let serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1);
        serial
    }
}

/// Entries to evaluate this tick for a tier. The extra entry removes remainder
/// bookkeeping and is capped by the current tier length.
fn tier_chunk(len: usize, period_frames: u32) -> usize {
    let period = usize::try_from(period_frames).unwrap_or(usize::MAX).max(1);
    (len / period + 1).min(len)
}

fn tier_len_field(tier: usize) -> &'static str {
    TIER_LEN_FIELDS
        .get(tier)
        .copied()
        .unwrap_or("tier_extra_len")
}

fn tier_eval_field(tier: usize) -> &'static str {
    TIER_EVAL_FIELDS
        .get(tier)
        .copied()
        .unwrap_or("tier_extra_eval")
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::*;
    use crate::residency_manager::{ResidencyConfig, TierConfig};

    #[test]
    fn from_world_uses_meter_cells() {
        let position = RoughPositionXZ::from_world(Vec3::new(1.9, 42.0, -0.1));
        assert_eq!(position, RoughPositionXZ::new(1, -1));
    }

    #[test]
    fn present_handle_despawns_past_threshold() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));

        manager.tick(RoughPositionXZ::new(10, 0));

        assert_eq!(manager.state(handle), Some(ResidencyState::Stored));
        assert_eq!(
            manager.take_requests(),
            vec![ResidencyRequest::Despawn(handle)]
        );
    }

    #[test]
    fn stored_handle_spawns_below_threshold() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_stored(RoughPositionXZ::new(0, 0));

        manager.tick(RoughPositionXZ::new(10, 0));
        assert_eq!(manager.state(handle), Some(ResidencyState::Stored));
        assert!(manager.take_requests().is_empty());

        manager.tick(RoughPositionXZ::new(0, 0));

        assert_eq!(manager.state(handle), Some(ResidencyState::Present));
        assert_eq!(
            manager.take_requests(),
            vec![ResidencyRequest::Spawn(handle)]
        );
    }

    #[test]
    fn requests_keep_chronological_order() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));

        manager.tick(RoughPositionXZ::new(10, 0));
        manager.tick(RoughPositionXZ::new(0, 0));

        assert_eq!(
            manager.take_requests(),
            vec![
                ResidencyRequest::Despawn(handle),
                ResidencyRequest::Spawn(handle),
            ]
        );
    }

    #[test]
    fn default_radius_is_one_meter() {
        let mut config = config();
        config.despawn_significance = 100.0;
        let mut manager = ResidencyManager::new(config);
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));

        manager.tick(RoughPositionXZ::new(10, 0));

        assert_eq!(manager.radius(handle), Some(1.0));
        assert_eq!(manager.significance(handle), Some(10.0));
        assert_eq!(manager.tier(handle), Some(3));
    }

    #[test]
    fn setting_radius_reevaluates_immediately() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));
        manager.tick(RoughPositionXZ::new(1, 0));
        assert_eq!(manager.state(handle), Some(ResidencyState::Present));
        assert_eq!(manager.significance(handle), Some(1.0));

        assert!(manager.set_radius(handle, 0.5));
        manager.tick(RoughPositionXZ::new(1, 0));

        assert_eq!(manager.significance(handle), Some(2.0));
        assert_eq!(manager.state(handle), Some(ResidencyState::Stored));
    }

    #[test]
    fn moving_the_cell_reevaluates_immediately() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));
        manager.tick(RoughPositionXZ::new(0, 0));
        assert_eq!(manager.state(handle), Some(ResidencyState::Present));

        assert!(manager.set_position(handle, RoughPositionXZ::new(10, 0)));
        manager.tick(RoughPositionXZ::new(0, 0));

        assert_eq!(manager.state(handle), Some(ResidencyState::Stored));
    }

    #[test]
    fn removed_handles_are_forgotten() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));

        assert!(manager.remove(handle));
        assert_eq!(manager.state(handle), None);
        assert!(!manager.remove(handle));

        manager.tick(RoughPositionXZ::new(100, 0));

        assert_eq!(manager.len(), 0);
        assert!(manager.take_requests().is_empty());
    }

    #[test]
    fn tier_hysteresis_prevents_flapping() {
        let mut config = config();
        config.despawn_significance = 10.0;
        config.tier_hysteresis = 0.1;
        config.tiers = vec![
            TierConfig {
                max_significance: 1.0,
                period_frames: 1,
            },
            TierConfig {
                max_significance: f32::INFINITY,
                period_frames: 64,
            },
        ];
        let mut manager = ResidencyManager::new(config);
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));
        manager.tick(RoughPositionXZ::new(1, 0));
        assert_eq!(manager.tier(handle), Some(0));

        manager.set_radius(handle, 0.95);
        manager.tick(RoughPositionXZ::new(1, 0));
        assert_eq!(manager.tier(handle), Some(0));

        manager.set_radius(handle, 0.8);
        manager.tick(RoughPositionXZ::new(1, 0));
        assert_eq!(manager.tier(handle), Some(1));

        manager.set_radius(handle, 0.95);
        manager.tick(RoughPositionXZ::new(1, 0));
        assert_eq!(manager.tier(handle), Some(1));
    }

    #[test]
    fn significance_maps_to_tiers() {
        let mut config = config();
        config.despawn_significance = 100.0;
        let mut manager = ResidencyManager::new(config);
        let handles = [0, 1, 2, 3, 10].map(|x| manager.add_present(RoughPositionXZ::new(x, 0)));

        manager.tick(RoughPositionXZ::new(0, 0));

        let tiers = handles.map(|handle| manager.tier(handle));
        assert_eq!(tiers, [Some(0), Some(0), Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn tier_chunk_covers_the_remainder_and_caps_at_len() {
        assert_eq!(tier_chunk(0, 16), 0);
        assert_eq!(tier_chunk(1, 64), 1);
        assert_eq!(tier_chunk(16, 16), 2);
        assert_eq!(tier_chunk(32, 16), 3);
        assert_eq!(tier_chunk(1000, 16), 63);
        assert_eq!(tier_chunk(5, 1), 5);
    }

    #[test]
    fn period_one_evaluates_the_whole_tier() {
        let mut manager = ResidencyManager::new(config());
        for _ in 0..5 {
            manager.add_present(RoughPositionXZ::new(0, 0));
        }
        manager.tick(RoughPositionXZ::new(0, 0));
        assert!(manager.take_requests().is_empty());

        manager.tick(RoughPositionXZ::new(100, 0));

        assert_eq!(manager.take_requests().len(), 5);
    }

    #[test]
    fn clear_drops_handles_and_requests() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));
        manager.tick(RoughPositionXZ::new(10, 0));

        manager.clear();

        assert!(manager.is_empty());
        assert_eq!(manager.state(handle), None);
        assert!(manager.take_requests().is_empty());
    }

    fn config() -> ResidencyConfig {
        ResidencyConfig {
            despawn_significance: 1.2,
            spawn_significance: 1.0,
            tier_hysteresis: 0.0,
            tiers: vec![
                TierConfig {
                    max_significance: 1.0,
                    period_frames: 1,
                },
                TierConfig {
                    max_significance: 2.0,
                    period_frames: 4,
                },
                TierConfig {
                    max_significance: 4.0,
                    period_frames: 16,
                },
                TierConfig {
                    max_significance: f32::INFINITY,
                    period_frames: 64,
                },
            ],
        }
    }
}
