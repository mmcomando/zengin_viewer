//! FAI driven melee swings of an npc attack action.
//!
//! The attack pool comes from the npc's `fight_tactic` table: one move is
//! picked, expanded into the engine's swing trace and played; when the trace is
//! used up the next move is picked.

use std::collections::{HashSet, VecDeque};

use bevy::prelude::*;
use daedalus_typed::{FightAiMove, FightAiTables};
use rand_mt::Mt;

use crate::common::horizontal_offset;
use crate::npc_actions::action::ExecutingActionMarker;
use crate::npc_routines::{
    NpcEquippedWeapon, NpcHealth, queue_root_motion_animation, queue_stand_unless_wounded,
};
use crate::sim_port::{SimPort, SimRequest};
use crate::{
    AnimationController, AnimationEnds, AnimationState, AnimationTriggers, AutoAnimSequencer,
    DesiredAnimation, MeleeAttackKind, NpcHitReaction, SetDesiredAnimation,
    animation_ident_from_path, is_melee_attack_animation, is_move_back_animation,
    is_parade_animation, is_strafe_animation,
};
use crate::{GameNpc, NpcScriptStats};
use dev_util::perf_debug;
use zengin_protocol::InstanceId;

/// Fighter tactic tables from `FIGHT.DAT`, empty when none were loaded.
#[derive(Resource, Debug, Default)]
pub struct FightAiResource(pub FightAiTables);

/// Horizontal distance within which an attacking npc stops chasing and swings
/// with fists or natural weapons.
const FIST_ATTACK_RANGE: f32 = 1.2;

/// Horizontal distance within which an attacking npc stops chasing and swings
/// with a one- or two-handed melee weapon.
const MELEE_ATTACK_RANGE: f32 = 1.8;

/// Horizontal distance within which a winding-up enemy provokes a reaction.
/// Matches the range a swing can still connect, so an enemy at the edge of the
/// weapon range is reacted to.
const PREHIT_RANGE: f32 = 2.5;

const _: () = assert!(FIST_ATTACK_RANGE > 0.0);
const _: () = assert!(MELEE_ATTACK_RANGE > FIST_ATTACK_RANGE);
const _: () = assert!(MELEE_ATTACK_RANGE <= PREHIT_RANGE);

/// Horizontal distance beyond which an attack action is abandoned.
const ATTACK_MAX_DISTANCE: f32 = 100.0;

/// Cosine of the largest angle at which a defender still sees an attacker as
/// in front of it (the engine's 30 degree focus angle).
pub(crate) const FOCUS_ANGLE_COS: f32 = 0.866_025_4;

/// One executable step of an FAI move trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatStep {
    /// A melee swing, picked from the engine's swing traces.
    Swing(MeleeAttackKind),
    /// One backwards jump-step (`MOVE_JUMPBACK`).
    JumpBack,
    /// A parry pose (`MOVE_PARADE`) with a block window.
    Parade,
    /// A sideways strafe loop (`MOVE_STRAFE`), facing the target.
    Strafe(StrafeSide),
}

/// Direction of an npc `MOVE_STRAFE` step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrafeSide {
    Left,
    Right,
}

/// Chases and melees the target entity.
#[derive(Component)]
#[require(ExecutingActionMarker)]
pub struct AttackAction {
    pub target: Entity,
    pub steps: VecDeque<CombatStep>,
    pub last_move: Option<FightAiMove>,
    /// Target is close enough for a `MOVE_JUMPBACK`, refreshed every run frame.
    jump_back_allowed: bool,
    /// A prehit reaction already interrupted this attack for the current
    /// enemy wind-up.
    reacted_to_prehit: bool,
    rng: Mt,
    rng_seeded: bool,
}

impl AttackAction {
    pub fn new(target: Entity) -> Self {
        Self {
            target,
            steps: VecDeque::new(),
            last_move: None,
            jump_back_allowed: false,
            reacted_to_prehit: false,
            rng: Mt::default(),
            rng_seeded: false,
        }
    }
}

