//! Dispatches world requests onto the sim worker and runtime.

use std::collections::HashMap;

use bevy::prelude::Resource;
use zengin_sim::flows::{npc_flow, perception_flow};
use zengin_world::messages::RefreshJournalTopics;
use zengin_world::{DialogPortEvent, InstanceId, NpcPortEvent, SimRequest};

use crate::flows::chest_access::chest_access_flow;
use crate::flows::inventory::inventory_flow;
use crate::flows::mob_use::mob_use_flow;
use crate::script::async_runtime::{NpcEvent, ScriptDialogEvent, ScriptFlowRuntime, ScriptTaskId};
use crate::script::bevy_messages::ScriptMessages;
use crate::script::worker::ScriptCallWorker;

/// Running perception flows by npc instance.
#[derive(Resource, Default)]
pub(crate) struct PerceptionFlows(HashMap<InstanceId, ScriptTaskId>);

pub(crate) fn apply_sim_request(
    request: SimRequest,
    worker: &ScriptCallWorker,
    runtime: &ScriptFlowRuntime,
    messages: Option<&ScriptMessages>,
    perception: &mut PerceptionFlows,
) {
    match request {
        SimRequest::InputAction(action) => runtime.forward_input(action),
        SimRequest::SetNpcBodyState { instance, state } => {
            worker.run(move |script| script.set_npc_body_state(instance, state));
        }
        SimRequest::SetNpcMobBodyState { instance, scheme } => {
            worker.run(move |script| {
                let state = script.scheme_body_state(scheme.as_str());
                script.set_npc_body_state(instance, Some(state));
            });
        }
        SimRequest::SetDialogActive { active } => {
            worker.run(move |script| script.set_dialog_active(active));
        }
        SimRequest::AddInventory { npc, item, count } => {
            worker.run(move |script| script.add_inventory(npc, item, count));
        }
        SimRequest::CallMobStateHook {
            instance,
            function,
            state,
        } => {
            worker.run(move |script| {
                script.call_mob_state_hook(instance, &function, state);
            });
        }
        SimRequest::DrawMeleeWeapon { npc } => {
            worker.run(move |script| script.draw_melee_weapon_if_armed(npc));
        }
        SimRequest::FinishDeath { instance, killer } => {
            worker.run(move |script| script.finish_death(instance, killer));
        }
        SimRequest::KnockOut { instance, killer } => {
            worker.run(move |script| {
                script.call_unconscious_state(instance, killer);
            });
        }
        SimRequest::FinishKnockout { target, killer } => {
            worker.run(move |script| {
                script.finish_knockout(target, killer);
            });
        }
        SimRequest::PicklockResult {
            player,
            success,
            broken,
        } => {
            worker.call_instance_arg2("g_picklock", player, i32::from(success), i32::from(broken));
        }
        SimRequest::PassivePerception {
            receivers,
            source,
            other,
            victim,
            perception,
        } => {
            worker.run(move |script| {
                for receiver in receivers {
                    if receiver == source {
                        continue;
                    }
                    script.run_passive_perception(receiver, source, other, victim, perception);
                }
            });
        }
        SimRequest::RequestJournalTopics => {
            let Some(messages) = messages else {
                return;
            };
            let sender = messages.refresh_journal_topics.clone();
            worker.run(move |script| {
                sender.send(RefreshJournalTopics {
                    topics: script.journal_topics(),
                });
            });
        }
        SimRequest::ForwardDamage(event) => runtime.forward_damage_event(event),
        SimRequest::CallScriptFunction { name } => {
            worker.run(move |script| script.call_named_function(&name));
        }
        SimRequest::SendNpcEvent { instance, event } => {
            let event = match event {
                NpcPortEvent::Activated { entity, entry } => NpcEvent::Activated { entity, entry },
                NpcPortEvent::Deactivated(entity) => NpcEvent::Deactivated(entity),
                NpcPortEvent::RoutineEntry(entry) => NpcEvent::RoutineEntry(entry),
                NpcPortEvent::Talk(talking) => NpcEvent::Talk(talking),
                NpcPortEvent::DialogLinesFinished => NpcEvent::DialogLinesFinished,
                NpcPortEvent::Command(command) => NpcEvent::Command(command),
                NpcPortEvent::ActionsFlushed { request } => NpcEvent::ActionsFlushed { request },
                NpcPortEvent::ActionFinished { seq } => NpcEvent::ActionFinished { seq },
                NpcPortEvent::Died { killer } => NpcEvent::Died { killer },
                NpcPortEvent::KnockedOut { killer } => NpcEvent::KnockedOut { killer },
            };
            runtime.send_npc_event(instance, event);
        }
        SimRequest::ForwardDialog(event) => {
            runtime.forward_dialog_event(dialog_event(event));
        }
        SimRequest::PublishPerception(facts) => runtime.publish_perception_facts(facts),
        SimRequest::StartNpcFlow {
            instance,
            entity,
            entry,
        } => {
            runtime.spawn_npc_flow(instance, npc_flow(runtime.context(), instance, entity));
            runtime.send_npc_event(instance, NpcEvent::Activated { entity, entry });
        }
        SimRequest::CancelNpcFlow { instance } => runtime.cancel_npc_flow(instance),
        SimRequest::StartMobUseFlow { request } => {
            runtime.spawn_world_task(mob_use_flow(runtime.context(), request));
        }
        SimRequest::StartChestAccessFlow { request, channel } => {
            runtime.spawn_world_task(chest_access_flow(runtime.context(), channel, request));
        }
        SimRequest::StartInventoryFlow { request, channel } => {
            runtime.spawn_world_task(inventory_flow(runtime.context(), channel, request));
        }
        SimRequest::StartPerceptionFlow { instance } => {
            let task = runtime.spawn_world_task(perception_flow(runtime.context(), instance));
            perception.0.insert(instance, task);
        }
        SimRequest::CancelPerceptionFlow { instance } => {
            if let Some(task) = perception.0.remove(&instance) {
                runtime.cancel_task(task);
            }
        }
    }
}

/// Converts the world dialog event into the sim flow event.
fn dialog_event(event: DialogPortEvent) -> ScriptDialogEvent {
    match event {
        DialogPortEvent::Talk {
            npc_from,
            npc_talk_to,
            npc_name,
        } => ScriptDialogEvent::Talk {
            npc_from,
            npc_talk_to,
            npc_name,
        },
        DialogPortEvent::Open {
            npc_from,
            npc_talk_to,
            npc_name,
        } => ScriptDialogEvent::Open {
            npc_from,
            npc_talk_to,
            npc_name,
        },
        DialogPortEvent::RefreshRoots {
            npc_from,
            npc_talk_to,
        } => ScriptDialogEvent::RefreshRoots {
            npc_from,
            npc_talk_to,
        },
        DialogPortEvent::ChooseOption {
            npc_from,
            npc_talk_to,
            sequence_function_id,
            info_instance_id,
            from_sub_choices,
            trade,
        } => ScriptDialogEvent::ChooseOption {
            npc_from,
            npc_talk_to,
            sequence_function_id,
            info_instance_id,
            from_sub_choices,
            trade,
        },
        DialogPortEvent::Closed => ScriptDialogEvent::Closed,
    }
}
