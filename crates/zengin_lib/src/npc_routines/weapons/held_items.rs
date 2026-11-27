use super::*;

use super::attachments::{NpcAttachment, detach_attachment, update_attachment};

/// Items held in the npc's hands while it uses a mob: the mob's `useWithItem`
/// and items created by the mob-use animation events, managed by
/// [`update_npc_mob_use_items`].
#[derive(Component, Default, Clone, PartialEq)]
pub struct NpcMobUseItems {
    pub items: Vec<NpcAttachment>,
}

/// Item held in the npc's hand during an `AI_UseItemToState` pose, managed by
/// [`update_npc_item_use_items`].
#[derive(Component, Default, Clone, PartialEq)]
pub struct NpcItemUseItems {
    pub items: Vec<NpcAttachment>,
}

/// One item the mob-use transition places into a skeleton slot.
struct HeldItemRequest {
    item: String,
    slot: String,
}

/// Keeps the items the current mob use places into the npc's hands. The events
/// live on the mob-use transition animation (`T_<SCHEME>_S0_2_S<n>`), which the
/// viewer does not play, so they are applied when the npc attaches and dropped
/// when it releases the mob.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_npc_mob_use_items(
    mut commands: Commands,
    gothic_scripts: Res<ScriptResource>,
    vfs: Res<ZenginVfs>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    entities: &Entities,
    triggers: Res<AnimationTriggers>,
    candidates: Query<Entity, Or<(Changed<NpcMobUse>, Changed<NpcWeaponSlots>)>>,
    mut removed: RemovedComponents<NpcMobUse>,
    mobs: Query<&GameMob>,
    mut npcs: Query<(
        &NpcWeaponSlots,
        Option<&NpcMobUse>,
        Option<&mut NpcMobUseItems>,
    )>,
) {
    let _perf = perf_debug!();
    let removed = removed.read();
    for entity in candidates.iter().chain(removed) {
        let Ok((slots, mob_use, tracked)) = npcs.get_mut(entity) else {
            continue;
        };
        let requests = match mob_use {
            Some(mob_use) => mobs
                .get(mob_use.mob)
                .map_or_default(|mob| mob_use_held_items(&triggers, mob, mob_use)),
            None => Vec::new(),
        };
        sync_mob_use_items(
            &mut commands,
            entities,
            &gothic_scripts,
            &vfs,
            &mut handles,
            &asset_server,
            entity,
            slots,
            tracked,
            requests,
        );
    }
}

/// Transition animation whose events place the held items,
/// `T_<SCHEME>[_<POS>]_S0_2_S<n>`.
fn mob_use_transition_name(mob_use: &NpcMobUse) -> String {
    let scheme = mob_use.scheme.as_str().to_uppercase();
    let state = mob_use.state.max(1);
    match mob_use.position_tag.as_deref() {
        Some(tag) => format!("T_{scheme}_{tag}_S0_2_S{state}"),
        None => format!("T_{scheme}_S0_2_S{state}"),
    }
}

/// Items the mob-use transition places into the hands. `ITEM_INSERT` takes the
/// mob's `useWithItem`, `ITEM_CREATE`/`ITEM_EXCHANGE` take the event item.
fn mob_use_held_items(
    triggers: &AnimationTriggers,
    mob: &GameMob,
    mob_use: &NpcMobUse,
) -> Vec<HeldItemRequest> {
    let animation = mob_use_transition_name(mob_use);
    let mut requests: Vec<HeldItemRequest> = Vec::new();
    for event in triggers.item_events(&animation) {
        match event.kind.as_str() {
            "ITEM_INSERT" => {
                if !mob.use_with_item.is_empty() {
                    requests.retain(|request| request.slot != event.slot);
                    requests.push(HeldItemRequest {
                        item: mob.use_with_item.clone(),
                        slot: event.slot.clone(),
                    });
                }
            }
            "ITEM_CREATE" | "ITEM_EXCHANGE" => {
                if !event.item.is_empty() {
                    requests.retain(|request| request.slot != event.slot);
                    requests.push(HeldItemRequest {
                        item: event.item.clone(),
                        slot: event.slot.clone(),
                    });
                }
            }
            "ITEM_REMOVE" | "ITEM_DESTROY" => {
                requests.retain(|request| request.slot != event.slot);
            }
            _ => {}
        }
    }
    requests
}

/// Keeps the item of an active `AI_UseItemToState` pose in the hand slot its
/// entry animation inserts it into. The events live on
/// `T_<SCHEME>_STAND_2_S0`, which is played once; the item stays attached until
/// the pose is released.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_npc_item_use_items(
    mut commands: Commands,
    gothic_scripts: Res<ScriptResource>,
    vfs: Res<ZenginVfs>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    entities: &Entities,
    triggers: Res<AnimationTriggers>,
    candidates: Query<Entity, Or<(Changed<NpcItemUse>, Changed<NpcWeaponSlots>)>>,
    mut removed: RemovedComponents<NpcItemUse>,
    mut npcs: Query<(
        &NpcWeaponSlots,
        Option<&NpcItemUse>,
        Option<&mut NpcItemUseItems>,
    )>,
) {
    let _perf = perf_debug!();
    let removed = removed.read();
    for entity in candidates.iter().chain(removed) {
        let Ok((slots, item_use, tracked)) = npcs.get_mut(entity) else {
            continue;
        };
        let requests = item_use.map_or_else(Vec::new, |item_use| {
            item_use_held_items(&triggers, &gothic_scripts, item_use)
        });
        let previous = tracked.as_deref().cloned();

        let mut desired = Vec::new();
        for (item, slot_name) in requests {
            let Some(slot) = slots
                .slot_by_name(&slot_name)
                .filter(|slot| entities.contains(*slot))
            else {
                debug!(
                    "item use item({}) slot({slot_name}) is not available on the model",
                    item.value()
                );
                continue;
            };
            desired.push((item, slot));
        }

        let updated = NpcItemUseItems {
            items: sync_held_items(
                &mut commands,
                entities,
                &gothic_scripts,
                &vfs,
                &mut handles,
                &asset_server,
                previous
                    .as_ref()
                    .map_or_else(Vec::new, |tracked| tracked.items.clone()),
                desired,
            ),
        };
        if previous.as_ref() != Some(&updated) {
            commands.entity(entity).try_insert(updated);
        }
    }
}

