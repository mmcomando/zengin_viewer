//! World movers (`zCMover`): visual vobs that travel along their keyframes when
//! a trigger event names them. A button (`oCMobInter.triggerTarget`) opens the
//! gate by emitting [`VobTrigger`] addressed to the mover's vob name.
//!
//! Mover state lives in [`MoverManager`], keyed by vob id, so triggers still
//! reach movers whose entity is currently despawned by residency. Entities carry
//! [`MoverInstance`] with their placement origin and compose their transform
//! from the manager's relative pose. Movement advances only while an entity is
//! present.

use std::collections::{BTreeMap, HashSet};

use bevy::log::{debug, info};
use bevy::prelude::*;
use dev_util::{ResidencyHandle, ResidencyManager, ResidencySet, RoughPositionXZ, perf_debug};
use zen_kit_rs::misc::MoverBehavior;

use crate::AppState;
use crate::areas::{EnableChange, VobEnable, VobTrigger};
use crate::save::format::SavedMoverState;
use crate::world_spawn::{SpawnMover, VobPrototype, VobPrototypes};

pub struct MoversPlugin;

impl Plugin for MoversPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingWorldStartTriggers>();
        app.init_resource::<MoverManager>();
        app.add_systems(
            Update,
            (
                apply_vob_triggers,
                on_vob_enable,
                advance_movers,
                sync_mover_residency_positions,
            )
                .chain()
                .before(ResidencySet::Tick),
        );
        app.add_systems(OnEnter(AppState::InGame), fire_world_start_triggers);
    }
}

/// Targets of the world's `zCTriggerWorldStart` vobs. They are fired when the
/// world enters [`AppState::InGame`], after the world's movers are registered in
/// [`MoverManager`].
#[derive(Resource, Default, Debug)]
pub struct PendingWorldStartTriggers(pub Vec<String>);

/// Placement and identity of a mover entity. `origin` is the world pose the
/// mover was placed at; the manager's relative pose is anchored to it.
#[derive(Component, Debug, Clone, Copy, Reflect)]
pub struct MoverInstance {
    pub vob_id: u32,
    pub origin: Transform,
}

/// `zCMover` logical state shared by every entity carrying its vob id.
#[derive(Resource, Default, Debug)]
pub struct MoverManager {
    movers: BTreeMap<u32, MoverState>,
    /// Entries come from the loaded world prototypes; scenario-only prototype
    /// spawns use their requested placement origin instead.
    world_loaded: bool,
}

/// `zCMover` moving between its keyframes.
#[derive(Debug, Clone)]
struct MoverState {
    name: String,
    origin: Transform,
    /// Keyframe poses relative to keyframe 0, so index 0 is the identity.
    keyframes: Vec<Transform>,
    /// Keyframe the mover last reached.
    current: usize,
    /// Keyframe it is travelling toward.
    target: usize,
    /// Progress of the current segment in `0..=1`.
    progress: f32,
    /// Movement speed in meters per second.
    speed: f32,
    /// Rotation speed in turns per second for rotation-only keyframes.
    rotation_speed: f32,
    /// `zTrigger.startEnabled`.
    enabled: bool,
    mode: MoverMode,
    /// `LOOP` mover cycling its keyframes until the world ends.
    looping: bool,
    residency: Option<ResidencyHandle>,
}

/// Mover behaviours the runtime acts on. The remaining behaviours keep the
/// pre-existing toggle reaction.
#[derive(Debug, Clone, Copy)]
enum MoverMode {
    Toggle,
    Loop,
}

impl MoverState {
    /// `keyframes` are absolute world poses with keyframe 0 first, `speed` is in
    /// meters per second.
    fn new(
        name: String,
        keyframes: Vec<Transform>,
        origin: Transform,
        speed: f32,
        enabled: bool,
        behavior: MoverBehavior,
    ) -> Self {
        let base = keyframes.first().copied().unwrap_or(origin);
        let inverse_base = base.compute_affine().inverse();
        let keyframes = keyframes
            .iter()
            .map(|keyframe| {
                Transform::from_matrix(Mat4::from(inverse_base * keyframe.compute_affine()))
            })
            .collect();
        let mode = if behavior == MoverBehavior::LOOP {
            MoverMode::Loop
        } else {
            MoverMode::Toggle
        };
        // Archive speed is game units per millisecond; measured rotation-only
        // movers need the engine's heuristic to turn it into turns per second.
        let archive_speed = speed / 10.0;
        let rotation_speed = if name.starts_with("NW_HARBOUR_BOAT_") {
            7.0 * archive_speed
        } else if archive_speed < 0.006 {
            300.0 * archive_speed
        } else {
            archive_speed
        };
        Self {
            name,
            origin,
            keyframes,
            current: 0,
            target: 0,
            progress: 0.0,
            speed,
            rotation_speed,
            enabled,
            mode,
            looping: false,
            residency: None,
        }
    }

