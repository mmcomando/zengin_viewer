//! Auto animation sequencer: data driven animation selection through the
//! [`AnimationGraph`].
//!
//! Driven by the *desired* animation (arriving as a [`SetDesiredAnimation`]
//! message; other systems may change it): walks the animation graph from the
//! currently played animation towards the desired one. On every
//! [`AnimationEnds`] of the current animation it queries the graph for the
//! next animation on the path and queues it; when the graph offers no path
//! it cuts straight to the desired animation.
//!
//! Movement still works through root motion, the model is rotated smoothly
//! towards the move direction.

use std::path::Path;

use bevy::prelude::*;
use dev_util::perf_debug;
use dev_util::warn_once;

use super::{AnimationGraph, AnimationIndex, animation_name_from_path};
use crate::PlayerCharacter;
use crate::gameplay::objects::NpcModel;
use crate::{
    ArrowShot, CachedAssetHandles, NpcEquippedWeapon, NpcTalentOverlay, NpcWeaponMode, WeaponClass,
    WeaponMode, get_animation_path,
};

use super::components::AnimationEnds;
use super::controller::AnimationController;
use super::data::AnimationData;
use super::player_melee_combo::player_melee_combo;
use super::send_desired::send_desired_animations;

use crate::AppState;

mod facing;
mod melee_hits;
mod player_parry;
mod selection;

use facing::update_model_facing;
use melee_hits::emit_melee_hits_on_optimal_frame;
pub(crate) use player_parry::parry_is_active;
use player_parry::player_parry;
pub(crate) use selection::move_back_candidates;
pub use selection::{DesiredAnimation, MeleeAttackKind, TurnDirection};
use selection::{
    MELEE_ATTACK_ANIMATIONS, MOVE_BACK_ANIMATIONS, PARADE_ANIMATIONS, STRAFE_ANIMATIONS,
};

pub struct AutoAnimSequencerPlugin;

/// Runs the systems that consume [`SetDesiredAnimation`] and drive the
/// [`AutoAnimSequencer`]. Systems that insert or remove the sequencer have to
/// run before this set so their commands are applied first.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AutoAnimSequencerSet;

impl Plugin for AutoAnimSequencerPlugin {
    fn build(&self, app: &mut App) {
        if let Some(mut graph) = AnimationGraph::load_from_ron(Path::new(GRAPH_ASSET)) {
            graph.load_additional_edges(Path::new(MANUAL_EDGES_ASSET));
            app.insert_resource(graph);
            app.add_systems(Startup, preload_graph_animations);
        } else {
            warn!("AutoAnimSequencerPlugin without an animation graph({GRAPH_ASSET})");
        }
        app.add_message::<SetDesiredAnimation>();
        app.configure_sets(
            Update,
            AutoAnimSequencerSet.before(super::locomotion::update_animations),
        );
        app.add_systems(
            Update,
            (
                enable_player_root_motion,
                send_desired_animations,
                apply_desired_animations,
                apply_forced_change,
                advance_on_animation_ends,
                apply_weapon_mode_change,
                apply_weapon_sheathe,
                player_melee_combo,
                player_parry,
                update_model_facing,
            )
                .chain()
                .in_set(AutoAnimSequencerSet)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            emit_melee_hits_on_optimal_frame
                .after(super::locomotion::update_animations)
                .run_if(in_state(AppState::InGame)),
        );
    }
}

/// Animation graph asset with the human scheme transition graph, generated
/// from the anims archives (see the export tool). Resolved against the crate
/// directory so it is found regardless of the working directory.
const GRAPH_ASSET: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../zengin_viewer/assets/anim_graph.ron"
);

/// Additional hand written graph edges, same format as [`GRAPH_ASSET`].
const MANUAL_EDGES_ASSET: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../zengin_viewer/assets/humans_anim_manual_edges.ron"
);

/// Scheme used for entities whose `NpcModel.animation_scheme` is unknown.
const DEFAULT_SCHEME: &str = "HUMANS";

/// Sets the desired animation of a sequencer entity; the sequencer
/// deduplicates. `direction` may also drive the model rotation, `None` keeps
/// the last facing.
#[derive(Message, Debug, Clone)]
pub struct SetDesiredAnimation {
    /// Animation model entity carrying the [`AutoAnimSequencer`].
    pub who: Entity,
    pub animation: DesiredAnimation,
    pub force_change: bool,
    pub direction: Option<Vec3>,
}

/// What currently owns the animation selection of a skeleton. The sequencer
/// uses it to decide how it advances on animation ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequencerState {
    /// The animation graph selects animation from [`AutoAnimSequencer::desired`].
    Desired,
    /// A scripted pose (`AI_PlayAni`) owns the animation; the graph is suspended.
    Scripted,
    /// A mob use transition/pose owns the animation.
    MobUse,
    /// The item use state machine owns the animation.
    ItemUse,
    /// A one-shot action animation (dodge, finishing move) owns the skeleton.
    Action,
    /// A hit reaction one-shot owns the skeleton and resumes afterwards.
    HitReaction,
    /// Death transition and lying pose own the skeleton.
    Dead,
    /// Knocked-out wounded transition and pose own the skeleton.
    Unconscious,
    /// No automatic selection; the current animation loops (props, mobs and
    /// passive npcs).
    Passive,
}

impl SequencerState {
    /// Whether the animation graph chooses the next animation on ends.
    pub fn is_graph_driven(self) -> bool {
        matches!(self, Self::Desired | Self::Dead | Self::Unconscious)
    }
}

#[derive(Debug, Clone)]
struct PlannedAnimation {
    handle: Handle<AnimationData>,
    /// Whether the planned animation may replace the current one immediately.
    interrupt_current: bool,
}

/// Animation driver of one skeleton. It owns the [`AnimationController`] and
/// decides what is played; other systems only call its methods.
#[derive(Component, Debug)]
pub struct AutoAnimSequencer {
    controller: AnimationController,
    /// What currently drives animation selection.
    pub state: SequencerState,
    /// Desired animation in the graph; `None` keeps the current one.
    pub desired: Option<DesiredAnimation>,
    pub force_change: bool,
    /// Direction the model should face; `None` keeps the last facing.
    pub direction: Option<Vec3>,
    root_motion: bool,
    planned: Option<PlannedAnimation>,
    /// Whether animation trigger messages are emitted for this skeleton (npc
    /// and player sequencers, not passive mob/prop models).
    emit_triggers: bool,
}