/// Entry animation of an item pose, which carries the item slot events.
fn item_use_entry_name(item_use: &NpcItemUse) -> String {
    format!("T_{}_STAND_2_S0", item_use.scheme.as_str().to_uppercase())
}

/// Items the item-pose entry animation places into the hands. `ITEM_INSERT`
/// takes the used item, `ITEM_CREATE`/`ITEM_EXCHANGE` take the event item.
fn item_use_held_items(
    triggers: &AnimationTriggers,
    gothic_scripts: &ScriptResource,
    item_use: &NpcItemUse,
) -> Vec<(InstanceId, String)> {
    let animation = item_use_entry_name(item_use);
    let mut requests: Vec<(InstanceId, String)> = Vec::new();
    let mut script = gothic_scripts.lock();
    for event in triggers.item_events(&animation) {
        match event.kind.as_str() {
            "ITEM_INSERT" => {
                requests.retain(|(_, slot)| *slot != event.slot);
                requests.push((item_use.item, event.slot.clone()));
            }
            "ITEM_CREATE" | "ITEM_EXCHANGE" => {
                if event.item.is_empty() {
                    continue;
                }
                let Some(item) = script
                    .try_get_symbol_id(&event.item.to_lowercase())
                    .and_then(|symbol| InstanceId::new(symbol.value()))
                else {
                    warn!(
                        "item use item({}) is not declared in the scripts",
                        event.item
                    );
                    continue;
                };
                requests.retain(|(_, slot)| *slot != event.slot);
                requests.push((item, event.slot.clone()));
            }
            "ITEM_REMOVE" | "ITEM_DESTROY" => {
                requests.retain(|(_, slot)| *slot != event.slot);
            }
            _ => {}
        }
    }
    requests
}

/// Syncs the mob-use item children of one npc with the requested items/slots.
#[allow(clippy::too_many_arguments)]
fn sync_mob_use_items(
    commands: &mut Commands,
    entities: &Entities,
    gothic_scripts: &ScriptResource,
    vfs: &ZenginVfs,
    handles: &mut CachedAssetHandles,
    asset_server: &Res<AssetServer>,
    entity: Entity,
    slots: &NpcWeaponSlots,
    tracked: Option<Mut<'_, NpcMobUseItems>>,
    requests: Vec<HeldItemRequest>,
) {
    let previous = tracked.as_deref().cloned();

    // Resolve the requested items to instances and slots
    let mut desired: Vec<(InstanceId, Entity)> = Vec::new();
    {
        let mut script = gothic_scripts.lock();
        for request in requests {
            let Some(slot) = slots
                .slot_by_name(&request.slot)
                .filter(|slot| entities.contains(*slot))
            else {
                debug!(
                    "mob use item({}) slot({}) is not available on the model",
                    request.item, request.slot
                );
                continue;
            };
            let Some(symbol) = script.try_get_symbol_id(&request.item.to_lowercase()) else {
                warn!(
                    "mob use item({}) is not declared in the scripts",
                    request.item
                );
                continue;
            };
            let Some(item) = InstanceId::new(symbol.value()) else {
                continue;
            };
            desired.push((item, slot));
        }
    }

    let updated = NpcMobUseItems {
        items: sync_held_items(
            commands,
            entities,
            gothic_scripts,
            vfs,
            handles,
            asset_server,
            previous
                .as_ref()
                .map_or_else(Vec::new, |tracked| tracked.items.clone()),
            desired,
        ),
    };
    if previous.as_ref() != Some(&updated) {
        commands.entity(entity).try_insert(updated);
    }
}

/// Syncs the held-item attachment children of one npc with the desired
/// `(item, slot)` pairs. Reuses tracked attachments per slot and despawns the
/// rest.
#[allow(clippy::too_many_arguments)]
fn sync_held_items(
    commands: &mut Commands,
    entities: &Entities,
    gothic_scripts: &ScriptResource,
    vfs: &ZenginVfs,
    handles: &mut CachedAssetHandles,
    asset_server: &Res<AssetServer>,
    retained: Vec<NpcAttachment>,
    desired: Vec<(InstanceId, Entity)>,
) -> Vec<NpcAttachment> {
    // Drop children whose slot is no longer requested
    let mut remaining = Vec::new();
    for mut attachment in retained {
        if desired
            .iter()
            .any(|(_, slot)| attachment.slot == Some(*slot))
        {
            remaining.push(attachment);
        } else {
            detach_attachment(commands, entities, &mut attachment);
        }
    }

    // Create or update the requested children
    for (item, slot) in desired {
        let mut attachment = match remaining
            .iter()
            .position(|attachment| attachment.slot == Some(slot))
        {
            Some(index) => remaining.remove(index),
            None => NpcAttachment::default(),
        };
        update_attachment(
            commands,
            entities,
            &mut attachment,
            Some(item),
            Some(slot),
            gothic_scripts,
            vfs,
            handles,
            asset_server,
        );
        remaining.push(attachment);
    }

    remaining.sort_by_key(|attachment| attachment.slot);
    remaining
}