    fn from_spawn(spawn: &SpawnMover, origin: Transform) -> Self {
        Self::new(
            spawn.name.clone(),
            spawn.keyframes.clone(),
            origin,
            spawn.speed,
            spawn.start_enabled,
            spawn.behavior,
        )
    }

    fn apply_saved(&mut self, saved: &SavedMoverState) {
        self.enabled = saved.enabled;
        self.looping = saved.looping;
        self.progress = saved.progress.clamp(0.0, 1.0);
        let len = self.keyframes.len();
        if len == 0 {
            self.current = 0;
            self.target = 0;
            return;
        }
        let current = saved.current as usize;
        let target = saved.target as usize;
        self.current = if current < len { current } else { 0 };
        self.target = if target < len { target } else { self.current };
    }

    fn trigger(&mut self) {
        if !self.enabled || self.keyframes.len() < 2 {
            return;
        }
        match self.mode {
            MoverMode::Loop => {
                // A second trigger does not restart the loop; it is already
                // cycling.
                if !self.looping {
                    self.looping = true;
                    self.current = 0;
                    self.target = 1;
                    self.progress = 0.0;
                }
            }
            MoverMode::Toggle => self.toggle(),
        }
    }

    /// Toggles a two-state mover the way `zCMover` `TOGGLE` behaviour does:
    /// keyframe 0 is one end of the path, the last keyframe the other.
    fn toggle(&mut self) {
        if !self.enabled || self.keyframes.len() < 2 {
            return;
        }
        let last = self.keyframes.len() - 1;
        let heading = if self.current == self.target {
            self.current
        } else {
            self.target
        };
        self.target = if heading == 0 { last } else { 0 };
        self.progress = 0.0;
    }

    fn advance(&mut self, delta_secs: f32) {
        if self.current == self.target {
            return;
        }
        let from = self.keyframes[self.current];
        let to = self.keyframes[self.target];
        let duration = self.segment_duration(&from, &to);
        if duration <= 0.0 {
            self.finish_segment();
            return;
        }
        self.progress = (self.progress + delta_secs / duration).min(1.0);
        if self.progress < 1.0 {
            return;
        }
        self.finish_segment();
        if self.looping {
            debug!(mover = %self.name, keyframe = self.current, "mover looped");
        } else {
            info!(mover = %self.name, keyframe = self.current, "mover reached keyframe");
        }
    }

    /// Places the mover on [`Self::target`] and queues the next segment: the
    /// following keyframe while looping, otherwise nothing.
    fn finish_segment(&mut self) {
        self.current = self.target;
        self.progress = 0.0;
        if self.looping && !self.keyframes.is_empty() {
            self.target = (self.current + 1) % self.keyframes.len();
        }
    }

    fn segment_duration(&self, from: &Transform, to: &Transform) -> f32 {
        let distance = from.translation.distance(to.translation);
        if distance > 1e-4 && self.speed > 0.0 {
            return distance / self.speed;
        }
        // Rotation-only movers are rare; their duration comes from the archive
        // speed scaling rather than the translation speed.
        let angle = from.rotation.angle_between(to.rotation);
        if angle > 1e-4 && self.rotation_speed > 0.0 {
            return (angle / std::f32::consts::TAU) / self.rotation_speed;
        }
        0.0
    }

    fn relative_pose(&self) -> Transform {
        if self.current == self.target || self.keyframes.is_empty() {
            return self
                .keyframes
                .get(self.current)
                .copied()
                .unwrap_or(Transform::IDENTITY);
        }
        let from = self.keyframes[self.current];
        let to = self.keyframes[self.target];
        Transform::from_translation(from.translation.lerp(to.translation, self.progress))
            .with_rotation(from.rotation.slerp(to.rotation, self.progress))
    }

    fn world_pose(&self, origin: Transform) -> Transform {
        origin.mul_transform(self.relative_pose())
    }
}

