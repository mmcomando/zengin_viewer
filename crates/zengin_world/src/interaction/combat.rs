//! Combat damage: melee swing hits, shared damage application and npc death
//! handling. The ranged counterpart lives in [`super::ranged`].

use std::collections::HashSet;

use bevy::prelude::*;

use super::selection::{Selection, SelectionKind};
use crate::AnimationController;
use crate::PlayerCharacter;
use crate::SpawnFromSavedObject;
use crate::animation::{AnimationState, AnimationTriggers, animation_ident_from_path};
use crate::gameplay::objects::NpcModel;
use crate::gui::GameLog;
use crate::instance_index::InstanceIndex;
use crate::messages::ScriptNpcDeath;
use crate::npc_actions::ExecutingActionMarker;
use crate::npc_actions::attack::{AttackAction, FOCUS_ANGLE_COS};
use crate::npc_flow::NpcFlowRegistry;
use crate::npc_routines::NpcPath;
use crate::npc_routines::{
    AnimationFiles, NpcEquippedWeapon, NpcLookAt, NpcOverlay, NpcWeaponMode,
};
use crate::resources::CachedAssetHandles;
use crate::save::format::SavedObjectBuilder;
use crate::sim_bridge::{SimConnection, SimEffects};
use zengin_protocol::AttackKind;
use zengin_protocol::InstanceId;
use zengin_protocol::WeaponMode;

use crate::sim_port::{NpcPortEvent, SimPort, SimRequest};
use crate::{
    GameNpc, NpcCorpseMarker, NpcKnockoutDeathMarker, NpcUnconsciousMarker, VisibilityRefresh,
    is_parade_animation,
};
use crate::{NpcHitReaction, npc_actions::FinishingMoveAction, play_hit_reaction};
use dev_util::perf_debug;
use zengin_protocol::{DamageOutcome, HitEvent, SimControl, SimEffect};

/// Query data of the npc state needed to apply hits and deaths.
/// Shared with the ranged hit system in [`super::ranged`].
pub type NpcHitQueryData = (
    &'static GameNpc,
    &'static GlobalTransform,
    &'static NpcModel,
    Option<&'static NpcOverlay>,
    Option<&'static mut AnimationController>,
    Option<&'static NpcHitReaction>,
    Option<&'static AnimationState>,
    Has<NpcUnconsciousMarker>,
    Has<FinishingMoveAction>,
    Has<PlayerCharacter>,
);

/// Query data of an npc entity on death.
type NpcDeathQueryData = (
    Option<&'static GameNpc>,
    Option<&'static NpcEquippedWeapon>,
    Option<&'static NpcWeaponMode>,
);

/// An npc died (hitpoints reached 0): its inventory stays on the corpse and the
/// drawn weapon drops on the ground.
#[derive(Message)]
pub struct NpcDied {
    pub entity: Entity,
    pub instance_id: InstanceId,
    /// Instance that dealt the killing hit, `None` for a script driven death
    /// without a last hitter.
    pub killer: Option<InstanceId>,
    /// Position where the dropped weapon is placed.
    pub position: Vec3,
    /// The npc died while knocked out, so the corpse plays the wounded death.
    pub from_knockout: bool,
}

/// Horizontal distance within which an npc swing can connect. Slightly larger
/// than the attack range so a target stepping back mid-swing is still hit.
const MELEE_HIT_RANGE: f32 = 2.5;

/// Melee swing impact: written by the animation sequencer when the attack
/// swing animation of an entity crosses its optimal frame (see
/// `AutoAnimSequencer`), the counterpart of the ranged `ArrowShot`.
#[derive(Message, Debug)]
pub struct MeleeHit {
    /// Animation model entity of the attacker, player or npc.
    pub shooter: Entity,
}

