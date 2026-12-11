//! Npc weapons: weapon mode idle switch and weapon mesh attachment.

use bevy::ecs::entity::Entities;
use bevy::prelude::*;

use crate::PlayerCharacter;
use crate::ZenginVfs;
use crate::common::{choose_animation_scheme, get_animation_path};
use crate::gameplay::objects::NpcModel;
use crate::loaders::asset_paths::mesh_model_path;
use crate::npc_actions::NpcItemUse;
use crate::npc_routines::overlay::{AnimationFiles, NpcOverlay};
use crate::npc_routines::routines::has_animation;
use crate::resources::{CachedAssetHandles, ZenGinModelComponent};
use crate::world_spawn::ItemTypeVisuals;
use crate::{AnimationController, AnimationTriggers};
use crate::{AutoAnimSequencer, GameMob, NpcMobUse};
use dev_util::perf_debug;
use zengin_protocol::InstanceId;
use zengin_protocol::{WeaponClass, WeaponKind, WeaponMode};

mod attachments;
mod held_items;

pub use attachments::{NpcEquippedWeapon, update_npc_attachments};
pub use held_items::{update_npc_item_use_items, update_npc_mob_use_items};

/// Weapon mode of the npc (`Npc_SetToFightMode`/`SetToFistMode`/weapon AI),
/// maintained by the script bridge.
#[derive(Debug, Clone, Copy, Component)]
pub struct NpcWeaponMode(pub WeaponMode);

/// Switches the idle animation of an npc when its weapon mode changes or is
/// cleared (sheathed). Drawn melee uses the armed idle `S_1HRUN`, otherwise the
/// scheme standing idle. Also applies once when the visual (animation
/// controller) appears. Only handles passive npcs (`desired` is unset); the
/// animation sequencer drives the draw transition for active ones. The player
/// is excluded: its idle is handled by the human animation sequencer.
#[allow(clippy::type_complexity)]
pub fn apply_weapon_mode(
    files: Res<AnimationFiles>,
    mut handles: ResMut<CachedAssetHandles>,
    asset_server: Res<AssetServer>,
    mut npcs: Query<
        (
            &NpcModel,
            Option<&NpcOverlay>,
            Option<Ref<NpcWeaponMode>>,
            &mut AnimationController,
            Option<&AutoAnimSequencer>,
        ),
        Without<PlayerCharacter>,
    >,
    mut removed: RemovedComponents<NpcWeaponMode>,
) {
    let _perf = perf_debug!();
    for (model, overlay, weapon_mode, mut controller, sequencer) in &mut npcs {
        if sequencer.is_some_and(|sequencer| sequencer.desired.is_some()) {
            continue;
        }
        let changed = weapon_mode.as_ref().is_some_and(|mode| mode.is_changed());
        if !changed && !controller.is_added() {
            continue;
        }
        apply_weapon_mode_idle(
            model,
            overlay,
            weapon_mode.as_ref().map(|mode| mode.0),
            &mut controller,
            &files,
            &mut handles,
            &asset_server,
        );
    }
    for entity in removed.read() {
        let Ok((model, overlay, weapon_mode, mut controller, sequencer)) = npcs.get_mut(entity)
        else {
            continue;
        };
        if sequencer.is_some_and(|sequencer| sequencer.desired.is_some()) {
            continue;
        }
        // Re-inserted in the same frame, the changed pass above already ran.
        if weapon_mode.is_some() {
            continue;
        }
        apply_weapon_mode_idle(
            model,
            overlay,
            None,
            &mut controller,
            &files,
            &mut handles,
            &asset_server,
        );
    }
}

