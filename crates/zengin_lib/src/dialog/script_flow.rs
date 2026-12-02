//! Dialog flow: owns the conversation sequencing, running every dialog script
//! call on the worker and publishing the results as ECS messages.

use std::collections::HashSet;

use bevy::prelude::*;

use crate::script::async_runtime::{ScriptDialogEvent, ScriptFlowRuntime, ScriptRuntimeContext};
use crate::script::manager::ScriptManager;
use crate::script::state::DialogRoot;
use crate::script::symbol_id::{FunctionId, InstanceId};
use crate::script::worker::ScriptCallError;
use zengin_protocol::{DialogExecuted, DialogModel, SimEffect};

/// Starts the single dialog flow once the runtime exists.
pub fn seed_dialog_flow(mut started: Local<bool>, runtime: Option<Res<ScriptFlowRuntime>>) {
    if *started {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn_task(dialog_flow(runtime.context()));
    *started = true;
}

async fn dialog_flow(context: ScriptRuntimeContext) -> Result<(), ScriptCallError> {
    loop {
        let (npc_from, npc_talk_to, npc_name) = match context.next_dialog_event().await {
            ScriptDialogEvent::Talk {
                npc_from,
                npc_talk_to,
                npc_name,
            } => {
                let started = context
                    .worker()
                    .submit(move |script| script.call_assesstalk(npc_from, npc_talk_to))
                    .await?;
                if started {
                    continue;
                }
                (npc_from, npc_talk_to, npc_name)
            }
            ScriptDialogEvent::Open {
                npc_from,
                npc_talk_to,
                npc_name,
            } => (npc_from, npc_talk_to, npc_name),
            ScriptDialogEvent::RefreshRoots { .. }
            | ScriptDialogEvent::ChooseOption { .. }
            | ScriptDialogEvent::Closed => continue,
        };
        run_dialog(&context, npc_from, npc_talk_to, npc_name).await?;
    }
}

async fn run_dialog(
    context: &ScriptRuntimeContext,
    npc_from: InstanceId,
    npc_talk_to: InstanceId,
    npc_name: String,
) -> Result<(), ScriptCallError> {
    let roots = context
        .worker()
        .submit(move |script| {
            npc_dialog_roots(script, npc_from, npc_talk_to, &HashSet::new(), true)
        })
        .await?;
    let Some(roots) = roots else {
        context.send_effect(SimEffect::CloseDialog { npc: npc_from });
        return Ok(());
    };
    let auto = roots
        .first()
        .filter(|root| root.important && root.description.is_empty())
        .cloned();
    let model = DialogModel::from_roots(npc_from, npc_talk_to, npc_name, &roots);
    context.send_effect(SimEffect::OpenDialog(model));
    if let Some(root) = auto
        && execute_choice(
            context,
            npc_from,
            npc_talk_to,
            root.sequence_function_id,
            root.info_instance_id,
            false,
            root.trade,
        )
        .await?
        && !refresh_roots(context, npc_from, npc_talk_to).await?
    {
        return Ok(());
    }

    loop {
        match context.next_dialog_event().await {
            ScriptDialogEvent::ChooseOption {
                npc_from,
                npc_talk_to: event_talk_to,
                sequence_function_id,
                info_instance_id,
                from_sub_choices,
                trade,
            } if event_talk_to == npc_talk_to => {
                if execute_choice(
                    context,
                    npc_from,
                    event_talk_to,
                    sequence_function_id,
                    info_instance_id,
                    from_sub_choices,
                    trade,
                )
                .await?
                    && !refresh_roots(context, npc_from, event_talk_to).await?
                {
                    return Ok(());
                }
            }
            ScriptDialogEvent::RefreshRoots {
                npc_from,
                npc_talk_to: event_talk_to,
            } if event_talk_to == npc_talk_to => {
                if !refresh_roots(context, npc_from, event_talk_to).await? {
                    return Ok(());
                }
            }
            ScriptDialogEvent::Closed => return Ok(()),
            ScriptDialogEvent::Talk { .. }
            | ScriptDialogEvent::Open { .. }
            | ScriptDialogEvent::RefreshRoots { .. }
            | ScriptDialogEvent::ChooseOption { .. } => {}
        }
    }
}

/// Runs one option's script function and publishes its outputs. Returns whether
/// the root options need to be refreshed right away (no lines, sub choices,
/// close or trade were produced).
async fn execute_choice(
    context: &ScriptRuntimeContext,
    npc_from: InstanceId,
    npc_talk_to: InstanceId,
    sequence_function_id: FunctionId,
    info_instance_id: Option<InstanceId>,
    from_sub_choices: bool,
    trade: bool,
) -> Result<bool, ScriptCallError> {
    let result = context
        .worker()
        .submit(move |script| {
            if from_sub_choices {
                if let Some(info) = info_instance_id {
                    script.remove_sub_dialog_choice(info, sequence_function_id);
                }
            } else {
                script.mark_info_known(npc_from, info_instance_id);
            }
            script.clear_dialog_lines();
            script.set_self(npc_talk_to);
            script.set_other(npc_from);
            script.set_instance(npc_talk_to);
            script.call_dialog_sequence_function(sequence_function_id);
            let lines = script.take_dialog_lines();
            let sub_choices = match info_instance_id {
                Some(info) => script.sub_dialog_choices(info),
                None => Vec::new(),
            };
            let close = script.take_close_dialog();
            DialogExecuted {
                npc_talk_to,
                sequence_function_id,
                info_instance_id,
                trade,
                lines,
                sub_choices,
                close,
            }
        })
        .await?;
    let needs_refresh =
        result.lines.is_empty() && result.sub_choices.is_empty() && !result.close && !result.trade;
    context.send_effect(SimEffect::DialogExecuted(result));
    Ok(needs_refresh)
}

async fn refresh_roots(
    context: &ScriptRuntimeContext,
    npc_from: InstanceId,
    npc_talk_to: InstanceId,
) -> Result<bool, ScriptCallError> {
    let roots = context
        .worker()
        .submit(move |script| {
            npc_dialog_roots(script, npc_from, npc_talk_to, &HashSet::new(), false)
        })
        .await?;
    let Some(roots) = roots else {
        context.send_effect(SimEffect::CloseDialog { npc: npc_from });
        return Ok(false);
    };
    context.send_effect(SimEffect::UpdateDialog(DialogModel::from_roots(
        npc_from,
        npc_talk_to,
        "",
        &roots,
    )));
    Ok(true)
}

/// Fetches the npc's condition-valid root options. When important roots are
/// requested they replace the normal ones; permanent important roots already
/// executed in this session are skipped.
fn npc_dialog_roots(
    script: &mut ScriptManager,
    npc_player: InstanceId,
    npc_talk_to: InstanceId,
    except: &HashSet<FunctionId>,
    include_important: bool,
) -> Option<Vec<DialogRoot>> {
    let roots = script.refresh_npc_check_info(npc_talk_to, npc_player)?;
    if include_important {
        let important: Vec<DialogRoot> = roots
            .iter()
            .filter(|root| root.important)
            .filter(|root| !(root.permanent && except.contains(&root.sequence_function_id)))
            .cloned()
            .collect();
        if !important.is_empty() {
            return Some(important);
        }
    }
    Some(roots.into_iter().filter(|root| !root.important).collect())
}