/// Applies the melee swing damage to the currently selected npc when a
/// [`MeleeHit`] arrives. A swing without a selected npc hits nothing. The npc
/// dies when its hitpoints reach 0.
pub fn melee_swing_hit(
    mut hits: MessageReader<MeleeHit>,
    selection: Res<Selection>,
    mut npcs: Query<NpcHitQueryData, Without<PlayerCharacter>>,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
    attacker_tr: Query<&GlobalTransform>,
    triggers: Res<AnimationTriggers>,
    port: Res<SimPort>,
) {
    let _perf = perf_debug!();
    for hit in hits.read() {
        // Npc swings are handled by `npc_melee_swing_hit`.
        if !player_npc.contains(hit.shooter) {
            continue;
        }
        if selection.kind != Some(SelectionKind::Npc) {
            continue;
        }
        let Some(target) = selection.target else {
            continue;
        };
        let Ok((npc, global_tr, _, _, controller, _, state, .., is_player)) = npcs.get_mut(target)
        else {
            continue;
        };
        if let Ok(attacker_tr) = attacker_tr.get(hit.shooter)
            && is_parrying(controller.as_deref(), state, &triggers)
            && faces(attacker_tr.translation(), global_tr)
        {
            dev_util::test_log!("Npc({}) blocked the melee hit", npc.instance_id().value());
            continue;
        }
        let Ok(player_npc) = player_npc.single() else {
            continue;
        };
        port.send(SimRequest::ForwardDamage(HitEvent {
            target: npc.instance_id(),
            shooter: player_npc.instance_id(),
            attack: AttackKind::Melee,
            is_player,
            position: global_tr.translation(),
            damage: None,
        }));
    }
}

/// Applies a melee hit of an npc to the target of its running `AttackAction`.
/// The player's hitpoints are floored at one, it never dies.
#[allow(clippy::too_many_arguments, clippy::cognitive_complexity)]
pub fn npc_melee_swing_hit(
    mut hits: MessageReader<MeleeHit>,
    shooters: Query<(&GameNpc, &GlobalTransform, &AttackAction), Without<PlayerCharacter>>,
    mut targets: Query<NpcHitQueryData>,
    transforms: Query<&GlobalTransform>,
    triggers: Res<AnimationTriggers>,
    port: Res<SimPort>,
) {
    let _perf = perf_debug!();
    for hit in hits.read() {
        let Ok((npc, npc_tr, attack)) = shooters.get(hit.shooter) else {
            // Player swings are handled by `melee_swing_hit`.
            continue;
        };
        let attacker_id = npc.instance_id();
        let target_entity = attack.target;
        let Ok(target_tr) = transforms.get(target_entity) else {
            warn!(
                "Npc({}) melee hit ignored: attack target has no transform",
                attacker_id.value()
            );
            continue;
        };
        let distance = (target_tr.translation() - npc_tr.translation())
            .with_y(0.0)
            .length();
        if distance > MELEE_HIT_RANGE {
            warn!(
                "Npc({}) swing missed its target at {distance:.2}m (> {MELEE_HIT_RANGE}m)",
                attacker_id.value()
            );
            continue;
        }

        let Ok((target_npc, target_gt, _, _, controller, _, state, .., is_player)) =
            targets.get_mut(target_entity)
        else {
            warn!(
                "Npc({}) melee hit ignored: target is not a damageable entity",
                attacker_id.value()
            );
            continue;
        };
        if is_parrying(controller.as_deref(), state, &triggers)
            && faces(npc_tr.translation(), target_gt)
        {
            dev_util::test_log!(
                "Npc({}) blocked the melee hit",
                target_npc.instance_id().value()
            );
            continue;
        }
        port.send(SimRequest::ForwardDamage(HitEvent {
            target: target_npc.instance_id(),
            shooter: attacker_id,
            attack: AttackKind::Melee,
            is_player,
            position: target_gt.translation(),
            damage: None,
        }));
    }
}