impl Default for AutoAnimSequencer {
    fn default() -> Self {
        Self::new(Handle::default())
    }
}

impl AutoAnimSequencer {
    pub fn new(current: Handle<AnimationData>) -> Self {
        Self {
            controller: AnimationController::new(current),
            state: SequencerState::Passive,
            desired: None,
            force_change: false,
            direction: None,
            root_motion: false,
            planned: None,
            emit_triggers: true,
        }
    }

    /// Sequencer of a passive model (mob, prop) that never takes part in npc
    /// trigger-driven combat.
    pub fn new_model(current: Handle<AnimationData>) -> Self {
        let mut sequencer = Self::new(current);
        sequencer.emit_triggers = false;
        sequencer
    }

    pub fn current_animation(&self) -> &Handle<AnimationData> {
        self.controller.current()
    }

    pub fn planned_animation(&self) -> Option<&Handle<AnimationData>> {
        self.planned.as_ref().map(|planned| &planned.handle)
    }

    pub fn emit_triggers(&self) -> bool {
        self.emit_triggers
    }

    /// Sets the desired animation and switches to it immediately, cutting the
    /// current animation even when it is a started melee swing.
    pub fn set_desired_now(&mut self, animation: DesiredAnimation) {
        self.state = SequencerState::Desired;
        self.desired = Some(animation);
        self.force_change = true;
    }

    pub fn set_desired(
        &mut self,
        animation: DesiredAnimation,
        force_change: bool,
        direction: Option<Vec3>,
    ) {
        self.state = SequencerState::Desired;
        self.desired = Some(animation);
        self.force_change = force_change;
        self.direction = direction;
    }

    /// Stops the graph from driving the animation. A directly queued animation
    /// (scripted, item or mob pose) is left to play and loop on its own.
    pub fn suspend(&mut self) {
        self.state = SequencerState::Passive;
        self.desired = None;
        self.force_change = false;
        self.direction = None;
    }

    /// Hands animation to an explicit owner; the graph is suspended and the
    /// owner queues the animation to play.
    pub fn begin_explicit(&mut self, state: SequencerState) {
        self.state = state;
        self.desired = None;
        self.force_change = false;
        self.direction = None;
    }

    /// Queues the animation to play next. Queuing the animation that is
    /// already playing is a no-op.
    pub fn queue_animation(&mut self, handle: Handle<AnimationData>, interrupt_current: bool) {
        if *self.current_animation() == handle {
            return;
        }
        self.planned = Some(PlannedAnimation {
            handle,
            interrupt_current,
        });
    }

    /// Drops the queued animation, the current one loops on.
    pub fn clear_planned(&mut self) {
        self.planned = None;
    }

    /// Enables or disables Gothic-style root motion for this skeleton.
    pub fn set_root_motion(&mut self, should_move_entity: bool) {
        self.root_motion = should_move_entity;
    }

    pub fn root_motion(&self) -> bool {
        self.root_motion
    }

    #[cfg(test)]
    pub(crate) fn planned_interrupts(&self) -> bool {
        self.planned
            .as_ref()
            .is_some_and(|planned| planned.interrupt_current)
    }

    pub(crate) fn planned_ready(&self, finished: bool) -> bool {
        let Some(planned) = &self.planned else {
            return false;
        };
        (finished || planned.interrupt_current) && planned.handle != *self.current_animation()
    }

    pub(crate) fn take_planned(&mut self) -> Option<Handle<AnimationData>> {
        self.planned.take().map(|planned| planned.handle)
    }

    pub(crate) fn switch_current(&mut self, handle: Handle<AnimationData>) {
        self.controller.switch_to(handle);
    }
}

/// Enables root motion driven movement of the player visual. The sequencer
/// survives visual respawns, which re-insert the animation components; this
/// applies the initial state.
fn enable_player_root_motion(
    mut players: Query<&mut AutoAnimSequencer, (Added<AutoAnimSequencer>, With<PlayerCharacter>)>,
) {
    let _perf = perf_debug!();
    for mut sequencer in &mut players {
        sequencer.set_root_motion(true);
    }
}

/// Consumes [`SetDesiredAnimation`] messages into the [`AutoAnimSequencer`]
/// state; the handler systems ([`apply_forced_change`] and
/// [`advance_on_animation_ends`]) plan the played animation, so a desired
/// animation may lag a frame behind its message.
fn apply_desired_animations(
    mut desired: MessageReader<SetDesiredAnimation>,
    mut sequencers: Query<&mut AutoAnimSequencer>,
) {
    let _perf = perf_debug!();
    for message in desired.read() {
        let Ok(mut seq) = sequencers.get_mut(message.who) else {
            warn!(
                "SetDesiredAnimation({:?}) for entity({}) without an AutoAnimSequencer, ignoring",
                message.animation, message.who
            );
            continue;
        };
        if seq.desired == Some(message.animation) {
            // Direction still follows every message; only the animation is
            // deduplicated.
            seq.direction = message.direction;
            continue;
        }
        // A hit reaction owns the animation until it ends; remember the new
        // desire so the graph resumes towards it afterwards.
        if seq.state == SequencerState::HitReaction {
            seq.desired = Some(message.animation);
            seq.force_change = message.force_change;
            seq.direction = message.direction;
            continue;
        }
        seq.state = SequencerState::Desired;
        seq.desired = Some(message.animation);
        seq.force_change = message.force_change;
        // Let a started melee attack finish: interrupting the queued
        // follow-up would cut it mid-way and the hit would never land
        if is_melee_attack_animation(seq.current_animation()) {
            seq.force_change = false;
        }
        seq.direction = message.direction;
    }
}

