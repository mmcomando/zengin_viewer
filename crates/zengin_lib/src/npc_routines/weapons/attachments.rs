use super::*;

use crate::ItemHandle;

/// One attachment slot of an npc: the managed child entity and the source
/// values it was last built from.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct NpcAttachment {
    pub entity: Option<Entity>,
    pub item: Option<InstanceId>,
    pub slot: Option<Entity>,
}

/// Equipped weapon visuals of an npc, managed by [`update_npc_attachments`].
#[derive(Component, Default, Clone, PartialEq)]
pub struct NpcAttachments {
    pub melee: NpcAttachment,
    pub ranged: NpcAttachment,
}

/// Marks an attachment visual child entity.
#[derive(Component)]
pub struct NpcAttachmentMarker;

/// Weapons equipped by the npc (`EquipItem`), maintained by the script bridge.
/// A melee and a ranged weapon can be equipped at the same time.
#[derive(Component, Clone, Default)]
pub struct NpcEquippedWeapon {
    pub melee: Option<ItemHandle>,
    pub ranged: Option<ItemHandle>,
    /// Melee class resolved from the equipped item's flags.
    pub melee_class: Option<WeaponClass>,
    /// Ranged kind resolved from the equipped item's symbol name.
    pub ranged_kind: Option<WeaponKind>,
    /// Visual of the equipped melee item, for mesh path resolution.
    pub melee_visual: Option<String>,
    /// Visual of the equipped ranged item, for mesh path resolution.
    pub ranged_visual: Option<String>,
}

impl NpcEquippedWeapon {
    /// Class of the equipped melee weapon, `None` when there is none.
    pub fn melee_class(&self) -> Option<WeaponClass> {
        self.melee_class
    }
}

impl PartialEq for NpcEquippedWeapon {
    fn eq(&self, other: &Self) -> bool {
        self.melee.as_ref().map(ItemHandle::instance_id)
            == other.melee.as_ref().map(ItemHandle::instance_id)
            && self.ranged.as_ref().map(ItemHandle::instance_id)
                == other.ranged.as_ref().map(ItemHandle::instance_id)
            && self.melee_class == other.melee_class
            && self.ranged_kind == other.ranged_kind
            && self.melee_visual == other.melee_visual
            && self.ranged_visual == other.ranged_visual
    }
}

type NpcAttachmentQueryData = (
    &'static NpcWeaponSlots,
    Option<&'static NpcEquippedWeapon>,
    Option<&'static NpcWeaponMode>,
    Option<&'static mut NpcAttachments>,
);

type ChangedWeaponAttachment = Or<(
    Changed<NpcEquippedWeapon>,
    Changed<NpcWeaponMode>,
    Changed<NpcWeaponSlots>,
)>;

/// Keeps a weapon mesh on each npc that has one equipped. Melee sheathes at the
/// hip, ranged on the back; switching to melee/ranged weapon mode moves the
/// weapon to the hand. Reacts to the bridge-synced equipped items and weapon
/// mode, and to the visual (weapon slots) appearing.
#[allow(clippy::too_many_arguments)]
pub fn update_npc_attachments(
    mut commands: Commands,
    vfs: Res<ZenginVfs>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    entities: &Entities,
    candidates: Query<Entity, ChangedWeaponAttachment>,
    mut removed_equipped: RemovedComponents<NpcEquippedWeapon>,
    mut removed_mode: RemovedComponents<NpcWeaponMode>,
    mut npcs: Query<NpcAttachmentQueryData>,
) {
    let _perf = perf_debug!();
    let removed = removed_equipped.read().chain(removed_mode.read());
    for entity in candidates.iter().chain(removed) {
        let Ok((slots, equipped, mode, attachments)) = npcs.get_mut(entity) else {
            continue;
        };
        sync_npc_attachments(
            &mut commands,
            entities,
            &vfs,
            &mut handles,
            &asset_server,
            entity,
            slots,
            attachments,
            equipped.and_then(|equipped| equipped.melee.as_ref()),
            equipped.and_then(|equipped| equipped.ranged.as_ref()),
            equipped.and_then(|equipped| equipped.melee_visual.as_deref()),
            equipped.and_then(|equipped| equipped.ranged_visual.as_deref()),
            equipped.and_then(|equipped| equipped.ranged_kind),
            mode.map_or(WeaponMode::Fists, |mode| mode.0),
        );
    }
}