/// Applies the sim damage result to the ECS: log, hit reaction and death.
#[allow(clippy::too_many_arguments)]
pub fn apply_damage_outcome(
    mut effects: MessageReader<SimEffects>,
    index: Res<InstanceIndex>,
    flows: Option<Res<NpcFlowRegistry>>,
    mut commands: Commands,
    mut targets: Query<NpcHitQueryData>,
    files: Res<AnimationFiles>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    mut game_log: ResMut<GameLog>,
    mut npc_died: MessageWriter<NpcDied>,
    port: Res<SimPort>,
    equipment: Query<(&NpcEquippedWeapon, Option<&NpcWeaponMode>)>,
    mut weapon_drops: MessageWriter<NpcWeaponDrop>,
) {
    let _perf = perf_debug!();
    for effect in effects.read().flat_map(|batch| batch.0.iter()) {
        let SimEffect::ApplyDamage(message) = effect else {
            continue;
        };
        apply_damage_outcome_one(
            message,
            &index,
            flows.as_deref(),
            &mut commands,
            &mut targets,
            &files,
            &mut handles,
            &asset_server,
            &mut game_log,
            &mut npc_died,
            &port,
            &equipment,
            &mut weapon_drops,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_damage_outcome_one(
    message: &DamageOutcome,
    index: &InstanceIndex,
    flows: Option<&NpcFlowRegistry>,
    commands: &mut Commands,
    targets: &mut Query<NpcHitQueryData>,
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
    game_log: &mut GameLog,
    npc_died: &mut MessageWriter<NpcDied>,
    port: &SimPort,
    equipment: &Query<(&NpcEquippedWeapon, Option<&NpcWeaponMode>)>,
    weapon_drops: &mut MessageWriter<NpcWeaponDrop>,
) {
    if message.is_player {
        game_log.add(format!("Took {} damage", message.damage));
    } else if message.shooter_is_player {
        game_log.add(format!("Dealt {} damage", message.damage));
    }
    let target_entity = flows
        .and_then(|flows| flows.entity(message.target))
        .or_else(|| index.npcs(message.target).first().copied());
    let Some(target_entity) = target_entity else {
        return;
    };
    let mut was_unconscious = false;
    if let Ok((_, _, model, overlay, controller, reaction, _, unconscious, finishing, player)) =
        targets.get_mut(target_entity)
    {
        was_unconscious = unconscious;
        let (weapon_mode, melee_class) = equipment
            .get(target_entity)
            .map_or((None, None), |(equipped, mode)| {
                (mode.map(|mode| mode.0), equipped.melee_class())
            });
        play_hit_reaction(
            commands,
            target_entity,
            model,
            overlay,
            controller,
            reaction,
            files,
            handles,
            asset_server,
            finishing,
            player,
            weapon_mode,
            melee_class,
        );
        if finishing {
            // The hit cancels the finishing move: its victim is already dead,
            // and leaving the marker would block the attacker's input.
            commands
                .entity(target_entity)
                .remove::<ExecutingActionMarker>();
        }
    }
    if !message.is_player && message.knocked_out {
        // Mark the entity now, so the hit reaction end does not restore the
        // pre-hit pose before the script state sync adds the marker.
        commands.entity(target_entity).insert(NpcUnconsciousMarker);
        let killer = Some(message.shooter);
        if flows.is_some_and(|flows| flows.contains(message.target)) {
            port.send(SimRequest::SendNpcEvent {
                instance: message.target,
                event: NpcPortEvent::KnockedOut { killer },
            });
        } else {
            port.send(SimRequest::KnockOut {
                instance: message.target,
                killer,
            });
        }
        let dropped = equipment
            .get(target_entity)
            .ok()
            .and_then(|(equipped, mode)| dropped_weapon(Some(equipped), mode));
        weapon_drops.write(NpcWeaponDrop {
            npc_id: message.target,
            position: message.position,
            dropped_weapon: dropped,
        });
        return;
    }
    if !message.is_player && message.hitpoints <= 0 {
        npc_died.write(NpcDied {
            entity: target_entity,
            instance_id: message.target,
            killer: Some(message.shooter),
            position: message.position,
            from_knockout: was_unconscious,
        });
    }
}

/// Whether the victim is in a parry pose and inside its block window.
fn is_parrying(
    controller: Option<&AnimationController>,
    state: Option<&AnimationState>,
    triggers: &AnimationTriggers,
) -> bool {
    let (Some(controller), Some(state)) = (controller, state) else {
        return false;
    };
    if !is_parade_animation(controller.current()) {
        return false;
    }
    let Some(path) = Handle::path(controller.current()) else {
        return false;
    };
    let Some((scheme, animation)) = animation_ident_from_path(path.path()) else {
        return false;
    };
    triggers
        .timeline(scheme, animation)
        .is_some_and(|timeline| timeline.contains_frame(state.progress_frames()))
}

/// Whether the defender's model faces the attacker.
fn faces(attacker_position: Vec3, defender: &GlobalTransform) -> bool {
    let to_attacker = (attacker_position - defender.translation()).with_y(0.0);
    let facing = defender.back().with_y(0.0);
    facing.dot(to_attacker.normalize_or_zero()) >= FOCUS_ANGLE_COS
}

/// Removes the drawn weapon from the dead npc's inventory and queues it on the
/// ground as a pickable item.
fn drop_drawn_weapon(
    connection: &SimConnection,
    spawn_items: &mut MessageWriter<SpawnFromSavedObject>,
    npc_id: InstanceId,
    item: InstanceId,
    position: Vec3,
) {
    if connection
        .send_control(SimControl::RemoveInventory {
            instance: npc_id,
            item,
            count: 1,
        })
        .is_err()
    {
        warn!(
            "sim control stream is closed, dropped weapon item({}) of npc({}) not removed",
            item.value(),
            npc_id.value()
        );
    }
    spawn_items.write(SpawnFromSavedObject {
        object: SavedObjectBuilder::new(Transform::from_translation(position))
            .item(item)
            .build(),
        residency: None,
    });
}

/// A drawn weapon that should be dropped on the ground (death or knockout).
/// The remaining jobs consume it in later systems.
#[derive(Message)]
pub struct NpcWeaponDrop {
    pub npc_id: InstanceId,
    pub position: Vec3,
    pub dropped_weapon: Option<InstanceId>,
}

/// Drops the npc's currently drawn weapon from its inventory and spawns it on
/// the ground. Sheathed weapons stay in the inventory.
fn dropped_weapon(
    equipped: Option<&NpcEquippedWeapon>,
    weapon_mode: Option<&NpcWeaponMode>,
) -> Option<InstanceId> {
    match weapon_mode.map_or(WeaponMode::Fists, |mode| mode.0) {
        WeaponMode::Melee => equipped
            .and_then(|equipped| equipped.melee)
            .map(crate::ItemObjectId::instance),
        WeaponMode::Ranged => equipped
            .and_then(|equipped| equipped.ranged)
            .map(crate::ItemObjectId::instance),
        WeaponMode::Fists => None,
    }
}

/// Handles npc death: runs the script death state, clears the corpse's
/// equipment and marks the entity as a corpse. Dropping the drawn weapon is a
/// separate job fed by [`NpcWeaponDrop`].
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
/// Forwards script driven deaths (`Npc_ChangeAttribute` reaching zero hitpoints)
/// into the regular death flow.
pub fn script_npc_deaths(
    port: Res<SimPort>,
    index: Res<InstanceIndex>,
    mut deaths_in: MessageReader<ScriptNpcDeath>,
    transforms: Query<&GlobalTransform>,
    mut deaths: MessageWriter<NpcDied>,
) {
    let _perf = perf_debug!();
    for death in deaths_in.read() {
        let instance_id = death.instance_id;
        let killer = death.killer;
        let Some(&entity) = index.npcs(instance_id).first() else {
            port.send(SimRequest::FinishDeath {
                instance: instance_id,
                killer,
            });
            info!("Npc({}) died without an entity", instance_id.value());
            continue;
        };
        let position = transforms
            .get(entity)
            .map_or(Vec3::ZERO, |transform| transform.translation());
        deaths.write(NpcDied {
            entity,
            instance_id,
            killer,
            position,
            from_knockout: death.knocked_out,
        });
    }
}

pub fn handle_npc_death(
    mut deaths: MessageReader<NpcDied>,
    mut resolved: MessageWriter<NpcWeaponDrop>,
    mut visibility: MessageWriter<VisibilityRefresh>,
    mut selection: ResMut<Selection>,
    port: Res<SimPort>,
    flows: Option<Res<NpcFlowRegistry>>,
    mut commands: Commands,
    mut handled: Local<HashSet<InstanceId>>,
    mut npcs: Query<NpcDeathQueryData, (Without<PlayerCharacter>, Without<NpcCorpseMarker>)>,
) {
    let perf = perf_debug!();
    handled.clear();
    for death in deaths.read() {
        perf.increment_tag("deaths", 1);
        let Ok((npc, equipped, weapon_mode)) = npcs.get_mut(death.entity) else {
            perf.increment_tag("missing_entity", 1);
            continue;
        };
        let npc_id = npc.map_or(death.instance_id, |npc| npc.instance_id());
        // Several hits can land on the same frame; the corpse marker skips npcs
        // handled in an earlier frame and this set skips duplicates within the
        // current message batch.
        if !handled.insert(npc_id) {
            perf.increment_tag("already_dead", 1);
            continue;
        }
        // Run the script death state while the npc still has a position, then
        // clear it: script liveness checks read both flags.
        let killer = death.killer;
        if flows.as_ref().is_some_and(|flows| flows.contains(npc_id)) {
            port.send(SimRequest::SendNpcEvent {
                instance: npc_id,
                event: NpcPortEvent::Died { killer },
            });
        } else {
            // No active visual to own the flow, run the state directly.
            port.send(SimRequest::FinishDeath {
                instance: npc_id,
                killer,
            });
        }
        visibility.write(VisibilityRefresh);
        let position = death.position;
        // Only the drawn weapon drops on the ground; sheathed weapons stay in
        // the corpse inventory.
        let dropped = dropped_weapon(equipped, weapon_mode);

        perf.increment_tag("handled", 1);
        resolved.write(NpcWeaponDrop {
            npc_id,
            position,
            dropped_weapon: dropped,
        });

        // The corpse stays in the world and keeps a death animation, but its
        // AI must not resume. `ExecutingActionMarker` removal also drops the
        // action components through the observer.
        commands
            .entity(death.entity)
            .insert(NpcCorpseMarker)
            .remove::<(
                NpcPath,
                ExecutingActionMarker,
                NpcHitReaction,
                NpcEquippedWeapon,
                NpcWeaponMode,
                NpcUnconsciousMarker,
                NpcLookAt,
            )>();
        if death.from_knockout {
            commands.entity(death.entity).insert(NpcKnockoutDeathMarker);
        }
        if selection.target == Some(death.entity) {
            selection.target = None;
            selection.kind = None;
            selection.name.clear();
        }
    }
}

/// Drops drawn weapons queued by deaths and knockouts.
pub fn drop_npc_weapon(
    connection: Res<SimConnection>,
    mut resolved: MessageReader<NpcWeaponDrop>,
    mut spawn_items: MessageWriter<SpawnFromSavedObject>,
) {
    let _perf = perf_debug!();
    for death in resolved.read() {
        let Some(item) = death.dropped_weapon else {
            continue;
        };
        drop_drawn_weapon(
            &connection,
            &mut spawn_items,
            death.npc_id,
            item,
            death.position,
        );
    }
}
