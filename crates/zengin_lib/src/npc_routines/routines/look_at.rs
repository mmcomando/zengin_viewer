use bevy::prelude::*;

use crate::PlayerCharacter;
use crate::common::face_direction_quat;
use crate::instance_index::InstanceIndex;
use crate::script::state::TurnToNpcChange;
use dev_util::perf_debug;

/// Entity the npc currently looks at (`AI_LookAtNPC`), maintained by the script
/// bridge. Absent when the npc looks at nothing.
#[derive(Component)]
pub struct NpcLookAt(pub Entity);

/// Rotates npcs to face their [`NpcLookAt`] target. The player visual (a child) is
/// skipped on purpose: rotating it would fight the player controller. When the
/// target entity is gone the npc stops looking. The target is maintained by the
/// script bridge.
pub fn apply_look_at(
    mut commands: Commands,
    mut npcs: Query<
        (Entity, &NpcLookAt, &GlobalTransform, &mut Transform),
        Without<PlayerCharacter>,
    >,
    transforms: Query<&GlobalTransform>,
) {
    let _perf = perf_debug!();
    for (entity, look_at, npc_tr, mut tr) in &mut npcs {
        let Ok(target_tr) = transforms.get(look_at.0) else {
            // Target entity was destroyed, stop looking at it
            commands.entity(entity).remove::<NpcLookAt>();
            continue;
        };
        let direction = target_tr.translation() - npc_tr.translation();
        if direction.length_squared() < 1e-4 {
            continue;
        }
        tr.rotation = face_direction_quat(direction);
    }
}

/// Rotates npcs once to face their `AI_TurnToNPC` target, including the player.
pub fn apply_turn_to_npc(
    mut changes: MessageReader<TurnToNpcChange>,
    index: Res<InstanceIndex>,
    mut npcs: Query<(&GlobalTransform, &mut Transform)>,
    targets: Query<&GlobalTransform>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        let Some(target_entity) = index.npcs(change.target).first().copied() else {
            warn!(
                "AI_TurnToNPC target({}) has no entity, npc({})",
                change.target, change.instance_id
            );
            continue;
        };
        let Ok(target) = targets.get(target_entity) else {
            continue;
        };
        for &entity in index.npcs(change.instance_id) {
            let Ok((npc_global, mut tr)) = npcs.get_mut(entity) else {
                continue;
            };
            let direction = target.translation() - npc_global.translation();
            if direction.length_squared() < 1e-4 {
                continue;
            }
            tr.rotation = face_direction_quat(direction);
        }
    }
}
