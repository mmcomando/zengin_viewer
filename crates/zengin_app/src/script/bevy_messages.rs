//! Bevy message queues the script output port forwards into.
//!
//! Living outside the sim state keeps `state/` free of Bevy types; the sim
//! sends [`zengin_sim::ScriptOutput`] values through
//! [`ScriptOutputHandle`](super::output::ScriptOutputHandle) and this struct
//! holds the queues the bridge pumps.

use bevy::prelude::Resource;
use dev_util::external_messages::ExternalMessageSender;

use zengin_sim::ScriptSignals;

use super::messages::JournalChange;
use zengin_world::SpawnFromSavedObject;
use zengin_world::messages::{
    AlignToWpChange, AnimationChange, AttackChange, ClearAiQueueChange, DialogOutputChange,
    DodgeChange, FinishingMoveChange, FleeChange, GotoChange, GotoFpChange, GotoNpcChange,
    InventoryGain, NpcFlowMessage, OverlayChange, PassivePerception, PrintLine, ProcessInfosChange,
    RefreshJournalTopics, ScreenMessage, ScriptNpcDeath, ScriptSound, SetGameTime, ShowDocument,
    StandUpChange, StartStateChange, SvmLine, TurnToNpcChange, UseItemStateChange, UseMobChange,
    WaitChange,
};
use zengin_world::{VobTrigger, VobUntrigger};

/// Queues of the changes the script produces for the ECS. They live alongside
/// the sim state rather than inside it, because a world restart resets that
/// state wholesale while the sends must keep working.
#[derive(Clone, Default, Resource)]
pub struct ScriptMessages {
    /// `AI_AlignToWP` requests produced by the script.
    pub align_to_wp: ExternalMessageSender<AlignToWpChange>,
    /// Overlay change requests produced by the script.
    pub overlay: ExternalMessageSender<OverlayChange>,
    /// `AI_GoToWP` requests produced by the script.
    pub goto: ExternalMessageSender<GotoChange>,
    /// `AI_GotoFP`/`AI_GotoNextFP` requests produced by the script host.
    pub goto_fp: ExternalMessageSender<GotoFpChange>,
    /// `AI_GotoNpc` requests produced by the script.
    pub goto_npc: ExternalMessageSender<GotoNpcChange>,
    /// `AI_Attack` requests produced by the script.
    pub attack: ExternalMessageSender<AttackChange>,
    /// `AI_FinishingMove` requests produced by the script.
    pub finishing_move: ExternalMessageSender<FinishingMoveChange>,
    /// Dialog output barrier emitted at the first `AI_Output` of a dialog call.
    pub dialog_output: ExternalMessageSender<DialogOutputChange>,
    /// `AI_TurnToNPC` requests produced by the script.
    pub turn_to_npc: ExternalMessageSender<TurnToNpcChange>,
    /// `AI_ProcessInfos` requests produced by the script.
    pub process_infos: ExternalMessageSender<ProcessInfosChange>,
    /// `AI_PlayAni`/`AI_PlayAniBS` requests produced by the script.
    pub animation: ExternalMessageSender<AnimationChange>,
    /// `AI_StartState` requests produced by the script.
    pub start_state: ExternalMessageSender<StartStateChange>,
    /// `AI_UseMob` requests produced by the script.
    pub use_mob: ExternalMessageSender<UseMobChange>,
    /// `AI_UseItemToState` requests produced by the script.
    pub use_item_state: ExternalMessageSender<UseItemStateChange>,
    /// `AI_WaitMS` requests produced by the script.
    pub wait: ExternalMessageSender<WaitChange>,
    /// `AI_StandUp`/`AI_StandUpQuick` requests produced by the script.
    pub stand_up: ExternalMessageSender<StandUpChange>,
    /// `AI_Dodge` requests produced by the script.
    pub dodge: ExternalMessageSender<DodgeChange>,
    /// `AI_Flee` requests produced by the script.
    pub flee: ExternalMessageSender<FleeChange>,
    /// `Npc_ClearAIQueue` requests produced by the script.
    pub clear_ai_queue: ExternalMessageSender<ClearAiQueueChange>,
    /// Item and npc spawn requests queued by the world load and
    /// `wld_insertitem`/`wld_insertnpc`.
    pub spawn_objects: ExternalMessageSender<SpawnFromSavedObject>,
    /// Items the player's inventory gained through the script
    /// (`CreateInvItem(s)`, `Npc_GiveItem`).
    pub inventory_gains: ExternalMessageSender<InventoryGain>,
    /// On-screen messages requested by `PrintScreen`/`AI_PrintScreen`.
    pub screen_messages: ExternalMessageSender<ScreenMessage>,
    /// Game log lines requested by `Print`.
    pub print_lines: ExternalMessageSender<PrintLine>,
    /// Sounds requested by `Snd_Play`/`Snd_Play3D` and the `AI_Snd_Play*`
    /// variants.
    pub sounds: ExternalMessageSender<ScriptSound>,
    /// Speech lines requested by `AI_OutputSVM`/`AI_OutputSVM_Overlay`.
    pub svm: ExternalMessageSender<SvmLine>,
    /// `Npc_SendPassivePerc` broadcasts produced by the script.
    pub passive_perception: ExternalMessageSender<PassivePerception>,
    /// Journal changes produced by the script (`Log_*` host functions).
    pub journal_changes: ExternalMessageSender<JournalChange>,
    /// Journal snapshot produced on the worker when the journal opens.
    pub refresh_journal_topics: ExternalMessageSender<RefreshJournalTopics>,
    /// Document/map requested by `Doc_Show`.
    pub show_document: ExternalMessageSender<ShowDocument>,
    /// `wld_sendtrigger` vob events produced by the script.
    pub vob_triggers: ExternalMessageSender<VobTrigger>,
    /// `wld_senduntrigger` vob events produced by the script.
    pub vob_untriggers: ExternalMessageSender<VobUntrigger>,
    /// `Wld_SetTime` requests produced by the script.
    pub game_time: ExternalMessageSender<SetGameTime>,
    /// `Npc_ChangeAttribute` deaths of the script.
    pub npc_deaths: ExternalMessageSender<ScriptNpcDeath>,

    /// Commands from the per-instance npc flows.
    pub npc_flow: ExternalMessageSender<NpcFlowMessage>,

    /// Idle-frame guards for the change sets drained by the ECS.
    pub signals: ScriptSignals,
}

impl ScriptMessages {
    /// Drops every message the bridge has not forwarded to the ECS yet.
    pub fn clear(&self) {
        self.align_to_wp.clear();
        self.overlay.clear();
        self.goto.clear();
        self.goto_fp.clear();
        self.goto_npc.clear();
        self.attack.clear();
        self.dialog_output.clear();
        self.turn_to_npc.clear();
        self.process_infos.clear();
        self.animation.clear();
        self.start_state.clear();
        self.use_mob.clear();
        self.use_item_state.clear();
        self.wait.clear();
        self.stand_up.clear();
        self.dodge.clear();
        self.flee.clear();
        self.clear_ai_queue.clear();
        self.spawn_objects.clear();
        self.inventory_gains.clear();
        self.screen_messages.clear();
        self.print_lines.clear();
        self.sounds.clear();
        self.svm.clear();
        self.passive_perception.clear();
        self.journal_changes.clear();
        self.refresh_journal_topics.clear();
        self.show_document.clear();
        self.vob_triggers.clear();
        self.vob_untriggers.clear();
        self.game_time.clear();

        self.npc_flow.clear();

        self.signals.clear();
    }
}