/// Reacts to [`AutoAnimSequencer`] changes: a forced desired animation cuts
/// to it immediately, interrupting the currently played animation. The
/// non-forced path waits for [`advance_on_animation_ends`].
#[allow(clippy::type_complexity)]
fn apply_forced_change(
    graph: Option<Res<AnimationGraph>>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    mut sequencers: Query<
        (
            &mut AutoAnimSequencer,
            &NpcModel,
            Option<&NpcWeaponMode>,
            Option<&NpcTalentOverlay>,
            Option<&NpcEquippedWeapon>,
        ),
        Changed<AutoAnimSequencer>,
    >,
) {
    let _perf = perf_debug!();
    let Some(graph) = graph else {
        return;
    };
    let graph = graph.into_inner();
    for (mut seq, model, weapon_mode, talent_overlay, equipped) in &mut sequencers {
        if !seq.state.is_graph_driven() {
            continue;
        }
        let Some(desired) = seq.desired else {
            continue;
        };
        if !seq.force_change {
            continue;
        }
        // A queued hit reaction must not be replaced before it starts.
        if seq.planned_animation().is_some_and(is_hit_reaction) {
            continue;
        }
        let scheme = animation_scheme(model);
        let melee_class = equipped.and_then(NpcEquippedWeapon::melee_class);
        let Some(desired) = resolve_animation(
            graph,
            scheme,
            talent_overlay,
            desired,
            weapon_mode,
            melee_class,
        ) else {
            warn_once!(
                "Scheme({scheme}) has no animation for desired({:?}), it is not queued",
                seq.desired
            );
            continue;
        };
        // A playing hit reaction is queued non-interrupting, the desired
        // animation takes over when the reaction ends.
        let interrupt = !is_hit_reaction(seq.current_animation());
        queue_animation(
            &mut seq,
            &mut handles,
            &asset_server,
            graph.animation_name(desired),
            interrupt,
        );
    }
}

/// Re-drives the desired locomotion animation of an entity when its weapon
/// mode changes, so a drawn weapon is reached through the animation graph
/// (playing the draw transition, e.g. `T_RUN_2_1H` -> `S_1H` ->
/// `T_1H_2_1HRUN`) instead of cutting straight to the armed idle. Only entities
/// whose animation is sequencer driven (`desired` is set) are handled; passive
/// entities and the initial idle are covered by `apply_weapon_mode`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_weapon_mode_change(
    graph: Option<Res<AnimationGraph>>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    mut sequencers: Query<
        (
            &mut AutoAnimSequencer,
            &NpcModel,
            Option<&NpcWeaponMode>,
            Option<&NpcTalentOverlay>,
            Option<&NpcEquippedWeapon>,
        ),
        Or<(Changed<NpcWeaponMode>, Added<AutoAnimSequencer>)>,
    >,
) {
    let _perf = perf_debug!();
    let Some(graph) = graph else {
        return;
    };
    let graph = graph.into_inner();
    for (mut seq, model, weapon_mode, talent_overlay, equipped) in &mut sequencers {
        redrive_desired_animation(
            graph,
            &asset_server,
            &mut handles,
            &mut seq,
            model,
            weapon_mode,
            talent_overlay,
            equipped,
            true,
        );
    }
}

/// Re-drives the desired locomotion animation when a weapon mode is cleared
/// (sheathed). The unarmed idle has no transition path back from the armed one,
/// so this snaps to it; a still armed entity is left to
/// [`apply_weapon_mode_change`].
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_weapon_sheathe(
    graph: Option<Res<AnimationGraph>>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    mut removed: RemovedComponents<NpcWeaponMode>,
    mut sequencers: Query<(
        &mut AutoAnimSequencer,
        &NpcModel,
        Option<&NpcWeaponMode>,
        Option<&NpcTalentOverlay>,
        Option<&NpcEquippedWeapon>,
    )>,
) {
    let _perf = perf_debug!();
    let Some(graph) = graph else {
        return;
    };
    let graph = graph.into_inner();
    for entity in removed.read() {
        let Ok((mut seq, model, weapon_mode, talent_overlay, equipped)) =
            sequencers.get_mut(entity)
        else {
            continue;
        };
        // Re-inserted in the same frame, the change pass already handled it.
        if weapon_mode.is_some() {
            continue;
        }
        redrive_desired_animation(
            graph,
            &asset_server,
            &mut handles,
            &mut seq,
            model,
            None,
            talent_overlay,
            equipped,
            false,
        );
    }
}

/// Walks the graph from the current animation towards the sequencer's desired
/// locomotion animation, queueing the next hop immediately. With `walk_graph`
/// clear it cuts straight to the desired animation instead, used for sheathing
/// where the only graph path back to the unarmed idle runs through the run
/// loops (`T_1HRUN_2_1HRUNL` -> `S_RUNL`) and would visibly play a run while
/// standing.
#[allow(clippy::too_many_arguments)]
fn redrive_desired_animation(
    graph: &AnimationGraph,
    asset_server: &AssetServer,
    handles: &mut CachedAssetHandles,
    seq: &mut AutoAnimSequencer,
    model: &NpcModel,
    weapon_mode: Option<&NpcWeaponMode>,
    talent_overlay: Option<&NpcTalentOverlay>,
    equipped: Option<&NpcEquippedWeapon>,
    walk_graph: bool,
) {
    if !seq.state.is_graph_driven() {
        return;
    }
    let Some(desired) = seq.desired else {
        return;
    };
    if !is_locomotion_animation(desired) {
        return;
    }
    let scheme = animation_scheme(model);
    let melee_class = equipped.and_then(NpcEquippedWeapon::melee_class);
    let Some(desired_index) = resolve_animation(
        graph,
        scheme,
        talent_overlay,
        desired,
        weapon_mode,
        melee_class,
    ) else {
        return;
    };
    let current = animation_index(graph, seq.current_animation());
    if current == Some(desired_index) {
        return;
    }
    let next = if walk_graph {
        current
            .and_then(|current| graph.next_animation(current, desired_index))
            .unwrap_or(desired_index)
    } else {
        desired_index
    };
    queue_animation(seq, handles, asset_server, graph.animation_name(next), true);
}

/// Whether the desired animation is a locomotion/idle state, the ones a weapon
/// mode change may redirect through the graph without interrupting an action.
fn is_locomotion_animation(desired: DesiredAnimation) -> bool {
    matches!(
        desired,
        DesiredAnimation::Stand
            | DesiredAnimation::Run
            | DesiredAnimation::Walk
            | DesiredAnimation::Sneak
            | DesiredAnimation::Turn(_)
            | DesiredAnimation::StrafeLeft
            | DesiredAnimation::StrafeRight
    )
}

