use std::sync::PoisonError;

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
#[derive(Component, Clone)]
pub struct NpcEquippedWeapon {
    pub melee: Option<ItemHandle>,
    pub ranged: Option<ItemHandle>,
}

impl NpcEquippedWeapon {
    /// Class of the equipped melee weapon, `None` when there is none.
    pub fn melee_class(&self) -> Option<WeaponClass> {
        let typed = self
            .melee
            .as_ref()?
            .typed()
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        WeaponClass::from_item_flags(typed.flags)
    }
}

impl PartialEq for NpcEquippedWeapon {
    fn eq(&self, other: &Self) -> bool {
        self.melee.as_ref().map(ItemHandle::instance_id)
            == other.melee.as_ref().map(ItemHandle::instance_id)
            && self.ranged.as_ref().map(ItemHandle::instance_id)
                == other.ranged.as_ref().map(ItemHandle::instance_id)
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
    gothic_scripts: Res<ScriptResource>,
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
            &gothic_scripts,
            &vfs,
            &mut handles,
            &asset_server,
            entity,
            slots,
            attachments,
            equipped
                .and_then(|equipped| equipped.melee.as_ref())
                .map(ItemHandle::instance_id),
            equipped
                .and_then(|equipped| equipped.ranged.as_ref())
                .map(ItemHandle::instance_id),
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
    gothic_scripts: &ScriptResource,
    vfs: &ZenginVfs,
    handles: &mut CachedAssetHandles,
    asset_server: &Res<AssetServer>,
    entity: Entity,
    slots: &NpcWeaponSlots,
    attachments: Option<Mut<'_, NpcAttachments>>,
    melee_item: Option<InstanceId>,
    ranged_item: Option<InstanceId>,
    mode: WeaponMode,
) {
    // Work on a plain copy, written back at the end, so the component does not
    // need to exist yet
    let mut tracked = attachments.as_deref().cloned().unwrap_or_default();

    // Bow and crossbow share the equipped ranged item; both `ZS_` slots exist
    // on humanoid models, so the kind is resolved from the item's symbol name,
    // not from the slot the model provides
    let ranged_kind = ranged_item
        .and_then(|item| {
            let mut script = gothic_scripts.lock();
            script.get_name_by_id(item.value())
        })
        .map(|name| name.to_lowercase())
        .and_then(|name| WeaponKind::from_symbol_name(&name))
        .filter(|kind| *kind != WeaponKind::Melee)
        .unwrap_or(WeaponKind::Bow);

    for (kind, item, attachment) in [
        (WeaponKind::Melee, melee_item, &mut tracked.melee),
        (ranged_kind, ranged_item, &mut tracked.ranged),
    ] {
        let drawn = match kind {
            WeaponKind::Melee => mode == WeaponMode::Melee,
            WeaponKind::Bow | WeaponKind::Crossbow => mode == WeaponMode::Ranged,
        };
        let target_slot = slots
            .slot_for(kind, drawn)
            .filter(|slot| entities.contains(*slot));
        update_attachment(
            commands,
            entities,
            attachment,
            item,
            target_slot,
            gothic_scripts,
            vfs,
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
    target_slot: Option<Entity>,
    gothic_scripts: &ScriptResource,
    vfs: &ZenginVfs,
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

    let Some(path) = item_model_path(gothic_scripts, vfs, item) else {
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