impl MoverManager {
    /// Replaces every entry with the mover prototypes of the loaded world and
    /// applies restored state by vob id.
    pub(crate) fn load_world(&mut self, prototypes: &VobPrototypes, saved: &[SavedMoverState]) {
        self.clear();
        self.world_loaded = true;
        for prototype in prototypes.values() {
            let VobPrototype::Mover(spawn) = prototype else {
                continue;
            };
            let mut state = MoverState::from_spawn(spawn, spawn.tr);
            if let Some(saved) = saved.iter().find(|saved| saved.vob_id == spawn.vob_id) {
                state.apply_saved(saved);
            }
            self.movers.insert(spawn.vob_id, state);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.movers.clear();
        self.world_loaded = false;
    }

    /// Placement origin of a spawned mover entity. World movers use the
    /// origin registered by [`Self::load_world`] so saved poses and respawns
    /// stay anchored to the prototype path; prototype-only scenario spawns use
    /// the requested placement.
    pub(crate) fn spawn_origin(&mut self, spawn: &SpawnMover, requested: Transform) -> Transform {
        let entry = self
            .movers
            .entry(spawn.vob_id)
            .or_insert_with(|| MoverState::from_spawn(spawn, requested));
        if self.world_loaded {
            entry.origin
        } else {
            requested
        }
    }

    pub(crate) fn attach_residency(&mut self, vob_id: u32, handle: ResidencyHandle) {
        if let Some(state) = self.movers.get_mut(&vob_id) {
            state.residency = Some(handle);
        }
    }

    pub(crate) fn detach_residency(&mut self, handle: ResidencyHandle) {
        for state in self.movers.values_mut() {
            if state.residency == Some(handle) {
                state.residency = None;
            }
        }
    }

    pub(crate) fn pose_for(&self, vob_id: u32, origin: Transform) -> Transform {
        self.movers
            .get(&vob_id)
            .map_or(origin, |state| state.world_pose(origin))
    }

    pub(crate) fn saved_states(&self) -> Vec<SavedMoverState> {
        self.movers
            .iter()
            .map(|(vob_id, state)| SavedMoverState {
                vob_id: *vob_id,
                enabled: state.enabled,
                current: u32::try_from(state.current).unwrap_or(u32::MAX),
                target: u32::try_from(state.target).unwrap_or(u32::MAX),
                progress: state.progress,
                looping: state.looping,
            })
            .collect()
    }

    fn trigger_by_name(&mut self, target: &str) {
        for state in self.movers.values_mut() {
            if state.name.eq_ignore_ascii_case(target) {
                state.trigger();
            }
        }
    }

    fn set_enabled_by_name(&mut self, target: &str, change: EnableChange) {
        for state in self.movers.values_mut() {
            if state.name.eq_ignore_ascii_case(target) {
                change.apply(&mut state.enabled);
            }
        }
    }
}

fn apply_vob_triggers(mut triggers: MessageReader<VobTrigger>, mut manager: ResMut<MoverManager>) {
    let _perf = perf_debug!();
    for event in triggers.read() {
        manager.trigger_by_name(&event.target);
    }
}

fn on_vob_enable(mut events: MessageReader<VobEnable>, mut manager: ResMut<MoverManager>) {
    let _perf = perf_debug!();
    for event in events.read() {
        manager.set_enabled_by_name(&event.target, event.change);
    }
}

/// `zCTriggerWorldStart` events are delivered once the world is in game, when
/// the movers they start are registered in the manager.
fn fire_world_start_triggers(
    mut pending: ResMut<PendingWorldStartTriggers>,
    mut triggers: MessageWriter<VobTrigger>,
) {
    let _perf = perf_debug!();
    for target in pending.0.drain(..) {
        triggers.write(VobTrigger {
            target,
            emitter: String::new(),
        });
    }
}

fn advance_movers(
    time: Res<Time>,
    mut manager: ResMut<MoverManager>,
    mut entities: Query<(&MoverInstance, &mut Transform)>,
) {
    let _perf = perf_debug!();
    let delta_secs = time.delta_secs();
    let present: HashSet<u32> = entities
        .iter()
        .map(|(instance, _)| instance.vob_id)
        .collect();
    for vob_id in &present {
        if let Some(state) = manager.movers.get_mut(vob_id) {
            state.advance(delta_secs);
        }
    }
    for (instance, mut transform) in &mut entities {
        if let Some(state) = manager.movers.get(&instance.vob_id) {
            *transform = state.world_pose(instance.origin);
        }
    }
}

fn sync_mover_residency_positions(
    manager: Res<MoverManager>,
    mut residency: ResMut<ResidencyManager>,
) {
    let _perf = perf_debug!();
    for state in manager.movers.values() {
        let Some(handle) = state.residency else {
            continue;
        };
        let pose = state.world_pose(state.origin);
        residency.set_position(handle, RoughPositionXZ::from_world(pose.translation));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mover(behavior: MoverBehavior) -> MoverState {
        let keyframes = [0.0, 1.0, 2.0]
            .into_iter()
            .map(|x| Transform::from_xyz(x, 0.0, 0.0))
            .collect();
        MoverState::new(
            "test".to_string(),
            keyframes,
            Transform::IDENTITY,
            10.0,
            true,
            behavior,
        )
    }

    #[test]
    fn loop_trigger_starts_at_the_first_segment() {
        let mut mover = mover(MoverBehavior::LOOP);
        mover.trigger();
        assert!(mover.looping);
        assert_eq!((mover.current, mover.target), (0, 1));
    }

    #[test]
    fn loop_wraps_from_the_last_keyframe_to_the_first() {
        let mut mover = mover(MoverBehavior::LOOP);
        mover.trigger();
        let mut visited = Vec::new();
        for _ in 0..4 {
            mover.finish_segment();
            visited.push(mover.current);
        }
        assert_eq!(visited, vec![1, 2, 0, 1]);
        assert_eq!((mover.current, mover.target), (1, 2));
    }

    #[test]
    fn a_second_loop_trigger_does_not_restart_the_cycle() {
        let mut mover = mover(MoverBehavior::LOOP);
        mover.trigger();
        mover.current = 2;
        mover.target = 0;
        mover.trigger();
        assert_eq!((mover.current, mover.target), (2, 0));
    }

    #[test]
    fn toggle_mover_keeps_the_toggle_reaction() {
        let mut mover = mover(MoverBehavior::TOGGLE);
        mover.trigger();
        assert_eq!((mover.current, mover.target), (0, 2));
        assert!(!mover.looping);
    }

    #[test]
    fn disabled_mover_ignores_triggers() {
        let mut mover = mover(MoverBehavior::LOOP);
        mover.enabled = false;
        mover.trigger();
        assert!(!mover.looping);
        assert_eq!((mover.current, mover.target), (0, 0));
    }

    #[test]
    fn boat_rotation_uses_the_archive_speed() {
        let keyframes = vec![
            Transform::IDENTITY,
            Transform::from_rotation(Quat::from_rotation_y(2f32.to_radians())),
        ];
        let mover = MoverState::new(
            "NW_HARBOUR_BOAT_01".to_string(),
            keyframes,
            Transform::IDENTITY,
            0.004,
            true,
            MoverBehavior::LOOP,
        );
        let duration = mover.segment_duration(&mover.keyframes[0], &mover.keyframes[1]);
        assert!((duration - 1.98).abs() < 0.1, "duration={duration}");
    }

    #[test]
    fn a_triggered_mover_changes_state_without_an_entity() {
        let keyframes = vec![Transform::IDENTITY, Transform::from_xyz(5.0, 0.0, 0.0)];
        let mut manager = MoverManager::default();
        manager.movers.insert(
            7,
            MoverState::new(
                "GATE_CITY".to_string(),
                keyframes,
                Transform::IDENTITY,
                1.0,
                true,
                MoverBehavior::TOGGLE,
            ),
        );
        manager.trigger_by_name("gate_city");
        let state = manager.movers.get(&7).expect("mover state");
        assert_eq!((state.current, state.target), (0, 1));
        assert_eq!(
            state.world_pose(Transform::IDENTITY).translation,
            Vec3::ZERO
        );
    }

    #[test]
    fn saved_state_restores_and_clamps_invalid_keyframes() {
        let mut state = MoverState::new(
            "GATE".to_string(),
            vec![
                Transform::IDENTITY,
                Transform::from_xyz(5.0, 0.0, 0.0),
                Transform::from_xyz(10.0, 0.0, 0.0),
            ],
            Transform::IDENTITY,
            1.0,
            true,
            MoverBehavior::TOGGLE,
        );
        state.apply_saved(&SavedMoverState {
            vob_id: 1,
            enabled: false,
            current: 2,
            target: 99,
            progress: 0.5,
            looping: true,
        });
        assert!(!state.enabled);
        assert!(state.looping);
        assert_eq!(state.current, 2);
        assert_eq!(state.target, 2);
        assert_eq!(state.progress, 0.5);
    }
}