/// Stop-and-swing distance of the equipped melee weapon, fists or natural
/// weapons when there is none.
fn attack_range(equipped: Option<&NpcEquippedWeapon>) -> f32 {
    if equipped.and_then(NpcEquippedWeapon::melee_class).is_some() {
        MELEE_ATTACK_RANGE
    } else {
        FIST_ATTACK_RANGE
    }
}

/// `MOVE_JUMPBACK` is allowed slightly beyond the swing distance, so a
/// jump-back can follow a swing that stepped in.
fn jump_back_range(attack_range: f32) -> f32 {
    attack_range * 1.5
}

/// Npcs whose melee attack animation is still winding up.
#[derive(Resource, Default)]
pub struct PrehitNpcs(HashSet<Entity>);

impl PrehitNpcs {
    pub fn contains(&self, entity: Entity) -> bool {
        self.0.contains(&entity)
    }
}

/// Recomputes the winding-up npcs of this frame.
pub fn update_prehit_npcs(
    mut prehit: ResMut<PrehitNpcs>,
    triggers: Res<AnimationTriggers>,
    skeletons: Query<(Entity, &AnimationController, &AnimationState)>,
) {
    let _perf = perf_debug!();
    prehit.0.clear();
    for (entity, controller, state) in &skeletons {
        if !is_melee_attack_animation(controller.current()) {
            continue;
        }
        let Some(path) = Handle::path(controller.current()) else {
            continue;
        };
        let Some((scheme, animation)) = animation_ident_from_path(path.path()) else {
            continue;
        };
        if triggers.is_prehit(scheme, animation, state.progress_frames()) {
            prehit.0.insert(entity);
        }
    }
}

