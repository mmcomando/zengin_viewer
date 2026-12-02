//! Bevy implementation of the sim -> world output port.
//!
//! The script host produces [`ScriptOutput`] values without knowing about Bevy.
//! [`BevyScriptOutput`] maps each value to the message type the ECS consumes.

use std::sync::Arc;

use bevy::prelude::*;
use zengin_sim::{
    NpcFlowCommand, NullScriptOutput, ScriptOutput, ScriptOutputPort, ScriptSignals, SpawnRequest,
};

use super::state::{
    AnimationChange, AttackChange, ClearAiQueueChange, GotoChange, GotoFpChange, GotoNpcChange,
    InventoryGain, NpcFlowMessage, OverlayChange, PassivePerception, PrintLine, ProcessInfosChange,
    ScreenMessage, ScriptMessages, ScriptSound, SetGameTime, StandUpChange, StartStateChange,
    SvmLine, TurnToNpcChange, UseItemStateChange, UseMobChange, WaitChange,
};
use crate::save::format::SavedObjectBuilder;
use crate::world_spawn::SpawnFromSavedObject;

/// Cloneable handle the sim keeps to its output port. Defaults to a no-op port
/// so a manager can be built without a world (tests, menu scripts).
#[derive(Clone, Resource)]
pub struct ScriptOutputHandle(pub Arc<dyn ScriptOutputPort>);

impl Default for ScriptOutputHandle {
    fn default() -> Self {
        Self(Arc::new(NullScriptOutput::new()))
    }
}

impl ScriptOutputHandle {
    /// Wraps an existing port.
    pub fn new(port: Arc<dyn ScriptOutputPort>) -> Self {
        Self(port)
    }

    pub fn send(&self, output: ScriptOutput) {
        self.0.send(output);
    }

    pub fn signals(&self) -> &ScriptSignals {
        self.0.signals()
    }

    pub fn clear(&self) {
        self.0.clear();
    }
}

/// Forwards sim outputs into the Bevy message queue stored in [`ScriptMessages`].
pub struct BevyScriptOutput {
    messages: ScriptMessages,
}

impl BevyScriptOutput {
    pub fn new(messages: ScriptMessages) -> Self {
        Self { messages }
    }

    fn send_npc_flow(&self, command: NpcFlowCommand) {
        self.messages.npc_flow.send(NpcFlowMessage(command));
    }

    fn send_spawn(&self, request: SpawnRequest) {
        let object = match request {
            SpawnRequest::Npc {
                instance,
                spawn_at_place,
            } => SavedObjectBuilder::new(Transform::IDENTITY)
                .spawn_at_place(spawn_at_place)
                .npc(instance)
                .build(),
            SpawnRequest::Item {
                instance,
                spawn_at_place,
            } => SavedObjectBuilder::new(Transform::IDENTITY)
                .spawn_at_place(spawn_at_place)
                .item(instance)
                .build(),
        };
        self.messages.spawn_objects.send(SpawnFromSavedObject {
            object,
            residency: None,
        });
    }
}

impl ScriptOutputPort for BevyScriptOutput {
    fn send(&self, output: ScriptOutput) {
        match output {
            ScriptOutput::NpcFlow(command) => self.send_npc_flow(command),
            ScriptOutput::SetGameTime { hour, minute } => {
                self.messages.game_time.send(SetGameTime { hour, minute });
            }
            ScriptOutput::Animation {
                instance_id,
                animation,
            } => {
                self.messages.animation.send(AnimationChange {
                    instance_id,
                    animation,
                });
            }
            ScriptOutput::UseMob {
                instance_id,
                mob_name,
                state,
            } => {
                self.messages.use_mob.send(UseMobChange {
                    instance_id,
                    mob_name,
                    state,
                });
            }
            ScriptOutput::UseItemState {
                instance_id,
                item,
                scheme,
                state,
            } => {
                self.messages.use_item_state.send(UseItemStateChange {
                    instance_id,
                    item,
                    scheme,
                    state,
                });
            }
            ScriptOutput::Wait {
                instance_id,
                milliseconds,
            } => {
                self.messages.wait.send(WaitChange {
                    instance_id,
                    milliseconds,
                });
            }
            ScriptOutput::StandUp { instance_id } => {
                self.messages.stand_up.send(StandUpChange { instance_id });
            }
            ScriptOutput::StartState {
                instance_id,
                state,
                other,
            } => {
                self.messages.start_state.send(StartStateChange {
                    instance_id,
                    state,
                    other,
                });
            }
            ScriptOutput::Goto {
                instance_id,
                waypoint,
            } => {
                self.messages.goto.send(GotoChange {
                    instance_id,
                    waypoint,
                });
            }
            ScriptOutput::GotoFreepoint {
                instance_id,
                point_name,
            } => {
                self.messages.goto_fp.send(GotoFpChange {
                    instance_id,
                    point_name,
                });
            }
            ScriptOutput::GotoNpc {
                instance_id,
                target,
            } => {
                self.messages.goto_npc.send(GotoNpcChange {
                    instance_id,
                    target,
                });
            }
            ScriptOutput::Overlay {
                instance_id,
                request,
            } => {
                self.messages.overlay.send(OverlayChange {
                    instance_id,
                    request,
                });
            }
            ScriptOutput::AlignToWaypoint { instance_id } => {
                self.messages
                    .align_to_wp
                    .send(super::state::AlignToWpChange { instance_id });
            }
            ScriptOutput::TurnToNpc {
                instance_id,
                target,
            } => {
                self.messages.turn_to_npc.send(TurnToNpcChange {
                    instance_id,
                    target,
                });
            }
            ScriptOutput::ProcessInfos { npc, other } => {
                self.messages
                    .process_infos
                    .send(ProcessInfosChange { npc, other });
            }
            ScriptOutput::Attack {
                instance_id,
                target,
            } => {
                self.messages.attack.send(AttackChange {
                    instance_id,
                    target,
                });
            }
            ScriptOutput::ClearAiQueue { instance_id } => {
                self.messages
                    .clear_ai_queue
                    .send(ClearAiQueueChange { instance_id });
            }
            ScriptOutput::Spawn(request) => self.send_spawn(request),
            ScriptOutput::InventoryGain {
                npc,
                item,
                count,
                display_name,
            } => {
                self.messages.inventory_gains.send(InventoryGain {
                    npc,
                    item,
                    count,
                    display_name,
                });
            }
            ScriptOutput::ScreenMessage {
                text,
                x,
                y,
                time_sec,
            } => {
                self.messages.screen_messages.send(ScreenMessage {
                    text,
                    x,
                    y,
                    time_sec,
                });
            }
            ScriptOutput::PrintLine(text) => {
                self.messages.print_lines.send(PrintLine { text });
            }
            ScriptOutput::PassivePerception {
                source,
                other,
                victim,
                perception,
            } => {
                self.messages.passive_perception.send(PassivePerception {
                    source,
                    other,
                    victim,
                    perception,
                });
            }
            ScriptOutput::SvmLine {
                speaker,
                sound,
                position,
                overlay,
            } => {
                self.messages.svm.send(SvmLine {
                    speaker,
                    sound,
                    position,
                    overlay,
                });
            }
            ScriptOutput::Sound { name, position } => {
                self.messages.sounds.send(ScriptSound { name, position });
            }
            ScriptOutput::JournalChange { topic, action } => {
                self.messages
                    .journal_changes
                    .send(super::journal::JournalChange { topic, action });
            }
        }
    }

    fn signals(&self) -> &ScriptSignals {
        &self.messages.signals
    }

    fn clear(&self) {
        self.messages.clear();
    }
}
