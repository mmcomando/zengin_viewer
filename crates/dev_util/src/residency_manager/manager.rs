use std::collections::VecDeque;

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
    requests: VecDeque<ResidencyRequest>,
    config: ResidencyConfig,
    thresholds: Thresholds,
    next_serial: u64,
    viewpoint: RoughPositionXZ,
    previous_viewpoint: Option<RoughPositionXZ>,
}

/// Outcome of registering an object whose entity has not been created yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResidencyRegistration {
    pub handle: ResidencyHandle,
    pub state: ResidencyState,
}

struct Entry {
    state: ResidencyState,
    position: RoughPositionXZ,
    radius: f32,
    boost: f32,
    inv_effective_radius_squared: f32,
    significance_squared: Option<f32>,
    tier: usize,
    serial: u64,
    pending_immediate: bool,
}

impl Entry {
    fn significance_squared_at(&self, viewpoint: RoughPositionXZ) -> f32 {
        (self.position.distance_squared(viewpoint) as f32) * self.inv_effective_radius_squared
    }

    fn refresh_effective_radius(&mut self) {
        let effective_radius = self.radius * self.boost;
        self.inv_effective_radius_squared = 1.0 / (effective_radius * effective_radius);
    }
}

#[derive(Clone, Copy)]
struct Scheduled {
    handle: ResidencyHandle,
    serial: u64,
}

struct Thresholds {
    despawn_squared: f32,
    spawn_squared: f32,
    tier_max_squared: Vec<f32>,
    tier_low_squared: Vec<f32>,
    tier_high_squared: Vec<f32>,
    hysteresis: f32,
}

impl Thresholds {
    fn new(config: &ResidencyConfig) -> Self {
        let hysteresis = config.tier_hysteresis.clamp(0.0, 0.5);
        let square = |value: f32| value * value;
        Self {
            despawn_squared: square(config.despawn_significance),
            spawn_squared: square(config.spawn_significance),
            tier_max_squared: config
                .tiers
                .iter()
                .map(|tier| square(tier.max_significance))
                .collect(),
            tier_low_squared: config
                .tiers
                .iter()
                .map(|tier| square(tier.max_significance * (1.0 - hysteresis)))
                .collect(),
            tier_high_squared: config
                .tiers
                .iter()
                .map(|tier| square(tier.max_significance * (1.0 + hysteresis)))
                .collect(),
            hysteresis,
        }
    }

    fn nominal_tier(&self, significance_squared: f32) -> usize {
        self.tier_max_squared
            .iter()
            .position(|max| significance_squared <= *max)
            .unwrap_or_else(|| self.tier_max_squared.len().saturating_sub(1))
    }

    fn target_tier(&self, significance_squared: f32, current: usize) -> usize {
        let last_tier = self.tier_max_squared.len().saturating_sub(1);
        let nominal = self.nominal_tier(significance_squared);
        if nominal == current || current >= self.tier_max_squared.len() {
            return nominal.min(last_tier);
        }
        if self.hysteresis == 0.0 {
            return nominal;
        }
        if nominal < current {
            if significance_squared < self.tier_low_squared[nominal] {
                nominal
            } else {
                current
            }
        } else if significance_squared > self.tier_high_squared[current] {
            nominal
        } else {
            current
        }
    }
}