/// Advances the sequencer on [`AnimationEnds`]: walks the graph towards the
/// desired animation and emits the loop wrap side effects (arrow shot).
#[allow(clippy::type_complexity)]
fn advance_on_animation_ends(
    graph: Option<Res<AnimationGraph>>,
    asset_server: Res<AssetServer>,
    mut handles: ResMut<CachedAssetHandles>,
    mut ends: MessageReader<AnimationEnds>,
    mut arrows: MessageWriter<ArrowShot>,
    mut sequencers: Query<(
        Entity,
        &mut AutoAnimSequencer,
        &NpcModel,
        Option<&NpcWeaponMode>,
        Option<&NpcTalentOverlay>,
        Option<&NpcEquippedWeapon>,
    )>,
) {
    let _perf = perf_debug!();
    let Some(graph) = graph else {
        // Every decision needs the graph; without it the sequencer is inert.
        return;
    };
    let graph = graph.into_inner();
    for end in ends.read() {
        let Ok((entity, mut seq, model, weapon_mode, talent_overlay, equipped)) =
            sequencers.get_mut(end.who)
        else {
            // Most skeletons have no sequencer; their ends are not ours.
            continue;
        };
        if end.what_animation != *seq.current_animation() {
            continue;
        }
        if is_hit_reaction(seq.current_animation()) {
            // The reaction end is handled by `npc_hit_reaction_end`; the
            // reaction is not part of the animation graph.
            continue;
        }
        if !seq.state.is_graph_driven() {
            continue;
        }
        advance_sequencer_on_end(
            graph,
            entity,
            &mut seq,
            animation_scheme(model),
            weapon_mode,
            equipped.and_then(NpcEquippedWeapon::melee_class),
            talent_overlay,
            &mut arrows,
            &mut handles,
            &asset_server,
        );
    }
}

/// Handles one [`AnimationEnds`] for a sequencer-owned skeleton.
#[allow(clippy::too_many_arguments, clippy::cognitive_complexity)]
fn advance_sequencer_on_end(
    graph: &AnimationGraph,
    entity: Entity,
    seq: &mut AutoAnimSequencer,
    scheme: &str,
    weapon_mode: Option<&NpcWeaponMode>,
    melee_class: Option<WeaponClass>,
    talent_overlay: Option<&NpcTalentOverlay>,
    arrows: &mut MessageWriter<ArrowShot>,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
) {
    let Some(desired) = seq.desired else {
        // Passive sequencer: the animation is driven directly (scripted, item
        // or mob pose), leave it alone.
        return;
    };
    let Some(desired_index) = resolve_animation(
        graph,
        scheme,
        talent_overlay,
        desired,
        weapon_mode,
        melee_class,
    ) else {
        warn!(
            "AutoAnimSequencer({entity}) scheme({scheme}) has no animation for desired({desired:?})"
        );
        return;
    };
    let current_handle = seq.current_animation().clone();
    let Some(current) = animation_index(graph, &current_handle) else {
        // The current animation is not a graph node (a pose of another scheme),
        // so there is no path to walk: cut straight to the desired one.
        debug!(
            "AutoAnimSequencer({entity}) current animation not in the graph, cutting to desired({desired:?})"
        );
        let interrupt = seq.force_change && !is_hit_reaction(&current_handle);
        queue_animation(
            seq,
            handles,
            asset_server,
            graph.animation_name(desired_index),
            interrupt,
        );
        return;
    };
    if current == desired_index {
        if desired == DesiredAnimation::Fire {
            // The reload loop wrapped: the arrow leaves the bow. The
            // arrow system aims at the selected target.
            arrows.write(ArrowShot { shooter: entity });
        }
        // Reached: keep the current animation looping. Held one
        // frame poses emit ends every frame, so this is a normal
        // state, not an anomaly.
        seq.clear_planned();
        debug!(
            "keep looping desired({:?}), current({:?})",
            desired,
            seq.current_animation().path()
        );
        return;
    }
    // A queued hit reaction must not be replaced before it starts.
    if seq.planned_animation().is_some_and(is_hit_reaction) {
        return;
    }
    // Walk the graph; cut straight to the desired animation when the
    // graph offers no path to it.
    let next = graph
        .next_animation(current, desired_index)
        .unwrap_or(desired_index);
    let interrupt = seq.force_change && !is_hit_reaction(&current_handle);
    queue_animation(
        seq,
        handles,
        asset_server,
        graph.animation_name(next),
        interrupt,
    );
}

fn preload_graph_animations(
    graph: Res<AnimationGraph>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
) {
    let _perf = perf_debug!();
    for name in graph.animation_names() {
        let Some((scheme, animation)) = name.split_once('-') else {
            warn!("Animation graph node({name}) without a scheme prefix, it is not preloaded",);
            continue;
        };
        handles.get_animation_handle(&asset_server, &get_animation_path(scheme, animation));
    }
}

/// Graph index of the animation a handle refers to, resolved through the
/// asset path (`zengin://.../HUMANS-S_RUN.MAN` -> `HUMANS-S_RUN`).
fn animation_index(
    graph: &AnimationGraph,
    handle: &Handle<AnimationData>,
) -> Option<AnimationIndex> {
    let path = Handle::path(handle)?;
    let name = path.path().file_name()?.to_str()?.strip_suffix(".MAN")?;
    graph.animation_index(name)
}

/// Animation scheme of the sequencer entity, `HUMANS` when unknown.
fn animation_scheme(model: &NpcModel) -> &str {
    model.animation_scheme.as_deref().unwrap_or(DEFAULT_SCHEME)
}

/// Graph node of the desired animation in the scheme, the first existing
/// candidate wins. `None` when the scheme has none of them. The chosen talent
/// overlay is tried first for the melee combo animation.
fn resolve_animation(
    graph: &AnimationGraph,
    scheme: &str,
    talent_overlay: Option<&NpcTalentOverlay>,
    desired: DesiredAnimation,
    weapon_mode: Option<&NpcWeaponMode>,
    melee_class: Option<WeaponClass>,
) -> Option<AnimationIndex> {
    let weapon_mode = weapon_mode.map_or(WeaponMode::Fists, |mode| mode.0);
    let overlay = if let DesiredAnimation::MeleeAttack(MeleeAttackKind::Combo) = desired {
        talent_overlay.and_then(|overlay| overlay.for_class(melee_class))
    } else {
        None
    };
    desired
        .candidates(weapon_mode, melee_class)
        .iter()
        .find_map(|animation| {
            overlay
                .and_then(|overlay| graph.animation_index(&format!("{overlay}-{animation}")))
                .or_else(|| graph.animation_index(&format!("{scheme}-{animation}")))
        })
}