/// Transform and health of an attack target.
type AttackTargetQuery<'w, 's> =
    Query<'w, 's, (&'static GlobalTransform, Option<&'static NpcHealth>)>;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn start_attack_action(
    mut commands: Commands,
    port: Res<SimPort>,
    fight_ai: Res<FightAiResource>,
    prehit: Res<PrehitNpcs>,
    targets: AttackTargetQuery,
    mut npcs: Query<
        (
            Entity,
            &GameNpc,
            &mut AttackAction,
            &Transform,
            &mut AnimationController,
            Option<&NpcEquippedWeapon>,
            Option<&NpcScriptStats>,
        ),
        Added<AttackAction>,
    >,
) {
    let _perf = perf_debug!();
    for (entity, npc, mut action, transform, mut controller, equipped, stats) in &mut npcs {
        if !target_is_valid(npc.instance_id(), action.target, transform, &targets) {
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        }
        port.send(SimRequest::DrawMeleeWeapon {
            npc: npc.instance_id(),
        });
        let range = attack_range(equipped);
        let allow_jump_back = targets.get(action.target).is_ok_and(|(target_tr, ..)| {
            horizontal_offset(transform.translation, target_tr.translation()).length()
                <= jump_back_range(range)
        });
        action.jump_back_allowed = allow_jump_back;
        let in_prehit_range = targets.get(action.target).is_ok_and(|(target_tr, ..)| {
            horizontal_offset(transform.translation, target_tr.translation()).length()
                <= PREHIT_RANGE
        });
        let target_prehit = in_prehit_range
            && target_is_prehit(action.target, transform.translation, &prehit, &targets);
        let fai_move = begin_attack_move(
            &mut action,
            npc.instance_id(),
            entity,
            &fight_ai,
            stats.map_or(0, |stats| stats.fight_tactic),
            allow_jump_back,
            target_prehit,
        );
        if target_prehit && fai_move.is_some() {
            action.reacted_to_prehit = true;
        }
        debug!(
            "npc({}) attack starts FAI move({fai_move:?})",
            npc.instance_id(),
        );
        controller.set_root_motion(true);
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn run_attack_action(
    mut commands: Commands,
    targets: AttackTargetQuery,
    mut desired: MessageWriter<SetDesiredAnimation>,
    mut npcs: Query<(
        Entity,
        &GameNpc,
        &mut AttackAction,
        &Transform,
        &mut AnimationController,
        Option<&NpcEquippedWeapon>,
    )>,
) {
    let _perf = perf_debug!();
    for (entity, npc, mut action, transform, mut controller, equipped) in &mut npcs {
        if !target_is_valid(npc.instance_id(), action.target, transform, &targets) {
            commands.entity(entity).remove::<ExecutingActionMarker>();
            continue;
        }

        let target_tr = targets
            .get(action.target)
            .map(|(target_tr, ..)| target_tr)
            .ok();
        let Some(target_tr) = target_tr else {
            continue;
        };
        let horizontal = horizontal_offset(transform.translation, target_tr.translation());
        let distance = horizontal.length();
        let range = attack_range(equipped);
        action.jump_back_allowed = distance <= jump_back_range(range);
        let direction = horizontal.normalize_or_zero();
        let direction = (direction.length_squared() > 0.0).then_some(direction);
        let step = action.steps.front().copied();
        let animation = match step {
            Some(CombatStep::JumpBack) => DesiredAnimation::MoveBack,
            Some(CombatStep::Parade) => DesiredAnimation::Parade,
            Some(CombatStep::Strafe(StrafeSide::Left)) => DesiredAnimation::StrafeLeft,
            Some(CombatStep::Strafe(StrafeSide::Right)) => DesiredAnimation::StrafeRight,
            _ if distance <= range => {
                let swing = match step {
                    Some(CombatStep::Swing(swing)) => swing,
                    _ => MeleeAttackKind::Default,
                };
                DesiredAnimation::MeleeAttack(swing)
            }
            _ => DesiredAnimation::Run,
        };

        queue_root_motion_animation(&mut desired, entity, &mut controller, animation, direction);
    }
}

pub fn end_attack_action(
    mut removed: RemovedComponents<AttackAction>,
    mut npcs: Query<(&mut AutoAnimSequencer, &mut AnimationController)>,
) {
    let _perf = perf_debug!();
    for entity in removed.read() {
        let Ok((mut sequencer, mut controller)) = npcs.get_mut(entity) else {
            continue;
        };
        controller.set_root_motion(false);
        queue_stand_unless_wounded(&mut sequencer, &controller);
    }
}

#[allow(clippy::type_complexity)]
pub fn advance_npc_attack_swings(
    mut ends: MessageReader<AnimationEnds>,
    fight_ai: Res<FightAiResource>,
    prehit: Res<PrehitNpcs>,
    targets: AttackTargetQuery,
    mut npcs: Query<(
        Entity,
        &GameNpc,
        &mut AttackAction,
        &Transform,
        &AnimationController,
        &mut AutoAnimSequencer,
        Option<&NpcScriptStats>,
    )>,
) {
    let _perf = perf_debug!();
    for end in ends.read() {
        let Ok((entity, npc, mut action, transform, controller, mut sequencer, stats)) =
            npcs.get_mut(end.who)
        else {
            continue;
        };
        if controller.current() != &end.what_animation {
            continue;
        }
        let Some(step) = action.steps.front().copied() else {
            continue;
        };
        let ended_step = match step {
            CombatStep::JumpBack => is_move_back_animation(&end.what_animation),
            CombatStep::Parade => is_parade_animation(&end.what_animation),
            CombatStep::Strafe(_) => is_strafe_animation(&end.what_animation),
            CombatStep::Swing(_) => is_melee_attack_animation(&end.what_animation),
        };
        if !ended_step {
            continue;
        }

        action.steps.pop_front();
        if action.steps.is_empty() {
            let allow_jump_back = action.jump_back_allowed;
            let in_prehit_range = targets.get(action.target).is_ok_and(|(target_tr, ..)| {
                horizontal_offset(transform.translation, target_tr.translation()).length()
                    <= PREHIT_RANGE
            });
            let target_prehit = in_prehit_range
                && target_is_prehit(action.target, transform.translation, &prehit, &targets);
            let Some(fai_move) = begin_attack_move(
                &mut action,
                npc.instance_id(),
                entity,
                &fight_ai,
                stats.map_or(0, |stats| stats.fight_tactic),
                allow_jump_back,
                target_prehit,
            ) else {
                continue;
            };
            debug!(
                "npc({}) next FAI move({fai_move:?}) prehit({target_prehit})",
                npc.instance_id()
            );
            if target_prehit {
                action.reacted_to_prehit = true;
            }
        }

        let Some(step) = action.steps.front().copied() else {
            continue;
        };
        let desired = match step {
            CombatStep::JumpBack => DesiredAnimation::MoveBack,
            CombatStep::Parade => DesiredAnimation::Parade,
            CombatStep::Strafe(StrafeSide::Left) => DesiredAnimation::StrafeLeft,
            CombatStep::Strafe(StrafeSide::Right) => DesiredAnimation::StrafeRight,
            CombatStep::Swing(swing) => DesiredAnimation::MeleeAttack(swing),
        };
        sequencer.set_desired_now(desired);
    }
}

/// Drops the step whose animation was interrupted by a hit; a trace that
/// becomes empty picks a new FAI move.
fn skip_interrupted_step(
    action: &mut AttackAction,
    instance: InstanceId,
    entity: Entity,
    fight_ai: &FightAiResource,
    fight_tactic: i32,
    allow_jump_back: bool,
) {
    action.steps.pop_front();
    if action.steps.is_empty() {
        begin_attack_move(
            action,
            instance,
            entity,
            fight_ai,
            fight_tactic,
            allow_jump_back,
            false,
        );
    }
}

/// Skips the attack step a hit reaction interrupted, so the npc picks its next
/// step instead of replaying the interrupted swing.
#[allow(clippy::type_complexity)]
pub fn skip_interrupted_attack_step(
    fight_ai: Res<FightAiResource>,
    mut npcs: Query<
        (
            Entity,
            &GameNpc,
            &NpcHitReaction,
            &mut AttackAction,
            Option<&NpcScriptStats>,
        ),
        Added<NpcHitReaction>,
    >,
) {
    let _perf = perf_debug!();
    for (entity, npc, reaction, mut action, stats) in &mut npcs {
        if !reaction.interrupted_step {
            continue;
        }
        let allow_jump_back = action.jump_back_allowed;
        skip_interrupted_step(
            &mut action,
            npc.instance_id(),
            entity,
            &fight_ai,
            stats.map_or(0, |stats| stats.fight_tactic),
            allow_jump_back,
        );
        debug!(
            "npc({}) skipped the interrupted attack step",
            npc.instance_id()
        );
    }
}

/// Whether the reaction pool has a move the attack action can execute.
fn reaction_available(pool: &[FightAiMove], allow_jump_back: bool) -> bool {
    pool.iter().any(|fai_move| {
        fai_move.is_attack()
            || *fai_move == FightAiMove::Parade
            || *fai_move == FightAiMove::Strafe
            || (allow_jump_back && *fai_move == FightAiMove::JumpBack)
    })
}

fn desired_for_step(step: CombatStep) -> DesiredAnimation {
    match step {
        CombatStep::JumpBack => DesiredAnimation::MoveBack,
        CombatStep::Parade => DesiredAnimation::Parade,
        CombatStep::Strafe(StrafeSide::Left) => DesiredAnimation::StrafeLeft,
        CombatStep::Strafe(StrafeSide::Right) => DesiredAnimation::StrafeRight,
        CombatStep::Swing(swing) => DesiredAnimation::MeleeAttack(swing),
    }
}

/// Stops the current attack step when the target starts winding up, replacing
/// it with a reaction from the `enemy_prehit` pool. One interruption is made
/// per enemy wind-up; the latch resets when the target's wind-up ends.
#[allow(clippy::type_complexity)]
pub fn interrupt_attack_for_prehit(
    fight_ai: Res<FightAiResource>,
    prehit: Res<PrehitNpcs>,
    targets: AttackTargetQuery,
    mut npcs: Query<(
        Entity,
        &GameNpc,
        &mut AttackAction,
        &Transform,
        &mut AutoAnimSequencer,
        Option<&NpcScriptStats>,
    )>,
) {
    let _perf = perf_debug!();
    for (entity, npc, mut action, transform, mut sequencer, stats) in &mut npcs {
        let Ok((target_tr, _)) = targets.get(action.target) else {
            continue;
        };
        let distance = horizontal_offset(transform.translation, target_tr.translation()).length();
        let target_prehit = distance <= PREHIT_RANGE
            && target_is_prehit(action.target, transform.translation, &prehit, &targets);
        if !target_prehit {
            action.reacted_to_prehit = false;
            continue;
        }
        if action.reacted_to_prehit {
            continue;
        }
        // Only a normal attack step is interrupted; an existing reaction plays
        // out first.
        let interruptible = matches!(
            action.steps.front(),
            None | Some(CombatStep::Swing(_) | CombatStep::Strafe(_))
        );
        if !interruptible {
            continue;
        }
        let tactic = stats.map_or(0, |stats| stats.fight_tactic);
        let allow_jump_back = action.jump_back_allowed;
        if !reaction_available(fight_ai.0.enemy_prehit_moves(tactic), allow_jump_back) {
            continue;
        }
        action.steps.clear();
        let Some(fai_move) = begin_attack_move(
            &mut action,
            npc.instance_id(),
            entity,
            &fight_ai,
            tactic,
            allow_jump_back,
            true,
        ) else {
            continue;
        };
        action.reacted_to_prehit = true;
        let Some(step) = action.steps.front().copied() else {
            continue;
        };
        sequencer.set_desired_now(desired_for_step(step));
        dev_util::test_log!(
            "npc({}) prehit interrupts attack with {fai_move:?}",
            npc.instance_id()
        );
    }
}

fn target_is_valid(
    instance: InstanceId,
    target: Entity,
    transform: &Transform,
    targets: &AttackTargetQuery,
) -> bool {
    let Ok((target_tr, target_health)) = targets.get(target) else {
        warn!("npc({instance}) attack target({target}) is gone, dropping action");
        return false;
    };
    if target_health.is_some_and(|health| health.hitpoints <= 0) {
        return false;
    }
    let to_target = target_tr.translation() - transform.translation;
    let horizontal = Vec3::new(to_target.x, 0.0, to_target.z);
    let distance = horizontal.length();
    if distance > ATTACK_MAX_DISTANCE {
        warn!(
            "npc({instance}) attack target is {distance:.1}m away (> {ATTACK_MAX_DISTANCE}m), \
             dropping action"
        );
        return false;
    }
    true
}

/// Whether `target` is winding up a melee attack and faces the attacker.
fn target_is_prehit(
    target: Entity,
    attacker_position: Vec3,
    prehit: &PrehitNpcs,
    targets: &AttackTargetQuery,
) -> bool {
    if !prehit.contains(target) {
        return false;
    }
    let Ok((target_tr, _)) = targets.get(target) else {
        return false;
    };
    // The defender has to see the attacker for the reaction to make sense.
    let to_attacker = (attacker_position - target_tr.translation()).with_y(0.0);
    let facing = target_tr.back().with_y(0.0);
    facing.dot(to_attacker.normalize_or_zero()) >= FOCUS_ANGLE_COS
}

/// Adds the steps of a freshly picked FAI move and returns it. `None` when the
/// tactic has no executable entry.
///
/// A winding-up enemy makes the move come from the `enemy_prehit` pool; when
/// that pool has no executable entry the focused pool is used instead.
#[allow(clippy::too_many_arguments)]
pub fn begin_attack_move(
    action: &mut AttackAction,
    instance: InstanceId,
    entity: Entity,
    fight_ai: &FightAiResource,
    fight_tactic: i32,
    allow_jump_back: bool,
    target_prehit: bool,
) -> Option<FightAiMove> {
    let tactic = fight_tactic;
    let focus = fight_ai.0.focus_moves(tactic);
    let prehit = fight_ai.0.enemy_prehit_moves(tactic);
    let previous = action.last_move;
    let chosen = {
        let rng = attack_rng(action, instance, entity);
        let mut reacted = false;
        let mut chosen = if target_prehit {
            let picked = pick_move(prehit, previous, allow_jump_back, rng);
            reacted = picked.is_some();
            picked
        } else {
            None
        };
        if chosen.is_none() {
            chosen = pick_move(focus, previous, allow_jump_back, rng);
        }
        if reacted {
            dev_util::test_log!("Npc({}) prehit reaction move({chosen:?})", instance.value());
        }
        chosen
    }?;
    let steps = {
        let rng = attack_rng(action, instance, entity);
        expand_fai_move(chosen, rng)
    };
    action.last_move = Some(chosen);
    action.steps.extend(steps);
    Some(chosen)
}

fn attack_rng(action: &mut AttackAction, instance: InstanceId, entity: Entity) -> &mut Mt {
    if !action.rng_seeded {
        action.rng_seeded = true;
        let seed = entity.to_bits() as u32 ^ instance.value() as u32;
        action.rng = Mt::new(seed);
    }
    &mut action.rng
}

/// Never returns the previous move when the pool has another executable one;
/// `None` when the pool has no executable entry. `MOVE_JUMPBACK` is only
/// selectable when `allow_jump_back` is set (the target is in weapon range).
fn pick_move(
    pool: &[FightAiMove],
    previous: Option<FightAiMove>,
    allow_jump_back: bool,
    rng: &mut Mt,
) -> Option<FightAiMove> {
    let executable: Vec<FightAiMove> = pool
        .iter()
        .copied()
        .filter(|fai_move| {
            fai_move.is_attack()
                || *fai_move == FightAiMove::Parade
                || *fai_move == FightAiMove::Strafe
                || (allow_jump_back && *fai_move == FightAiMove::JumpBack)
        })
        .collect();
    if executable.is_empty() {
        return None;
    }
    let without_previous: Vec<FightAiMove> = executable
        .iter()
        .copied()
        .filter(|fai_move| Some(*fai_move) != previous)
        .collect();
    let candidates = if without_previous.is_empty() {
        &executable
    } else {
        &without_previous
    };
    let index = rng.next_u32() as usize % candidates.len();
    candidates.get(index).copied()
}

/// Non-executable moves yield no steps.
fn expand_fai_move(fai_move: FightAiMove, rng: &mut Mt) -> Vec<CombatStep> {
    use CombatStep::Swing;
    use MeleeAttackKind::{Default, Left, Right};
    match fai_move {
        FightAiMove::JumpBack => vec![CombatStep::JumpBack],
        FightAiMove::Parade => vec![CombatStep::Parade],
        FightAiMove::Strafe => vec![CombatStep::Strafe(random_strafe(rng))],
        FightAiMove::Attack => vec![Swing(Default)],
        FightAiMove::SideAttack => vec![Swing(Left), Swing(Right)],
        FightAiMove::FrontAttack => vec![Swing(random_side(rng)), Swing(Default)],
        FightAiMove::TripleAttack => {
            if rng.next_u32().is_multiple_of(2) {
                vec![Swing(Default), Swing(Right), Swing(Left)]
            } else {
                vec![Swing(Left), Swing(Right), Swing(Default)]
            }
        }
        FightAiMove::WhirlAttack => vec![Swing(Left), Swing(Right), Swing(Left), Swing(Right)],
        FightAiMove::MasterAttack => vec![
            Swing(Left),
            Swing(Right),
            Swing(Default),
            Swing(Default),
            Swing(Default),
            Swing(Default),
        ],
        FightAiMove::Run
        | FightAiMove::RunBack
        | FightAiMove::Turn
        | FightAiMove::TurnToHit
        | FightAiMove::StandUp
        | FightAiMove::Wait
        | FightAiMove::WaitLonger
        | FightAiMove::WaitExt => Vec::new(),
    }
}

fn random_strafe(rng: &mut Mt) -> StrafeSide {
    if rng.next_u32().is_multiple_of(2) {
        StrafeSide::Left
    } else {
        StrafeSide::Right
    }
}

fn random_side(rng: &mut Mt) -> MeleeAttackKind {
    if rng.next_u32().is_multiple_of(2) {
        MeleeAttackKind::Left
    } else {
        MeleeAttackKind::Right
    }
}

/// Draws the melee weapon of an npc when it has one sheathed, unarmed npcs keep
/// their fists.
#[cfg(test)]
mod tests {
    use super::*;

    fn rng() -> Mt {
        Mt::new(0x9E37_79B9)
    }

    #[test]
    fn attack_moves_expand_into_the_engine_swing_traces() {
        use CombatStep::Swing;
        let mut rng = rng();
        assert_eq!(
            expand_fai_move(FightAiMove::Attack, &mut rng),
            [Swing(MeleeAttackKind::Default)]
        );
        assert_eq!(
            expand_fai_move(FightAiMove::SideAttack, &mut rng),
            [Swing(MeleeAttackKind::Left), Swing(MeleeAttackKind::Right)]
        );
        assert_eq!(
            expand_fai_move(FightAiMove::WhirlAttack, &mut rng),
            [
                Swing(MeleeAttackKind::Left),
                Swing(MeleeAttackKind::Right),
                Swing(MeleeAttackKind::Left),
                Swing(MeleeAttackKind::Right)
            ]
        );
        assert_eq!(
            expand_fai_move(FightAiMove::MasterAttack, &mut rng),
            [
                Swing(MeleeAttackKind::Left),
                Swing(MeleeAttackKind::Right),
                Swing(MeleeAttackKind::Default),
                Swing(MeleeAttackKind::Default),
                Swing(MeleeAttackKind::Default),
                Swing(MeleeAttackKind::Default)
            ]
        );
    }

    #[test]
    fn jump_back_expands_into_one_stepping_step() {
        let mut rng = rng();

        assert_eq!(
            expand_fai_move(FightAiMove::JumpBack, &mut rng),
            [CombatStep::JumpBack]
        );
    }

    #[test]
    fn parade_expands_into_one_parry_step() {
        let mut rng = rng();

        assert_eq!(
            expand_fai_move(FightAiMove::Parade, &mut rng),
            [CombatStep::Parade]
        );
    }

    #[test]
    fn parade_is_executable_without_jump_back_range() {
        let mut rng = rng();

        assert_eq!(
            pick_move(&[FightAiMove::Parade], None, false, &mut rng),
            Some(FightAiMove::Parade)
        );
    }

    #[test]
    fn front_attack_starts_with_a_side_swing() {
        let mut rng = rng();
        let trace = expand_fai_move(FightAiMove::FrontAttack, &mut rng);

        assert_eq!(trace.len(), 2);
        assert!(matches!(
            trace[0],
            CombatStep::Swing(MeleeAttackKind::Left | MeleeAttackKind::Right)
        ));
        assert_eq!(trace[1], CombatStep::Swing(MeleeAttackKind::Default));
    }

    #[test]
    fn triple_attack_uses_one_of_the_two_combos() {
        let mut rng = rng();
        let trace = expand_fai_move(FightAiMove::TripleAttack, &mut rng);

        let left_first = [
            CombatStep::Swing(MeleeAttackKind::Left),
            CombatStep::Swing(MeleeAttackKind::Right),
            CombatStep::Swing(MeleeAttackKind::Default),
        ];
        let default_first = [
            CombatStep::Swing(MeleeAttackKind::Default),
            CombatStep::Swing(MeleeAttackKind::Right),
            CombatStep::Swing(MeleeAttackKind::Left),
        ];
        assert!(trace == left_first || trace == default_first);
    }

    #[test]
    fn strafe_expands_into_one_side_step() {
        let mut rng = rng();

        assert!(matches!(
            expand_fai_move(FightAiMove::Strafe, &mut rng).as_slice(),
            [CombatStep::Strafe(StrafeSide::Left | StrafeSide::Right)]
        ));
    }

    #[test]
    fn strafe_is_pickable() {
        let mut rng = rng();

        assert_eq!(
            pick_move(&[FightAiMove::Strafe], None, false, &mut rng),
            Some(FightAiMove::Strafe)
        );
    }

    #[test]
    fn non_attack_move_has_no_steps() {
        let mut rng = rng();

        assert!(expand_fai_move(FightAiMove::Wait, &mut rng).is_empty());
    }

    #[test]
    fn pool_without_executable_moves_yields_no_move() {
        let mut rng = rng();

        assert_eq!(pick_move(&[], None, false, &mut rng), None);
        assert_eq!(
            pick_move(
                &[FightAiMove::Wait, FightAiMove::Turn],
                None,
                false,
                &mut rng
            ),
            None
        );
    }

    #[test]
    fn jump_back_is_only_picked_when_allowed() {
        let mut rng = rng();
        let pool = [FightAiMove::Attack, FightAiMove::JumpBack];

        for _ in 0..16 {
            assert_eq!(
                pick_move(&pool, None, false, &mut rng),
                Some(FightAiMove::Attack)
            );
        }

        let mut attacks = 0;
        let mut jump_backs = 0;
        for _ in 0..64 {
            match pick_move(&pool, None, true, &mut rng) {
                Some(FightAiMove::Attack) => attacks += 1,
                Some(FightAiMove::JumpBack) => jump_backs += 1,
                other => panic!("unexpected move {other:?}"),
            }
        }
        assert!(attacks > 0 && jump_backs > 0);
    }

    #[test]
    fn jump_back_pool_without_range_is_a_no_op() {
        let mut rng = rng();

        assert_eq!(
            pick_move(&[FightAiMove::JumpBack], None, false, &mut rng),
            None
        );
        assert_eq!(
            pick_move(&[FightAiMove::JumpBack], None, true, &mut rng),
            Some(FightAiMove::JumpBack)
        );
    }

    #[test]
    fn jump_back_and_attack_alternate() {
        let mut rng = rng();
        let pool = [FightAiMove::Attack, FightAiMove::JumpBack];

        for _ in 0..16 {
            assert_eq!(
                pick_move(&pool, Some(FightAiMove::Attack), true, &mut rng),
                Some(FightAiMove::JumpBack)
            );
            assert_eq!(
                pick_move(&pool, Some(FightAiMove::JumpBack), true, &mut rng),
                Some(FightAiMove::Attack)
            );
        }
    }

    #[test]
    fn previous_move_is_avoided_when_possible() {
        let mut rng = rng();
        let pool = [FightAiMove::Attack, FightAiMove::FrontAttack];

        for _ in 0..16 {
            assert_eq!(
                pick_move(&pool, Some(FightAiMove::Attack), false, &mut rng),
                Some(FightAiMove::FrontAttack)
            );
        }
    }

    #[test]
    fn single_attack_move_may_repeat() {
        let mut rng = rng();

        assert_eq!(
            pick_move(
                &[FightAiMove::Attack],
                Some(FightAiMove::Attack),
                false,
                &mut rng
            ),
            Some(FightAiMove::Attack)
        );
    }

    #[test]
    fn reaction_pool_requires_an_executable_move() {
        assert!(reaction_available(&[FightAiMove::Parade], false));
        assert!(reaction_available(&[FightAiMove::Strafe], false));
        assert!(!reaction_available(&[FightAiMove::JumpBack], false));
        assert!(reaction_available(&[FightAiMove::JumpBack], true));
    }

    #[test]
    fn interrupted_step_advances_a_multi_step_trace() {
        let mut action = AttackAction::new(Entity::PLACEHOLDER);
        action
            .steps
            .push_back(CombatStep::Swing(MeleeAttackKind::Left));
        action
            .steps
            .push_back(CombatStep::Swing(MeleeAttackKind::Right));
        let fight_ai = FightAiResource::default();

        skip_interrupted_step(
            &mut action,
            InstanceId::first(),
            Entity::PLACEHOLDER,
            &fight_ai,
            0,
            false,
        );

        assert_eq!(
            action.steps.front(),
            Some(&CombatStep::Swing(MeleeAttackKind::Right))
        );
    }

    #[test]
    fn interrupted_single_step_picks_a_new_move() {
        let mut action = AttackAction::new(Entity::PLACEHOLDER);
        action
            .steps
            .push_back(CombatStep::Swing(MeleeAttackKind::Left));
        let fight_ai = FightAiResource(FightAiTables::new(
            vec![vec![FightAiMove::Attack]],
            Vec::new(),
        ));

        skip_interrupted_step(
            &mut action,
            InstanceId::first(),
            Entity::PLACEHOLDER,
            &fight_ai,
            0,
            false,
        );

        assert_eq!(
            action.steps.front(),
            Some(&CombatStep::Swing(MeleeAttackKind::Default))
        );
        assert_eq!(action.last_move, Some(FightAiMove::Attack));
    }
}
