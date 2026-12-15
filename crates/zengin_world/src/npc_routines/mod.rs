//! Npc routine driving: waypoint routines, look-at and weapon state changes
//! produced by the script vm, weapon mesh attachment and path following.

pub(crate) mod armor;
pub(crate) mod health;
pub(crate) mod overlay;
pub(crate) mod routines;
pub(crate) mod script_animation;
pub(crate) mod weapons;

use bevy::prelude::*;

use crate::AppState;
use crate::AutoAnimSequencerSet;
use crate::gameplay::game_time::advance_game_time;
use crate::sim_bridge::{ScriptChangesApplied, ScriptOutputFlush};

use crate::npc_actions::WaitAction;
use crate::npc_actions::{
    AttackAction, DodgeAction, FinishingMoveAction, GoToNpcAction, GoToWaypointAction, PrehitNpcs,
    SettleAction, StandUpAction, UseItemStateAction, UseMobAction, advance_dodge_action,
    advance_finishing_move_action, advance_item_use_animations, advance_mob_use_pose,
    advance_npc_attack_swings, apply_item_use_effects, drop_item_pose_for_action,
    end_attack_action, end_dodge_action, end_finishing_move_action, end_goto_action,
    end_goto_npc_action, end_use_mob_action, interrupt_attack_for_prehit, release_mob_use_actions,
    remove_actions_on_marker_removed, run_attack_action, run_goto_action, run_goto_npc_action,
    run_settle_action, run_use_item_state_action, run_use_mob_action, run_wait_action,
    skip_interrupted_attack_step, start_attack_action, start_dodge_action,
    start_finishing_move_action, start_goto_action, start_goto_npc_action, start_stand_up_action,
    start_use_mob_action, sync_npc_item_body_state, update_prehit_npcs, warn_direct_action_removal,
};
use armor::{materialize_armor_visuals, sync_npc_armor_visual};
use routines::{
    NpcRoutineCheckState, apply_look_at, apply_turn_to_npc, move_along_path,
    release_npc_freepoints, restore_routine_stand, sync_script_freepoints,
    update_npc_routine_entries,
};
use script_animation::apply_scripted_animations;
use weapons::{
    apply_weapon_mode, update_npc_attachments, update_npc_item_use_items, update_npc_mob_use_items,
};

pub use armor::{NpcArmorItem, NpcArmorVisual, NpcBodyMarker};
pub use health::NpcHealth;
pub use overlay::overlay_scheme;
pub use overlay::{AnimationAliases, AnimationFiles, NpcOverlay, NpcTalentOverlay, talent_overlay};
pub use routines::{
    NPC_BODY_Y_OFFSET, NpcLookAt, NpcPath, NpcRoutineSchedule, NpcWalkMode, RoutineEntry,
    WayPoints, has_animation, queue_named_animation, queue_root_motion_animation,
    queue_stand_animation, queue_stand_unless_wounded,
};
pub use weapons::{NpcEquippedWeapon, NpcWeaponMode, NpcWeaponSlots};

/// Drives npc routines, actions, look-at and weapon state.
pub struct NpcRoutinesPlugin;

impl Plugin for NpcRoutinesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AnimationFiles>();
        app.init_resource::<AnimationAliases>();
        app.add_systems(Startup, overlay::load_animation_files);
        app.init_resource::<NpcRoutineCheckState>();
        app.init_resource::<PrehitNpcs>();
        app.add_observer(remove_actions_on_marker_removed);
        app.add_systems(
            Update,
            (
                warn_direct_action_removal::<GoToWaypointAction>,
                warn_direct_action_removal::<GoToNpcAction>,
                warn_direct_action_removal::<AttackAction>,
                warn_direct_action_removal::<FinishingMoveAction>,
                warn_direct_action_removal::<UseMobAction>,
                warn_direct_action_removal::<UseItemStateAction>,
                warn_direct_action_removal::<WaitAction>,
                warn_direct_action_removal::<SettleAction>,
                warn_direct_action_removal::<StandUpAction>,
                warn_direct_action_removal::<DodgeAction>,
            ),
        );
        app.add_systems(
            Update,
            (
                update_npc_routine_entries,
                apply_scripted_animations,
                restore_routine_stand
                    .after(apply_scripted_animations)
                    // A stale item-pose restore must not win over the stand reset
                    // when the state (and the item use) ends.
                    .after(advance_item_use_animations),
                (
                    (
                        update_prehit_npcs,
                        release_mob_use_actions,
                        (
                            end_goto_action,
                            end_goto_npc_action,
                            end_attack_action,
                            end_use_mob_action,
                            end_dodge_action,
                            end_finishing_move_action,
                        ),
                    ),
                    (
                        drop_item_pose_for_action,
                        start_goto_action,
                        start_goto_npc_action,
                        start_attack_action,
                        start_use_mob_action,
                        start_stand_up_action,
                        start_dodge_action,
                        start_finishing_move_action,
                    ),
                    (
                        skip_interrupted_attack_step.before(run_attack_action),
                        interrupt_attack_for_prehit.before(run_attack_action),
                        run_goto_action,
                        run_goto_npc_action,
                        run_attack_action,
                        run_use_mob_action,
                        run_use_item_state_action,
                        run_wait_action,
                        run_settle_action,
                    )
                        .before(AutoAnimSequencerSet),
                    (
                        advance_npc_attack_swings,
                        advance_dodge_action,
                        advance_finishing_move_action,
                    )
                        .after(AutoAnimSequencerSet),
                )
                    .chain()
                    .after(ScriptOutputFlush),
                (apply_turn_to_npc, apply_look_at)
                    .chain()
                    .after(ScriptOutputFlush),
                apply_weapon_mode.after(apply_scripted_animations),
                update_npc_attachments,
                update_npc_mob_use_items,
                update_npc_item_use_items,
                (sync_npc_armor_visual, materialize_armor_visuals).chain(),
                move_along_path
                    .after(run_goto_action)
                    .after(run_attack_action)
                    .after(apply_scripted_animations)
                    .before(AutoAnimSequencerSet),
            )
                .after(advance_game_time)
                .after(ScriptChangesApplied)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            release_npc_freepoints
                .after(advance_game_time)
                .after(ScriptChangesApplied)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            sync_script_freepoints
                .after(ScriptChangesApplied)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            apply_item_use_effects
                .after(ScriptChangesApplied)
                .before(run_use_item_state_action)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            advance_item_use_animations
                .after(run_use_item_state_action)
                .after(AutoAnimSequencerSet)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            advance_mob_use_pose
                .after(run_use_mob_action)
                .after(AutoAnimSequencerSet)
                .run_if(in_state(AppState::InGame)),
        );
        app.add_systems(
            Update,
            sync_npc_item_body_state
                .after(ScriptChangesApplied)
                .run_if(in_state(AppState::InGame)),
        );
    }
}