/// Resolves and queues a desired animation immediately, cutting the current
/// one. Returns `false` when the scheme and overlay have no matching animation.
#[allow(clippy::too_many_arguments)]
pub fn queue_desired_now(
    graph: &AnimationGraph,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
    sequencer: &mut AutoAnimSequencer,
    model: &NpcModel,
    weapon_mode: Option<&NpcWeaponMode>,
    melee_class: Option<WeaponClass>,
    talent_overlay: Option<&NpcTalentOverlay>,
    desired: DesiredAnimation,
) -> bool {
    let scheme = animation_scheme(model);
    let Some(index) = resolve_animation(
        graph,
        scheme,
        talent_overlay,
        desired,
        weapon_mode,
        melee_class,
    ) else {
        return false;
    };
    queue_animation(
        sequencer,
        handles,
        asset_server,
        graph.animation_name(index),
        true,
    );
    true
}

/// Animation name part of a handle (`zengin://.../WOLF-S_FISTATTACK.MAN` ->
/// `S_FISTATTACK`).
fn animation_name(handle: &Handle<AnimationData>) -> Option<&str> {
    let path = Handle::path(handle)?;
    animation_name_from_path(path.path())
}

/// Whether the animation handle is a melee attack animation.
pub fn is_melee_attack_animation(handle: &Handle<AnimationData>) -> bool {
    animation_name(handle).is_some_and(|name| MELEE_ATTACK_ANIMATIONS.contains(&name))
}

/// Whether the animation handle is one of the backwards jump-step animations.
pub fn is_move_back_animation(handle: &Handle<AnimationData>) -> bool {
    animation_name(handle).is_some_and(|name| MOVE_BACK_ANIMATIONS.contains(&name))
}

/// Whether the animation handle is a sideways strafe loop.
pub fn is_strafe_animation(handle: &Handle<AnimationData>) -> bool {
    animation_name(handle).is_some_and(|name| STRAFE_ANIMATIONS.contains(&name))
}

/// Whether the animation handle is a parry pose.
pub fn is_parade_animation(handle: &Handle<AnimationData>) -> bool {
    animation_name(handle).is_some_and(|name| PARADE_ANIMATIONS.contains(&name))
}

/// Whether the animation handle is the `T_GOTHIT` hit reaction one-shot.
pub(crate) fn is_hit_reaction(handle: &Handle<AnimationData>) -> bool {
    animation_name(handle) == Some("T_GOTHIT")
}