/// Bounding radius in meters used until the caller sets another one.
pub(crate) const DEFAULT_RADIUS: f32 = 2.0;
/// Boost that leaves the bounding radius unchanged.
pub(crate) const DEFAULT_BOOST: f32 = 1.0;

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
            config.tiers.iter().all(|tier| tier.max_significance >= 0.0),
            "residency tier thresholds must be non-negative"
        );
        debug_assert!(
            config.despawn_significance >= config.spawn_significance,
            "residency despawn threshold must not be below the spawn threshold"
        );

        let queues = config.tiers.iter().map(|_| VecDeque::new()).collect();
        let thresholds = Thresholds::new(&config);
        Self {
            entries: SlotMap::with_key(),
            queues,
            immediate: Vec::new(),
            requests: VecDeque::new(),
            config,
            thresholds,
            next_serial: 0,
            viewpoint: RoughPositionXZ::default(),
            previous_viewpoint: None,
        }
    }

    /// Registers a handle whose entity already exists. The radius starts at
    /// the default; call [`set_radius`](Self::set_radius) before the first tick
    /// when the object has different bounds.
    pub fn add_present(&mut self, position: RoughPositionXZ) -> ResidencyHandle {
        self.insert(ResidencyState::Present, position)
    }

    /// Registers a handle whose entity is not spawned yet. The radius starts at
    /// the default; call [`set_radius`](Self::set_radius) before the first tick
    /// when the object has different bounds.
    pub fn add_stored(&mut self, position: RoughPositionXZ) -> ResidencyHandle {
        self.insert(ResidencyState::Stored, position)
    }

    /// Registers an object whose entity has not been created yet, choosing
    /// [`ResidencyState::Present`] when its significance at `viewpoint` is within
    /// the despawn threshold and [`ResidencyState::Stored`] otherwise.
    ///
    /// `None` viewpoint registers as present without a significance estimate.
    /// Returns `None` when `radius` or `boost` is not positive and finite.
    pub fn register(
        &mut self,
        position: RoughPositionXZ,
        radius: f32,
        boost: f32,
        viewpoint: Option<RoughPositionXZ>,
    ) -> Option<ResidencyRegistration> {
        if !(radius.is_finite() && radius > 0.0) {
            debug_assert!(
                false,
                "residency radius must be positive and finite, got {radius}"
            );
            return None;
        }
        if !(boost.is_finite() && boost > 0.0) {
            debug_assert!(
                false,
                "residency boost must be positive and finite, got {boost}"
            );
            return None;
        }
        let effective_radius = radius * boost;
        let inv_effective_radius_squared = 1.0 / (effective_radius * effective_radius);
        let (state, significance_squared) = match viewpoint {
            Some(viewpoint) => {
                let significance_squared =
                    (position.distance_squared(viewpoint) as f32) * inv_effective_radius_squared;
                let state = if significance_squared > self.thresholds.despawn_squared {
                    ResidencyState::Stored
                } else {
                    ResidencyState::Present
                };
                (state, Some(significance_squared))
            }
            None => (ResidencyState::Present, None),
        };
        let tier = significance_squared
            .map_or(0, |significance| self.thresholds.nominal_tier(significance));
        let serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1);
        let handle = self.entries.insert(Entry {
            state,
            position,
            radius,
            boost,
            inv_effective_radius_squared,
            significance_squared,
            tier,
            serial,
            pending_immediate: false,
        });
        self.queues[tier].push_back(Scheduled { handle, serial });
        Some(ResidencyRegistration { handle, state })
    }

    /// Removes the handle and all of its scheduling state.
    pub fn remove(&mut self, handle: ResidencyHandle) -> bool {
        self.entries.remove(handle).is_some()
    }

    /// Reverts the handle to [`ResidencyState::Present`] without queuing a
    /// request.
    ///
    /// The caller uses this when a despawn had nothing to remove because the
    /// entity was still being spawned: the in-flight spawn stays valid and the
    /// next evaluation decides again.
    pub fn restore_present(&mut self, handle: ResidencyHandle) -> bool {
        let Some(entry) = self.entries.get_mut(handle) else {
            return false;
        };
        entry.state = ResidencyState::Present;
        true
    }

    /// Updates the rough position and evaluates the handle on the next tick.
    pub fn set_position(&mut self, handle: ResidencyHandle, position: RoughPositionXZ) -> bool {
        let mut schedule = false;
        {
            let Some(entry) = self.entries.get_mut(handle) else {
                return false;
            };
            if entry.position == position {
                return true;
            }
            entry.position = position;
            if !entry.pending_immediate {
                entry.pending_immediate = true;
                schedule = true;
            }
        }
        if schedule {
            self.immediate.push(handle);
        }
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
        let mut schedule = false;
        {
            let Some(entry) = self.entries.get_mut(handle) else {
                return false;
            };
            if entry.radius == radius {
                return true;
            }
            entry.radius = radius;
            entry.refresh_effective_radius();
            if !entry.pending_immediate {
                entry.pending_immediate = true;
                schedule = true;
            }
        }
        if schedule {
            self.immediate.push(handle);
        }
        true
    }

    /// Scales the radius used by significance. Values below one make the handle
    /// more significant and therefore despawn earlier.
    ///
    /// Returns `false` when the handle is missing or `boost` is not positive and
    /// finite.
    pub fn set_boost(&mut self, handle: ResidencyHandle, boost: f32) -> bool {
        if !(boost.is_finite() && boost > 0.0) {
            debug_assert!(
                false,
                "residency boost must be positive and finite, got {boost}"
            );
            return false;
        }
        let mut schedule = false;
        {
            let Some(entry) = self.entries.get_mut(handle) else {
                return false;
            };
            if entry.boost == boost {
                return true;
            }
            entry.boost = boost;
            entry.refresh_effective_radius();
            if !entry.pending_immediate {
                entry.pending_immediate = true;
                schedule = true;
            }
        }
        if schedule {
            self.immediate.push(handle);
        }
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
        self.requests.clear();
        self.next_serial = 0;
        self.viewpoint = RoughPositionXZ::default();
        self.previous_viewpoint = None;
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

    /// `None` when the handle is missing. The value is positive and finite.
    pub fn boost(&self, handle: ResidencyHandle) -> Option<f32> {
        self.entries.get(handle).map(|entry| entry.boost)
    }

    /// Significance from the last evaluation, `None` until the handle has been
    /// evaluated.
    pub fn significance_squared(&self, handle: ResidencyHandle) -> Option<f32> {
        self.entries
            .get(handle)
            .and_then(|entry| entry.significance_squared)
    }

    /// Significance from the last evaluation, `None` until the handle has been
    /// evaluated.
    pub fn significance(&self, handle: ResidencyHandle) -> Option<f32> {
        self.significance_squared(handle).map(f32::sqrt)
    }

    /// Squared distance in meters from the current viewpoint to the stored rough
    /// position.
    pub fn distance_squared(&self, handle: ResidencyHandle) -> Option<i64> {
        self.entries
            .get(handle)
            .map(|entry| entry.position.distance_squared(self.viewpoint))
    }

    /// Distance in meters from the current viewpoint to the stored rough
    /// position.
    pub fn distance(&self, handle: ResidencyHandle) -> Option<f32> {
        self.distance_squared(handle)
            .map(|distance| (distance as f64).sqrt() as f32)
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
        let moved_cells = self
            .previous_viewpoint
            .map_or(0.0, |previous| previous.distance(viewpoint));
        self.previous_viewpoint = Some(viewpoint);
        self.viewpoint = viewpoint;

        let immediate = std::mem::take(&mut self.immediate);
        perf.record_count("immediate", immediate.len());
        for handle in immediate {
            self.evaluate(handle, None);
        }

        let extra_budget = catch_up_budget(moved_cells);
        let total_queued = if extra_budget > 0 {
            perf.record_count("catch_up_budget", extra_budget);
            self.queues.iter().map(VecDeque::len).sum::<usize>()
        } else {
            0
        };
        for tier in 0..self.queues.len() {
            let len = self.queues[tier].len();
            perf.record_count(tier_len_field(tier), len);
            let extra = extra_budget
                .saturating_mul(len)
                .checked_div(total_queued)
                .unwrap_or(0);
            let chunk = tier_chunk(len, self.config.tiers[tier].period_frames)
                .saturating_add(extra)
                .min(len);
            let mut evaluated = 0;
            for _ in 0..chunk {
                let Some(scheduled) = self.queues[tier].pop_front() else {
                    break;
                };
                if self.evaluate(scheduled.handle, Some(scheduled.serial)) {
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
            boost: DEFAULT_BOOST,
            inv_effective_radius_squared: 1.0 / (DEFAULT_RADIUS * DEFAULT_RADIUS),
            significance_squared: None,
            tier: 0,
            serial: 0,
            pending_immediate: true,
        });
        self.immediate.push(handle);
        handle
    }

    fn evaluate(&mut self, handle: ResidencyHandle, expected_serial: Option<u64>) -> bool {
        let viewpoint = self.viewpoint;
        let thresholds = &self.thresholds;
        let Some(entry) = self.entries.get_mut(handle) else {
            return false;
        };
        if expected_serial.is_some_and(|serial| entry.serial != serial) {
            return false;
        }

        entry.pending_immediate = false;
        let significance_squared = entry.significance_squared_at(viewpoint);
        entry.significance_squared = Some(significance_squared);
        let state = entry.state;
        let current_tier = entry.tier;
        let target_tier = thresholds.target_tier(significance_squared, current_tier);
        let requested_state = match state {
            ResidencyState::Present if significance_squared > thresholds.despawn_squared => {
                Some(ResidencyState::Stored)
            }
            ResidencyState::Stored if significance_squared < thresholds.spawn_squared => {
                Some(ResidencyState::Present)
            }
            _ => None,
        };

        let serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1);
        entry.serial = serial;
        entry.tier = target_tier;
        self.queues[target_tier].push_back(Scheduled { handle, serial });

        if let Some(state) = requested_state {
            entry.state = state;
            self.requests.push_back(match state {
                ResidencyState::Stored => ResidencyRequest::Despawn(handle),
                ResidencyState::Present => ResidencyRequest::Spawn(handle),
            });
        }
        true
    }
}

