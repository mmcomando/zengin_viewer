use super::*;

pub(super) type MobVisualQuery = (Entity, &'static Aabb);

/// Fills [`MobPose::positions`] once the vob model asset is loaded.
pub(super) fn extract_mob_positions(
    mut mobs: Query<(
        &mut MobPose,
        &MobBase,
        Option<&ZenGinModelComponent>,
        Option<&MobHiddenModel>,
    )>,
    models: Res<Assets<ZenGinModel>>,
) {
    let _perf = perf_debug!();
    for (mut pose, base, model_component, hidden_model) in &mut mobs {
        if pose.positions.is_some() {
            continue;
        }
        let model_handle = model_component
            .map(|component| &component.model_handle)
            .or_else(|| hidden_model.map(|hidden| &hidden.0));
        let Some(model) = model_handle.and_then(|handle| models.get(handle)) else {
            continue;
        };
        let positions = mob_positions(model);
        pose.rendered_origin = if model.has_skinned_meshes {
            model.root_translation
        } else {
            Vec3::ZERO
        };
        debug!(
            "mob({}) extracted {} attachment point(s)",
            base.focus_name,
            positions.len()
        );
        pose.positions = Some(positions);
    }
}

/// `ZS_POS*` nodes of a mob model with their model-space transforms.
///
/// The hierarchy root translation is a bind-pose offset, not part of the node
/// space the engine positions actors in: the attachment nodes are taken from
/// the raw node chain. The visible mesh cancels the offset too (skinned joints
/// use the raw chain while their bind poses carry it), so keeping it would move
/// the attachment point by the root offset relative to the mesh. For static
/// attachment-only models (the hidden `REPAIR_PLANK`, whose geometry has no
/// texture and is not rendered) it would also lift the actor off the ground by
/// the whole root height.
pub(super) fn mob_positions(model: &ZenGinModel) -> Vec<crate::MobPosition> {
    model
        .node_names
        .iter()
        .zip(&model.final_tr)
        .filter(|(name, _)| name.starts_with("ZS_POS"))
        .map(|(name, transform)| {
            let mut mob_transform = *transform;
            mob_transform.translation -= model.root_translation;
            crate::MobPosition {
                name: name.clone(),
                transform: mob_transform,
            }
        })
        .collect()
}
