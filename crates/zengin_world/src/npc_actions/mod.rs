//! Npc actions. Each action is a component placed on the npc by its flow;
//! removing [`ExecutingActionMarker`] cancels the action.

pub(crate) mod action;
pub(crate) mod attack;
pub(crate) mod dodge;
pub(crate) mod finishing_move;
pub(crate) mod goto;
pub(crate) mod goto_npc;
pub(crate) mod item_state;
pub(crate) mod settle;
pub(crate) mod stand_up;
pub(crate) mod use_mob;
pub(crate) mod wait;

pub use action::{
    ExecutingActionMarker, drop_item_pose_for_action, remove_actions_on_marker_removed,
    warn_direct_action_removal,
};
pub use attack::{
    AttackAction, FightAiResource, PrehitNpcs, advance_npc_attack_swings, end_attack_action,
    interrupt_attack_for_prehit, run_attack_action, skip_interrupted_attack_step,
    start_attack_action, update_prehit_npcs,
};
pub use dodge::{DodgeAction, advance_dodge_action, end_dodge_action, start_dodge_action};
pub use finishing_move::{
    FinishingMoveAction, advance_finishing_move_action, end_finishing_move_action,
    start_finishing_move_action,
};

pub use goto::{GoToWaypointAction, end_goto_action, run_goto_action, start_goto_action};
pub use goto_npc::{
    GoToNpcAction, end_goto_npc_action, run_goto_npc_action, start_goto_npc_action,
};
pub use item_state::{
    NpcItemUse, UseItemStateAction, advance_item_use_animations, apply_item_use_effects,
    run_use_item_state_action, sync_npc_item_body_state,
};
pub use settle::{SettleAction, run_settle_action};
pub use stand_up::{StandUpAction, start_stand_up_action};
pub use use_mob::{
    MobBodyStates, MobUsePose, UseMobAction, advance_mob_use_pose, end_use_mob_action,
    enter_animation_name, mob_animation_name, mob_scheme_has_player_pose, release_mob_use,
    release_mob_use_actions, run_use_mob_action, start_use_mob_action,
};
pub use wait::{WaitAction, run_wait_action};