/// Viewpoint movement in meter cells per tick above which catch-up evaluation
/// starts; normal walking stays at zero for the extra budget.
const CATCH_UP_MIN_MOVE_CELLS: f32 = 2.0;
/// Extra queue entries evaluated per moved meter cell.
const CATCH_UP_EVALS_PER_CELL: usize = 20;
/// Upper bound on extra evaluations in one tick.
const CATCH_UP_MAX_EVALS: usize = 1024;

fn catch_up_budget(moved_cells: f32) -> usize {
    if !moved_cells.is_finite() || moved_cells <= CATCH_UP_MIN_MOVE_CELLS {
        return 0;
    }
    let scaled = moved_cells * CATCH_UP_EVALS_PER_CELL as f32;
    if !scaled.is_finite() {
        return CATCH_UP_MAX_EVALS;
    }
    (scaled as usize).min(CATCH_UP_MAX_EVALS)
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
    fn default_radius_is_two_meters() {
        let mut config = config();
        config.despawn_significance = 100.0;
        let mut manager = ResidencyManager::new(config);
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));

        manager.tick(RoughPositionXZ::new(10, 0));

        assert_eq!(manager.radius(handle), Some(2.0));
        assert_eq!(manager.boost(handle), Some(1.0));
        assert_eq!(manager.significance(handle), Some(5.0));
        assert_eq!(manager.tier(handle), Some(3));
    }

    #[test]
    fn register_near_object_is_present_without_a_request() {
        let mut manager = ResidencyManager::new(config());
        let registration = manager
            .register(
                RoughPositionXZ::new(0, 0),
                1.0,
                1.0,
                Some(RoughPositionXZ::new(1, 0)),
            )
            .expect("valid registration");

        assert_eq!(registration.state, ResidencyState::Present);
        assert_eq!(manager.radius(registration.handle), Some(1.0));
        assert_eq!(manager.boost(registration.handle), Some(1.0));
        assert_eq!(manager.significance(registration.handle), Some(1.0));
        assert!(manager.take_requests().is_empty());
    }

    #[test]
    fn register_far_object_is_stored_without_a_request() {
        let mut manager = ResidencyManager::new(config());
        let registration = manager
            .register(
                RoughPositionXZ::new(0, 0),
                1.0,
                1.0,
                Some(RoughPositionXZ::new(10, 0)),
            )
            .expect("valid registration");

        assert_eq!(registration.state, ResidencyState::Stored);
        manager.tick(RoughPositionXZ::new(10, 0));
        assert_eq!(
            manager.state(registration.handle),
            Some(ResidencyState::Stored)
        );
        assert!(manager.take_requests().is_empty());
    }

    #[test]
    fn register_size_keeps_large_object_present() {
        let mut manager = ResidencyManager::new(config());
        let registration = manager
            .register(
                RoughPositionXZ::new(0, 0),
                10.0,
                1.0,
                Some(RoughPositionXZ::new(10, 0)),
            )
            .expect("valid registration");

        assert_eq!(registration.state, ResidencyState::Present);
        assert_eq!(manager.significance(registration.handle), Some(1.0));
    }

    #[test]
    fn register_boost_scales_significance() {
        let mut manager = ResidencyManager::new(config());
        let registration = manager
            .register(
                RoughPositionXZ::new(0, 0),
                1.0,
                0.5,
                Some(RoughPositionXZ::new(10, 0)),
            )
            .expect("valid registration");

        assert_eq!(registration.state, ResidencyState::Stored);
        assert_eq!(
            manager.significance_squared(registration.handle),
            Some(400.0)
        );
    }

    #[test]
    fn register_without_viewpoint_defers_significance() {
        let mut manager = ResidencyManager::new(config());
        let registration = manager
            .register(RoughPositionXZ::new(0, 0), 1.0, 1.0, None)
            .expect("valid registration");

        assert_eq!(registration.state, ResidencyState::Present);
        assert_eq!(manager.significance(registration.handle), None);

        manager.tick(RoughPositionXZ::new(10, 0));
        assert_eq!(
            manager.state(registration.handle),
            Some(ResidencyState::Stored)
        );
        assert_eq!(
            manager.take_requests(),
            vec![ResidencyRequest::Despawn(registration.handle)]
        );
    }

    #[test]
    fn significance_is_cached_squared() {
        let mut config = config();
        config.despawn_significance = 100.0;
        let mut manager = ResidencyManager::new(config);
        let handle = manager.add_present(RoughPositionXZ::new(3, 4));
        assert!(manager.set_radius(handle, 1.0));

        manager.tick(RoughPositionXZ::new(0, 0));

        assert_eq!(manager.distance_squared(handle), Some(25));
        assert_eq!(manager.significance_squared(handle), Some(25.0));
        assert_eq!(manager.significance(handle), Some(5.0));
        assert_eq!(manager.distance(handle), Some(5.0));

        assert!(manager.set_radius(handle, 2.0));
        manager.tick(RoughPositionXZ::new(0, 0));
        assert_eq!(manager.significance_squared(handle), Some(6.25));
    }

    #[test]
    fn boost_below_one_despawns_earlier() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(1, 0));
        assert!(manager.set_radius(handle, 1.0));
        manager.tick(RoughPositionXZ::new(0, 0));
        assert_eq!(manager.state(handle), Some(ResidencyState::Present));

        assert!(manager.set_boost(handle, 0.5));
        manager.tick(RoughPositionXZ::new(0, 0));

        assert_eq!(manager.significance_squared(handle), Some(4.0));
        assert_eq!(manager.significance(handle), Some(2.0));
        assert_eq!(manager.state(handle), Some(ResidencyState::Stored));
        assert_eq!(
            manager.take_requests(),
            vec![ResidencyRequest::Despawn(handle)]
        );
    }

    #[test]
    fn repeated_immediate_schedules_are_deduplicated() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));

        assert!(manager.set_radius(handle, 2.0));
        assert!(manager.set_radius(handle, 3.0));

        assert_eq!(manager.immediate.len(), 1);
    }

    #[test]
    fn setting_radius_reevaluates_immediately() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));
        assert!(manager.set_radius(handle, 1.0));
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
    fn restore_present_reverts_a_despawn_decision() {
        let mut manager = ResidencyManager::new(config());
        let handle = manager.add_present(RoughPositionXZ::new(0, 0));
        manager.tick(RoughPositionXZ::new(10, 0));
        assert_eq!(
            manager.take_requests(),
            vec![ResidencyRequest::Despawn(handle)]
        );
        assert_eq!(manager.state(handle), Some(ResidencyState::Stored));

        assert!(manager.restore_present(handle));

        assert_eq!(manager.state(handle), Some(ResidencyState::Present));
    }

    #[test]
    fn restore_present_ignores_missing_handles() {
        let mut manager = ResidencyManager::new(config());
        assert!(!manager.restore_present(ResidencyHandle::default()));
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
        for &handle in &handles {
            assert!(manager.set_radius(handle, 1.0));
        }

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

    #[test]
    fn fast_viewpoint_move_evaluates_extra_queued_entries() {
        let mut manager = ResidencyManager::new(catch_up_config());
        let target = queue_stored_handles(&mut manager, RoughPositionXZ::new(1000, 0));

        manager.tick(RoughPositionXZ::new(1000, 0));

        assert_eq!(manager.state(target), Some(ResidencyState::Present));
        assert!(
            manager
                .take_requests()
                .contains(&ResidencyRequest::Spawn(target))
        );
    }

    #[test]
    fn normal_viewpoint_move_keeps_extra_budget_off() {
        let mut manager = ResidencyManager::new(catch_up_config());
        let target = queue_stored_handles(&mut manager, RoughPositionXZ::new(19, 0));

        manager.tick(RoughPositionXZ::new(2, 0));

        assert_eq!(manager.state(target), Some(ResidencyState::Stored));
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

    fn catch_up_config() -> ResidencyConfig {
        ResidencyConfig {
            despawn_significance: 10.0,
            spawn_significance: 9.0,
            tier_hysteresis: 0.0,
            tiers: vec![TierConfig {
                max_significance: f32::INFINITY,
                period_frames: 256,
            }],
        }
    }

    fn queue_stored_handles(
        manager: &mut ResidencyManager,
        target_position: RoughPositionXZ,
    ) -> ResidencyHandle {
        for index in 0..200 {
            manager.add_stored(RoughPositionXZ::new(2000 + index, 0));
        }
        let target = manager.add_stored(target_position);
        manager.tick(RoughPositionXZ::new(0, 0));
        assert!(manager.take_requests().is_empty());
        target
    }
}
