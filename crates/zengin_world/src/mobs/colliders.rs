use super::positions::MobVisualQuery;
use super::*;
use bevy::ecs::world::EntityWorldMut;

/// Gives a freshly built mob visual a selection collider sized to its model
/// bounds. The collider is a child so it follows the vob transform and is
/// respawned with the visual.
#[allow(clippy::type_complexity)]
pub(super) fn add_mob_selection_colliders(
    mut commands: Commands,
    mobs: Query<
        MobVisualQuery,
        (
            Or<(With<GameMob>, With<GameChest>)>,
            Added<ZenGinModelComponentLoaded>,
        ),
    >,
) {
    let _perf = perf_debug!();
    for (entity, aabb) in &mobs {
        let half = (aabb.max() - aabb.min()) * 0.5;
        let collider = Collider::cuboid(
            half.x.max(MIN_MOB_COLLIDER_HALF_EXTENT),
            half.y.max(MIN_MOB_COLLIDER_HALF_EXTENT),
            half.z.max(MIN_MOB_COLLIDER_HALF_EXTENT),
        );
        let translation = Transform::from_translation(Vec3::from(aabb.center));
        let owner = entity;
        commands
            .entity(entity)
            .queue_silenced(move |mut parent: EntityWorldMut| {
                parent.with_child((
                    collider,
                    CollisionLayers::from_bits(SELECTABLE, 0),
                    HitColliderOwner { owner },
                    translation,
                ));
            });
    }
}