/// Queues the named graph animation on the sequencer. Graph names carry the
/// scheme prefix (`HUMANS-T_RUN_2_RUNL`, `WOLF-S_FISTRUNL`), the asset path
/// adds it itself.
fn queue_animation(
    sequencer: &mut AutoAnimSequencer,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
    name: &str,
    interrupt_current: bool,
) {
    let (scheme, animation) = name.split_once('-').unwrap_or((DEFAULT_SCHEME, name));
    let handle = handles.get_animation_handle(asset_server, &get_animation_path(scheme, animation));
    sequencer.queue_animation(handle, interrupt_current);
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use crate::InstanceId;
    use crate::MeleeHit;
    use crate::animation::components::AnimationTrigger;

    use super::*;

    /// Equipped melee weapon carrying the two-handed `C_Item.flags`.
    fn two_handed_weapon() -> NpcEquippedWeapon {
        use crate::ItemObjectId;

        let object = ItemObjectId::new(InstanceId::FIRST + 1).expect("object id");
        NpcEquippedWeapon {
            melee: Some(object),
            ranged: None,
            melee_class: Some(WeaponClass::TwoHanded),
            ranged_kind: None,
            melee_visual: None,
            ranged_visual: None,
        }
    }

    /// The standing idle follows the drawn weapon, and the graph walks from the
    /// unarmed idle through the draw transition to reach it.
    #[test]
    fn armed_stand_walks_the_draw_transition() {
        let (world, _model) = run_sequencer_world("S_RUN");
        let graph = world.resource::<AnimationGraph>();
        let melee = NpcWeaponMode(WeaponMode::Melee);

        let armed = resolve_animation(
            graph,
            "HUMANS",
            None,
            DesiredAnimation::Stand,
            Some(&melee),
            None,
        )
        .expect("armed idle");
        let armed_idle = graph.animation_index("HUMANS-S_1HRUN").expect("armed idle");
        assert_eq!(armed, armed_idle);

        let unarmed = graph.animation_index("HUMANS-S_RUN").expect("unarmed idle");
        let next = graph.next_animation(unarmed, armed).expect("draw path");
        assert_eq!(graph.animation_name(next), "HUMANS-T_RUN_2_1H");
    }

    /// A two-handed weapon uses the two-handed armed idle.
    #[test]
    fn two_handed_stand_uses_the_2h_armed_idle() {
        let (world, _model) = run_sequencer_world("S_RUN");
        let graph = world.resource::<AnimationGraph>();
        let melee = NpcWeaponMode(WeaponMode::Melee);

        let armed = resolve_animation(
            graph,
            "HUMANS",
            None,
            DesiredAnimation::Stand,
            Some(&melee),
            Some(WeaponClass::TwoHanded),
        )
        .expect("armed idle");

        assert_eq!(graph.animation_name(armed), "HUMANS-S_2HRUN");
    }

    /// Sheathing has no authored transition back to the unarmed idle, so it cuts
    /// straight to it. Walking the graph instead would route through the run
    /// loops (`T_1HRUN_2_1HRUNL` -> `S_RUNL`) and visibly play a run while
    /// standing still.
    #[test]
    fn sheathing_cuts_to_the_unarmed_idle_without_a_run_loop() {
        let (mut world, model) = run_sequencer_world("S_1HRUN");
        world
            .entity_mut(model)
            .insert(NpcWeaponMode(WeaponMode::Melee));
        send_desired(&mut world, model, DesiredAnimation::Stand);
        run_sequencer(&mut world);

        world.entity_mut(model).remove::<NpcWeaponMode>();
        world.run_system_once(apply_weapon_sheathe).unwrap();

        let stand = animation_handle(&mut world, "S_RUN");
        assert_eq!(queued_next(&world, model), Some(stand));
    }

    /// A minimal asset server for the sequencer tests; assets are never
    /// actually loaded, only handles are compared.
    fn test_asset_server() -> AssetServer {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()));
        app.init_asset::<AnimationData>();
        app.world().resource::<AssetServer>().clone()
    }

    fn animation_handle(world: &mut World, name: &str) -> Handle<AnimationData> {
        animation_handle_for(world, DEFAULT_SCHEME, name)
    }

    fn animation_handle_for(world: &mut World, scheme: &str, name: &str) -> Handle<AnimationData> {
        let server = world.resource::<AssetServer>().clone();
        let path = get_animation_path(scheme, name);
        world
            .resource_mut::<CachedAssetHandles>()
            .get_animation_handle(&server, &path)
    }

    fn run_sequencer_world(current_name: &str) -> (World, Entity) {
        run_sequencer_world_scheme(current_name, DEFAULT_SCHEME)
    }

    fn run_sequencer_world_scheme(current_name: &str, scheme: &str) -> (World, Entity) {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        world.init_resource::<Messages<AnimationEnds>>();
        world.init_resource::<Messages<AnimationTrigger>>();
        world.init_resource::<Messages<crate::animation::AnimationGroundSound>>();
        world.init_resource::<Messages<SetDesiredAnimation>>();
        world.init_resource::<Messages<ArrowShot>>();
        world.init_resource::<Messages<MeleeHit>>();
        world.insert_resource(test_asset_server());
        world.insert_resource(CachedAssetHandles::default());
        let mut graph =
            AnimationGraph::load_from_ron(Path::new(GRAPH_ASSET)).expect("animation graph ron");
        graph.load_additional_edges(Path::new(MANUAL_EDGES_ASSET));
        world.insert_resource(graph);
        let current = animation_handle_for(&mut world, scheme, current_name);
        let model = world
            .spawn((
                GlobalTransform::default(),
                Transform::default(),
                AutoAnimSequencer::new(current),
                NpcModel {
                    animation_scheme: Some(scheme.to_string()),
                    ..default()
                },
                PlayerCharacter,
            ))
            .id();
        (world, model)
    }

    fn send_desired(world: &mut World, who: Entity, animation: DesiredAnimation) {
        send_desired_force(world, who, animation, false);
    }

    fn send_desired_force(
        world: &mut World,
        who: Entity,
        animation: DesiredAnimation,
        force_change: bool,
    ) {
        world
            .resource_mut::<Messages<SetDesiredAnimation>>()
            .write(SetDesiredAnimation {
                who,
                animation,
                force_change,
                direction: None,
            });
    }

    fn send_ends(world: &mut World, who: Entity, what: Handle<AnimationData>) {
        world
            .resource_mut::<Messages<AnimationEnds>>()
            .write(AnimationEnds {
                who,
                what_animation: what,
            });
    }

    fn send_optimal_frame(world: &mut World, who: Entity) {
        world
            .resource_mut::<Messages<AnimationTrigger>>()
            .write(AnimationTrigger {
                who,
                trigger_name: "OPTIMAL_FRAME_".to_string(),
            });
    }

    fn run_optimal_frame_system(world: &mut World) {
        world
            .run_system_once(emit_melee_hits_on_optimal_frame)
            .unwrap();
    }

    fn melee_hits(world: &World) -> usize {
        world
            .resource::<Messages<MeleeHit>>()
            .iter_current_update_messages()
            .count()
    }

    /// Runs the sequencer reaction systems in the plugin order; the facing
    /// system is left out as the tests send no directions.
    fn run_sequencer(world: &mut World) {
        world.run_system_once(apply_desired_animations).unwrap();
        world.run_system_once(apply_forced_change).unwrap();
        world.run_system_once(advance_on_animation_ends).unwrap();
    }

    fn queued_next(world: &World, model: Entity) -> Option<Handle<AnimationData>> {
        world
            .get::<AutoAnimSequencer>(model)?
            .planned_animation()
            .cloned()
    }

    #[test]
    fn turn_left_cuts_to_left_turn_animation() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let turn = animation_handle(&mut world, "T_RUNTURNL");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::Turn(TurnDirection::Left),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(turn));
    }

    #[test]
    fn turn_right_cuts_to_right_turn_animation() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let turn = animation_handle(&mut world, "T_RUNTURNR");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::Turn(TurnDirection::Right),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(turn));
    }

    /// The turn animation loops while the camera keeps turning; releasing it
    /// returns to the standing idle.
    #[test]
    fn released_turn_returns_to_stand() {
        let (mut world, model) = run_sequencer_world("T_RUNTURNL");
        let turn = animation_handle(&mut world, "T_RUNTURNL");
        let stand = animation_handle(&mut world, "S_RUN");

        send_desired(
            &mut world,
            model,
            DesiredAnimation::Turn(TurnDirection::Left),
        );
        send_ends(&mut world, model, turn.clone());
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), None);

        send_desired(&mut world, model, DesiredAnimation::Stand);
        send_ends(&mut world, model, turn);
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), Some(stand));
    }

    #[test]
    fn stand_wrap_walks_to_run_in() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let stand = animation_handle(&mut world, "S_RUN");
        let run_in = animation_handle(&mut world, "T_RUN_2_RUNL");

        send_desired(&mut world, model, DesiredAnimation::Run);
        send_ends(&mut world, model, stand);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(run_in));
    }

    /// The run-in finished: the graph walk continues to the run loop.
    #[test]
    fn run_in_end_advances_to_run_loop() {
        let (mut world, model) = run_sequencer_world("T_RUN_2_RUNL");
        let run_in = animation_handle(&mut world, "T_RUN_2_RUNL");
        let run_loop = animation_handle(&mut world, "S_RUNL");

        send_desired(&mut world, model, DesiredAnimation::Run);
        send_ends(&mut world, model, run_in);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(run_loop));
    }

    /// Desired reached on a wrap: the current animation keeps looping.
    #[test]
    fn reached_desired_keeps_looping() {
        let (mut world, model) = run_sequencer_world("S_RUNL");
        let run_loop = animation_handle(&mut world, "S_RUNL");

        send_desired(&mut world, model, DesiredAnimation::Run);
        send_ends(&mut world, model, run_loop.clone());
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), None);
    }

    /// Firing: the graph offers no path to the reload loop, so the sequencer
    /// cuts to it; on its wrap the arrow is shot and the loop keeps playing.
    #[test]
    fn strafe_left_uses_the_unarmed_strafe_loop() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let strafe = animation_handle(&mut world, "T_FISTRUNSTRAFEL");

        send_desired_force(&mut world, model, DesiredAnimation::StrafeLeft, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(strafe));
    }

    #[test]
    fn firing_cuts_to_reload_and_shoots_on_wrap() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let stand = animation_handle(&mut world, "S_RUN");
        let reload = animation_handle(&mut world, "T_BOWRELOAD");

        send_desired(&mut world, model, DesiredAnimation::Fire);
        send_ends(&mut world, model, stand);
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), Some(reload.clone()));

        // The reload loop wraps: the arrow leaves the bow.
        world
            .get_mut::<AutoAnimSequencer>(model)
            .unwrap()
            .switch_current(reload.clone());
        send_desired(&mut world, model, DesiredAnimation::Fire);
        send_ends(&mut world, model, reload.clone());
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), None);
        assert_eq!(
            world
                .resource::<Messages<ArrowShot>>()
                .iter_current_update_messages()
                .count(),
            1
        );
    }

    #[test]
    fn release_fire_walks_to_shoot_without_shot() {
        let (mut world, model) = run_sequencer_world("T_BOWRELOAD");
        let reload = animation_handle(&mut world, "T_BOWRELOAD");
        let shoot = animation_handle(&mut world, "S_BOWSHOOT");

        send_desired(&mut world, model, DesiredAnimation::Stand);
        send_ends(&mut world, model, reload);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(shoot));
        assert_eq!(
            world
                .resource::<Messages<ArrowShot>>()
                .iter_current_update_messages()
                .count(),
            0
        );
    }

    /// Stopping: the run loop wrap queues the run-out, its end queues the
    /// standing idle again.
    #[test]
    fn run_loop_stops_via_graph_to_stand() {
        let (mut world, model) = run_sequencer_world("S_RUNL");
        let run_loop = animation_handle(&mut world, "S_RUNL");
        let run_out = animation_handle(&mut world, "T_RUNL_2_RUN");
        let stand = animation_handle(&mut world, "S_RUN");

        send_desired(&mut world, model, DesiredAnimation::Stand);
        send_ends(&mut world, model, run_loop);
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), Some(run_out.clone()));

        send_desired(&mut world, model, DesiredAnimation::Stand);
        send_ends(&mut world, model, run_out.clone());
        world
            .get_mut::<AutoAnimSequencer>(model)
            .unwrap()
            .switch_current(run_out.clone());
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), Some(stand));
    }

    /// Melee attack: crossing the optimal frame lands the `MeleeHit`; the
    /// swing keeps looping while the attack is held.
    #[test]
    fn melee_swing_hits_on_optimal_frame() {
        let (mut world, model) = run_sequencer_world("T_1HATTACKR");
        let swing = animation_handle(&mut world, "T_1HATTACKR");

        send_desired(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Default),
        );
        send_ends(&mut world, model, swing);
        run_sequencer(&mut world);
        // Reached: the swing keeps looping, no animation queued
        assert_eq!(queued_next(&world, model), None);

        send_optimal_frame(&mut world, model);
        run_optimal_frame_system(&mut world);
        assert_eq!(melee_hits(&world), 1);
    }

    /// Releasing the attack mid-swing still lands the hit on the optimal
    /// frame; only the animation end queues the follow-up (here the standing
    /// idle).
    #[test]
    fn melee_hit_lands_when_attack_released_mid_swing() {
        let (mut world, model) = run_sequencer_world("T_1HATTACKR");
        let swing = animation_handle(&mut world, "T_1HATTACKR");
        let stand = animation_handle(&mut world, "S_RUN");

        // Attack starts (the real input path sends force_change)
        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Default),
            true,
        );
        // Released before the swing ended
        send_desired(&mut world, model, DesiredAnimation::Stand);
        run_sequencer(&mut world);

        // The optimal frame still lands the hit.
        send_optimal_frame(&mut world, model);
        run_optimal_frame_system(&mut world);
        assert_eq!(melee_hits(&world), 1);

        // The swing end queues the follow-up stand afterwards.
        send_ends(&mut world, model, swing);
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), Some(stand));
    }

    /// A directional press plays exactly one swing: the forced start cuts into
    /// the swing, the next frame's stand replaces the desired animation, the
    /// optimal frame lands the hit and the swing end queues the stand.
    #[test]
    fn directional_swing_is_one_shot() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let attack = animation_handle(&mut world, "T_1HATTACKL");
        let stand = animation_handle(&mut world, "S_RUN");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Left),
            true,
        );
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), Some(attack.clone()));

        // The animation update switched to the swing before the next frame.
        world
            .get_mut::<AutoAnimSequencer>(model)
            .unwrap()
            .switch_current(attack.clone());
        send_desired(&mut world, model, DesiredAnimation::Stand);
        run_sequencer(&mut world);

        send_optimal_frame(&mut world, model);
        run_optimal_frame_system(&mut world);
        assert_eq!(melee_hits(&world), 1);

        send_ends(&mut world, model, attack);
        run_sequencer(&mut world);
        assert_eq!(queued_next(&world, model), Some(stand));
    }

    /// A queued hit reaction is not replaced by a forced desired animation
    /// before it starts.
    #[test]
    fn queued_hit_reaction_is_not_replaced() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let reaction = animation_handle(&mut world, "T_GOTHIT");
        world
            .get_mut::<AutoAnimSequencer>(model)
            .unwrap()
            .queue_animation(reaction.clone(), true);

        send_desired_force(&mut world, model, DesiredAnimation::Run, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(reaction));
    }

    /// A playing hit reaction is not interrupted by a forced desired
    /// animation; the desired one is queued behind it.
    #[test]
    fn playing_hit_reaction_is_not_interrupted() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let reaction = animation_handle(&mut world, "T_GOTHIT");
        let run_loop = animation_handle(&mut world, "S_RUNL");
        world
            .get_mut::<AutoAnimSequencer>(model)
            .unwrap()
            .switch_current(reaction);

        send_desired_force(&mut world, model, DesiredAnimation::Run, true);
        run_sequencer(&mut world);

        let controller = world.get::<AutoAnimSequencer>(model).unwrap();
        assert_eq!(controller.planned_animation(), Some(&run_loop));
        assert!(!controller.planned_interrupts());
    }

    /// A creature scheme resolves `MeleeAttack` to its `S_FISTATTACK` state.
    #[test]
    fn wolf_melee_attack_uses_fist_attack() {
        let (mut world, model) = run_sequencer_world_scheme("S_FISTRUN", "WOLF");
        let attack = animation_handle_for(&mut world, "WOLF", "S_FISTATTACK");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Default),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(attack));
    }

    #[test]
    fn left_swing_uses_the_left_attack_animation() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let attack = animation_handle(&mut world, "T_1HATTACKL");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Left),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(attack));
    }

    #[test]
    fn fist_kind_uses_the_fist_attack_animation() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let attack = animation_handle(&mut world, "S_FISTATTACK");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Fist),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(attack));
    }

    #[test]
    fn two_handed_default_swing_uses_the_2h_animation() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        world
            .entity_mut(model)
            .insert((NpcWeaponMode(WeaponMode::Melee), two_handed_weapon()));
        let attack = animation_handle(&mut world, "T_2HATTACKR");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Default),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(attack));
    }

    #[test]
    fn two_handed_left_swing_uses_the_2h_left_animation() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        world
            .entity_mut(model)
            .insert((NpcWeaponMode(WeaponMode::Melee), two_handed_weapon()));
        let attack = animation_handle(&mut world, "T_2HATTACKL");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Left),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(attack));
    }

    #[test]
    fn two_handed_combo_uses_the_two_hand_overlay() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        world.entity_mut(model).insert((
            NpcWeaponMode(WeaponMode::Melee),
            two_handed_weapon(),
            NpcTalentOverlay {
                one_hand: None,
                two_hand: Some("HUMANS_2HST1".to_string()),
            },
        ));
        let attack = animation_handle_for(&mut world, "HUMANS_2HST1", "S_2HATTACK");

        send_desired_force(
            &mut world,
            model,
            DesiredAnimation::MeleeAttack(MeleeAttackKind::Combo),
            true,
        );
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(attack));
    }

    #[test]
    fn two_handed_swings_are_recognized_as_melee_attacks() {
        let (mut world, _) = run_sequencer_world("S_RUN");
        let handle = animation_handle(&mut world, "T_2HATTACKR");
        assert!(is_melee_attack_animation(&handle));
    }

    #[test]
    fn left_swing_lands_a_melee_hit_on_the_optimal_frame() {
        let (mut world, model) = run_sequencer_world("T_1HATTACKL");

        send_optimal_frame(&mut world, model);
        run_optimal_frame_system(&mut world);

        assert_eq!(melee_hits(&world), 1);
    }

    /// A creature scheme resolves Stand to its `S_FISTRUN` idle.
    #[test]
    fn wolf_stand_uses_fist_run() {
        let (mut world, model) = run_sequencer_world_scheme("S_FISTRUNL", "WOLF");
        let stand = animation_handle_for(&mut world, "WOLF", "S_FISTRUN");

        send_desired_force(&mut world, model, DesiredAnimation::Stand, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(stand));
    }

    /// Schemes without an `S_FISTRUN` (ALLIGATOR) fall back to the nearest
    /// existing candidate, `S_FISTRUNL`.
    #[test]
    fn alligator_stand_falls_back_to_fist_run_loop() {
        let (mut world, model) = run_sequencer_world_scheme("S_FISTWALK", "ALLIGATOR");
        let stand = animation_handle_for(&mut world, "ALLIGATOR", "S_FISTRUNL");

        send_desired_force(&mut world, model, DesiredAnimation::Stand, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(stand));
    }

    #[test]
    fn move_back_cuts_to_the_fist_jump_back() {
        let (mut world, model) = run_sequencer_world("S_RUN");
        let jump = animation_handle(&mut world, "T_FISTPARADEJUMPB");

        send_desired_force(&mut world, model, DesiredAnimation::MoveBack, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(jump));
    }

    #[test]
    fn creature_move_back_uses_the_fist_jump_back() {
        let (mut world, model) = run_sequencer_world_scheme("S_FISTRUN", "GIANT_RAT");
        let jump = animation_handle_for(&mut world, "GIANT_RAT", "T_FISTJUMPB");

        send_desired_force(&mut world, model, DesiredAnimation::MoveBack, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(jump));
    }

    #[test]
    fn two_handed_move_back_uses_the_2h_jump_back() {
        let (mut world, model) = run_sequencer_world("S_2H");
        world
            .entity_mut(model)
            .insert((NpcWeaponMode(WeaponMode::Melee), two_handed_weapon()));
        let jump = animation_handle(&mut world, "T_2HJUMPB");

        send_desired_force(&mut world, model, DesiredAnimation::MoveBack, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(jump));
    }

    #[test]
    fn parade_uses_the_one_handed_pose() {
        let (mut world, model) = run_sequencer_world("S_1HRUN");
        world
            .entity_mut(model)
            .insert(NpcWeaponMode(WeaponMode::Melee));
        let parry = animation_handle(&mut world, "T_1HPARADE_0");

        send_desired_force(&mut world, model, DesiredAnimation::Parade, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(parry));
    }

    #[test]
    fn two_handed_parade_uses_the_2h_pose() {
        let (mut world, model) = run_sequencer_world("S_2H");
        world
            .entity_mut(model)
            .insert((NpcWeaponMode(WeaponMode::Melee), two_handed_weapon()));
        let parry = animation_handle(&mut world, "T_2HPARADE_0");

        send_desired_force(&mut world, model, DesiredAnimation::Parade, true);
        run_sequencer(&mut world);

        assert_eq!(queued_next(&world, model), Some(parry));
    }
}