/// Queues the idle animation matching the npc weapon mode, the standing idle
/// when no fight mode is active.
fn apply_weapon_mode_idle(
    model: &NpcModel,
    overlay: Option<&NpcOverlay>,
    weapon_mode: Option<WeaponMode>,
    controller: &mut AnimationController,
    files: &AnimationFiles,
    handles: &mut CachedAssetHandles,
    asset_server: &AssetServer,
) {
    let Some(scheme) = model.animation_scheme.as_deref() else {
        return;
    };
    let animation = match weapon_mode.unwrap_or(WeaponMode::Fists) {
        WeaponMode::Melee => armed_idle(model, overlay, files, "S_1HRUN"),
        // Approximation: both ranged kinds use the bow idle, a per-kind
        // scheme choice needs the weapon kind, not only the mode
        WeaponMode::Ranged => armed_idle(model, overlay, files, "S_BOWRUN"),
        WeaponMode::Fists => model.stand_animation.clone(),
    };
    // No resolved standing idle, keep the current animation
    let Some(animation) = animation else {
        return;
    };
    let overlay = overlay.and_then(|overlay| overlay.0.as_deref());
    let scheme = choose_animation_scheme(scheme, overlay, &animation, &files.0);
    let path = get_animation_path(scheme, &animation);
    controller.queue_next(handles.get_animation_handle(asset_server, &path), true);
}

/// Armed idle for the scheme when the archive has it (`S_1HRUN`, `S_BOWRUN`), the
/// scheme standing idle otherwise. Many creatures have no armed idle of their
/// own (e.g. `GOBBO` has no `S_1HRUN`), so the missing file is not requested.
fn armed_idle(
    model: &NpcModel,
    overlay: Option<&NpcOverlay>,
    files: &AnimationFiles,
    armed: &str,
) -> Option<String> {
    if has_animation(model, overlay, files, armed) {
        return Some(armed.to_string());
    }
    model.stand_animation.clone()
}

/// Engine weapon slot nodes of an npc model. Melee weapons sheathe at
/// `sword`/`longsword` (hip), ranged at `bow`/`crossbow` (back); drawn weapons
/// go to the hands (bow in the left hand, everything else in the right).
#[derive(Component, Default)]
pub struct NpcWeaponSlots {
    pub hand: Option<Entity>,
    pub left_hand: Option<Entity>,
    pub sword: Option<Entity>,
    pub longsword: Option<Entity>,
    pub bow: Option<Entity>,
    pub crossbow: Option<Entity>,
}

impl NpcWeaponSlots {
    /// Slot a weapon of `kind` attaches to when `drawn`, `None` when the model
    /// has no matching node.
    fn slot_for(&self, kind: WeaponKind, drawn: bool) -> Option<Entity> {
        match (kind, drawn) {
            (WeaponKind::Melee | WeaponKind::Crossbow, true) => self.hand,
            (WeaponKind::Melee, false) => self.sword.or(self.longsword),
            (WeaponKind::Bow, true) => self.left_hand,
            (WeaponKind::Bow, false) => self.bow,
            (WeaponKind::Crossbow, false) => self.crossbow,
        }
    }

    /// Slot entity by its skeleton node name, e.g. `ZS_RIGHTHAND`. Unknown
    /// names (mob slots like `ZS_SLOT`) resolve to `None`.
    fn slot_by_name(&self, name: &str) -> Option<Entity> {
        match name.to_uppercase().as_str() {
            "ZS_RIGHTHAND" => self.hand,
            "ZS_LEFTHAND" => self.left_hand,
            "ZS_SWORD" => self.sword,
            "ZS_LONGSWORD" => self.longsword,
            "ZS_BOW" => self.bow,
            "ZS_CROSSBOW" => self.crossbow,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn model(scheme: &str, stand: &str) -> NpcModel {
        NpcModel {
            animation_scheme: Some(scheme.to_string()),
            stand_animation: Some(stand.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn armed_idle_is_used_when_the_scheme_has_it() {
        let files = AnimationFiles(HashSet::from(["HUMANS-S_1H.MAN".to_string()]));

        let idle = armed_idle(&model("HUMANS", "S_RUN"), None, &files, "S_1H");

        assert_eq!(idle.as_deref(), Some("S_1H"));
    }

    #[test]
    fn missing_armed_idle_falls_back_to_the_standing_idle() {
        let files = AnimationFiles(HashSet::from(["GOBBO-S_FISTRUN.MAN".to_string()]));

        let idle = armed_idle(&model("GOBBO", "S_FISTRUN"), None, &files, "S_1H");

        assert_eq!(idle.as_deref(), Some("S_FISTRUN"));
    }
}