/// Syncs the melee and ranged attachment children of one npc with the equipped
/// items, the weapon mode and the available skeleton slots.
#[allow(clippy::too_many_arguments)]
fn sync_npc_attachments(
    commands: &mut Commands,
    entities: &Entities,
    vfs: &ZenginVfs,
    handles: &mut CachedAssetHandles,
    asset_server: &Res<AssetServer>,
    entity: Entity,
    slots: &NpcWeaponSlots,
    attachments: Option<Mut<'_, NpcAttachments>>,
    melee_item: Option<&ItemHandle>,
    ranged_item: Option<&ItemHandle>,
    melee_visual: Option<&str>,
    ranged_visual: Option<&str>,
    ranged_kind: Option<WeaponKind>,
    mode: WeaponMode,
) {
    // Work on a plain copy, written back at the end, so the component does not
    // need to exist yet
    let mut tracked = attachments.as_deref().cloned().unwrap_or_default();

    // Bow and crossbow share the equipped ranged item; the kind was resolved
    // from the item's symbol name by the bridge.
    let ranged_kind = ranged_kind.unwrap_or(WeaponKind::Bow);

    for (kind, item, visual, attachment) in [
        (
            WeaponKind::Melee,
            melee_item,
            melee_visual,
            &mut tracked.melee,
        ),
        (ranged_kind, ranged_item, ranged_visual, &mut tracked.ranged),
    ] {
        let drawn = match kind {
            WeaponKind::Melee => mode == WeaponMode::Melee,
            WeaponKind::Bow | WeaponKind::Crossbow => mode == WeaponMode::Ranged,
        };
        let target_slot = slots
            .slot_for(kind, drawn)
            .filter(|slot| entities.contains(*slot));
        let item_id = item.map(ItemHandle::instance_id);
        let model_path = visual.and_then(|visual| mesh_model_path(vfs, visual));
        update_attachment(
            commands,
            entities,
            attachment,
            item_id,
            model_path,
            target_slot,
            handles,
            asset_server,
        );
    }

    if attachments.as_deref() != Some(&tracked) {
        commands.entity(entity).try_insert(tracked);
    }
}

/// Syncs one attachment child with its equipped item and target slot: creates
/// the mesh child when missing or the item changed, moves it between slots and
/// despawns it when nothing is equipped.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_attachment(
    commands: &mut Commands,
    entities: &Entities,
    attachment: &mut NpcAttachment,
    item: Option<InstanceId>,
    model_path: Option<String>,
    target_slot: Option<Entity>,
    handles: &mut CachedAssetHandles,
    asset_server: &Res<AssetServer>,
) {
    let Some(item) = item else {
        detach_attachment(commands, entities, attachment);
        return;
    };

    // The attachment child is despawned with the visual when the npc is far
    let child_alive = attachment
        .entity
        .is_some_and(|child| entities.contains(child));
    // A different equipped item needs a different mesh child
    let item_changed = attachment.item != Some(item);
    let slot_changed = attachment.slot != target_slot;
    if child_alive && !item_changed && !slot_changed {
        return;
    }

    let Some(path) = model_path else {
        // Nothing equipped, or its mesh is unknown
        detach_attachment(commands, entities, attachment);
        return;
    };

    if !child_alive || item_changed {
        // Replace the stale/obsolete attachment child
        if let Some(child) = attachment.entity.filter(|child| entities.contains(*child)) {
            commands.entity(child).despawn();
        }
        let Some(target_slot) = target_slot else {
            // No slot available, only drop the stale child reference
            attachment.entity = None;
            attachment.slot = None;
            return;
        };
        let handle = handles.get_model_handle(asset_server, &path, None);
        let child = commands
            .spawn((
                Visibility::default(),
                ZenGinModelComponent {
                    model_handle: handle,
                    ..default()
                },
                Transform::IDENTITY,
                ChildOf(target_slot),
                NpcAttachmentMarker,
            ))
            .id();
        debug!(
            "attachment item({}) created as child({child:?}) of slot({target_slot:?})",
            item.value()
        );
        *attachment = NpcAttachment {
            entity: Some(child),
            item: Some(item),
            slot: Some(target_slot),
        };
        return;
    }

    attachment.item = Some(item);

    // Move between sheathed and drawn
    if let Some(target_slot) = target_slot
        && attachment.slot != Some(target_slot)
        && let Some(child) = attachment.entity
    {
        debug!(
            "attachment item({:?}) moved to slot({target_slot:?})",
            attachment.item
        );
        commands.entity(child).insert(ChildOf(target_slot));
        attachment.slot = Some(target_slot);
    }
}

/// Despawns the attachment child when it is still alive and clears the tracked
/// state.
pub(super) fn detach_attachment(
    commands: &mut Commands,
    entities: &Entities,
    attachment: &mut NpcAttachment,
) {
    if let Some(child) = attachment.entity.take()
        && entities.contains(child)
    {
        debug!("attachment item({:?}) detached", attachment.item);
        commands.entity(child).despawn();
    }
    attachment.item = None;
    attachment.slot = None;
}
