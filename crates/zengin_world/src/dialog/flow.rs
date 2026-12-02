//! Dialog systems: open requests, forwarding UI events to the dialog flow and
//! applying the flow's results to the dialog state.

use super::sounds::SpeechSounds;
use super::state::{DialogLineView, DialogOptionView, DialogRequest, DialogUiState, DialogVoice};
use crate::DisplayName;
use crate::GameNpc;
use crate::PlayerCharacter;
use crate::common::get_dialog_sound_path;
use crate::gameplay::camera::{CameraResource, CurrentCamera};
use crate::instance_index::InstanceIndex;
use crate::interaction::selection::{Selection, SelectionKind};
use crate::npc_routines::NpcWeaponMode;
use crate::script::async_runtime::{ScriptDialogEvent, ScriptFlowRuntime};
use crate::script::component::DialogTexts;
use crate::script::protocol_bridge::SimEffects;
use crate::script::state::{DialogChoice, DialogClose, ProcessInfosChange, WeaponMode};
use crate::script::symbol_id::InstanceId;
use bevy::log::{info, warn};
use bevy::prelude::*;
use dev_util::perf_debug;
use input_core::{GameplayAction, GameplayInputMarker};
use leafwing_input_manager::prelude::ActionState;
use zengin_protocol::{DialogExecuted, DialogLine, DialogOption, SimEffect};

/// Opens the dialog of the currently selected npc on demand
#[allow(clippy::too_many_arguments)]
pub fn show_closest_npc_dialog(
    action_state: Single<&ActionState<GameplayAction>, With<GameplayInputMarker>>,
    selection: Res<Selection>,
    dialog_ui: Res<DialogUiState>,
    mut camera_info: ResMut<CameraResource>,
    mut requests: MessageWriter<DialogRequest>,
    npcs: Query<&GameNpc>,
    player_npc: Query<&GameNpc, With<PlayerCharacter>>,
    player_weapon: Query<&NpcWeaponMode, With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    if !dialog_ui.is_open() && camera_info.current() == CurrentCamera::Dialog {
        camera_info.set_third_person_camera();
        return;
    }

    if !action_state.just_pressed(&GameplayAction::Interact) {
        return;
    }

    // With a weapon drawn Interact attacks instead of talking.
    let weapon_mode = player_weapon
        .single()
        .map_or(WeaponMode::Fists, |mode| mode.0);
    if weapon_mode != WeaponMode::Fists {
        return;
    }

    // Dialog already open, it stays open until EXIT is selected
    if dialog_ui.is_open() {
        return;
    }

    // Only npcs are talkable
    if selection.kind != Some(SelectionKind::Npc) {
        return;
    }
    let Some(closest_entity) = selection.target else {
        return;
    };
    let Ok(closest_npc) = npcs.get(closest_entity) else {
        return;
    };
    let Ok(player_npc) = player_npc.single() else {
        return;
    };

    info!("Selected npc: {}", closest_npc.instance_id());

    requests.write(DialogRequest::Talk {
        npc_entity: closest_entity,
        npc_from: player_npc.instance_id(),
        npc_talk_to: closest_npc.instance_id(),
        // The selection system already resolved the npc name
        npc_name: selection.name.clone(),
    });
}

/// Opens the dialog requested by `AI_ProcessInfos`. The script state
/// (`zs_talk`) decides when a dialog starts, this system only resolves the
/// entities and forwards the request to the dialog flow.
pub fn show_requested_npc_dialog(
    mut changes: MessageReader<ProcessInfosChange>,
    index: Res<InstanceIndex>,
    dialog_ui: Res<DialogUiState>,
    names: Query<&DisplayName>,
    mut requests: MessageWriter<DialogRequest>,
) {
    let _perf = perf_debug!();
    for change in changes.read() {
        if dialog_ui.is_open() {
            continue;
        }
        let Some(npc_entity) = index.npcs(change.npc).first().copied() else {
            warn!("AI_ProcessInfos npc({}) has no entity", change.npc);
            continue;
        };
        let npc_name = names
            .get(npc_entity)
            .map_or_else(|_| String::new(), |name| name.0.clone());
        requests.write(DialogRequest::Open {
            npc_entity,
            npc_from: change.other,
            npc_talk_to: change.npc,
            npc_name,
        });
        // One requested dialog per frame
        return;
    }
}

/// Forwards dialog UI requests to the dialog flow.
pub fn forward_dialog_requests(
    mut requests: MessageReader<DialogRequest>,
    runtime: Option<Res<ScriptFlowRuntime>>,
) {
    let _perf = perf_debug!();
    let Some(runtime) = runtime else {
        return;
    };
    for request in requests.read() {
        let event = match request {
            DialogRequest::Talk {
                npc_from,
                npc_talk_to,
                npc_name,
                ..
            } => ScriptDialogEvent::Talk {
                npc_from: *npc_from,
                npc_talk_to: *npc_talk_to,
                npc_name: npc_name.clone(),
            },
            DialogRequest::Open {
                npc_from,
                npc_talk_to,
                npc_name,
                ..
            } => ScriptDialogEvent::Open {
                npc_from: *npc_from,
                npc_talk_to: *npc_talk_to,
                npc_name: npc_name.clone(),
            },
            DialogRequest::RefreshRoots {
                npc_from,
                npc_talk_to,
            } => ScriptDialogEvent::RefreshRoots {
                npc_from: *npc_from,
                npc_talk_to: *npc_talk_to,
            },
            DialogRequest::ChooseOption {
                npc_from,
                npc_talk_to,
                sequence_function_id,
                info_instance_id,
                from_sub_choices,
                trade,
            } => ScriptDialogEvent::ChooseOption {
                npc_from: *npc_from,
                npc_talk_to: *npc_talk_to,
                sequence_function_id: *sequence_function_id,
                info_instance_id: *info_instance_id,
                from_sub_choices: *from_sub_choices,
                trade: *trade,
            },
        };
        runtime.forward_dialog_event(event);
    }
}

/// Tells the flow that the UI closed the dialog, so it stops waiting for
/// choices and accepts a new conversation.
pub fn forward_dialog_closed(
    dialog_ui: Res<DialogUiState>,
    runtime: Option<Res<ScriptFlowRuntime>>,
    mut was_open: Local<bool>,
) {
    let open = dialog_ui.is_open();
    if *was_open
        && !open
        && let Some(runtime) = runtime
    {
        runtime.forward_dialog_event(ScriptDialogEvent::Closed);
    }
    *was_open = open;
}

/// Applies the dialog effects produced by the typed sim channel.
pub fn apply_sim_dialog_effects(
    mut effects: MessageReader<SimEffects>,
    mut dialog_ui: ResMut<DialogUiState>,
    mut voices: MessageWriter<DialogVoice>,
    dialog_texts: Res<DialogTexts>,
    speech_sounds: Res<SpeechSounds>,
    index: Res<InstanceIndex>,
    mut npcs: Query<(&mut Transform, &GlobalTransform), Without<PlayerCharacter>>,
    mut player: Query<(Entity, &mut Transform, &GlobalTransform), With<PlayerCharacter>>,
) {
    let _perf = perf_debug!();
    for effect in effects.read().flat_map(|batch| batch.0.iter()) {
        match effect {
            SimEffect::OpenDialog(model) => {
                if dialog_ui.is_open() {
                    continue;
                }
                let Some(npc_entity) = index.npcs(model.npc_talk_to).first().copied() else {
                    continue;
                };
                let Ok((player_entity, mut player_tr, player_global)) = player.single_mut() else {
                    continue;
                };
                dialog_ui.open(
                    npc_entity,
                    player_entity,
                    model.npc_from,
                    model.npc_talk_to,
                    model.npc_name.clone(),
                    model.options.iter().map(option_view).collect(),
                );
                face_dialog_characters(npc_entity, &mut player_tr, player_global, &mut npcs);
            }
            SimEffect::UpdateDialog(model) => {
                if dialog_ui.npc_talk_to != Some(model.npc_talk_to) {
                    continue;
                }
                if model.options.is_empty() {
                    dialog_ui.close();
                } else {
                    dialog_ui.accept_options(model.options.iter().map(option_view).collect());
                }
            }
            SimEffect::DialogExecuted(model) => apply_executed(
                model,
                dialog_ui.as_mut(),
                &mut voices,
                &dialog_texts,
                &speech_sounds,
            ),
            SimEffect::CloseDialog { .. } => dialog_ui.close(),
            SimEffect::BeginAction { .. }
            | SimEffect::CancelAction { .. }
            | SimEffect::ApplyDamage(_)
            | SimEffect::MobUse(_)
            | SimEffect::SaveData { .. }
            | SimEffect::WorldLoaded { .. }
            | SimEffect::ItemSpawnData { .. }
            | SimEffect::NpcSpawnData { .. }
            | SimEffect::PlayerSpawnData { .. }
            | SimEffect::DebugSnapshot { .. } => {}
        }
    }
}

/// Applies the outputs of one executed option.
fn apply_executed(
    model: &DialogExecuted,
    dialog_ui: &mut DialogUiState,
    voices: &mut MessageWriter<DialogVoice>,
    dialog_texts: &DialogTexts,
    speech_sounds: &SpeechSounds,
) {
    if dialog_ui.npc_talk_to != Some(model.npc_talk_to) {
        return;
    }
    dialog_ui.record_executed(model.sequence_function_id);
    let line_views = build_line_views(&model.lines, dialog_texts, speech_sounds);
    let choice_views = model.info_instance_id.map_or_else(Vec::new, |info| {
        model
            .sub_choices
            .iter()
            .map(|choice| choice_view(choice, info))
            .collect()
    });
    dialog_ui.accept_sub_choices(choice_views);
    dialog_ui.set_pending_trade(model.trade);
    if !line_views.is_empty() {
        dialog_ui.begin_line_playback(line_views, voices);
        if model.close {
            // The close is deferred until the playback finished
            dialog_ui.request_close();
        }
        return;
    }
    if model.close {
        dialog_ui.close();
    }
}

/// Ends the dialog when the script asked for it via `AI_StopProcessInfos`.
pub fn handle_dialog_close(
    mut closes: MessageReader<DialogClose>,
    mut dialog_ui: ResMut<DialogUiState>,
) {
    let _perf = perf_debug!();
    for _ in closes.read() {
        dialog_ui.request_close();
    }
}

/// Strips a script dialog root down to the data the UI needs
fn option_view(option: &DialogOption) -> DialogOptionView {
    DialogOptionView {
        description: option.description.clone(),
        sequence_function_id: option.sequence_function_id,
        info_instance_id: option.info_instance_id,
        trade: option.trade,
    }
}

/// Strips a script sub choice down to the data the UI needs, tagged with the
/// owning info.
fn choice_view(choice: &DialogChoice, info_instance_id: InstanceId) -> DialogOptionView {
    DialogOptionView {
        description: choice.description.clone(),
        sequence_function_id: choice.sequence_function_id,
        info_instance_id: Some(info_instance_id),
        trade: false,
    }
}

/// Resolves display text and sound for the script's dialog lines
fn build_line_views(
    lines: &[DialogLine],
    dialog_texts: &DialogTexts,
    speech_sounds: &SpeechSounds,
) -> Vec<DialogLineView> {
    lines
        .iter()
        .map(|line| {
            let text = dialog_texts.get(&line.line_str).cloned();
            if text.is_none() {
                warn!(
                    "Missing dialog text: npc_a({}) npc_b({}) line_id({}) block({})",
                    line.npc_a, line.npc_b, line.line_id, line.line_str
                );
            }
            let sound_path = get_dialog_sound_path(line.line_str.as_str());
            let sound_duration = speech_sounds.duration(&sound_path);
            DialogLineView {
                text,
                sound_path,
                sound_duration,
                npc_a: line.npc_a,
                npc_b: line.npc_b,
                line_id: line.line_id,
            }
        })
        .collect()
}

#[allow(clippy::type_complexity)]
fn face_dialog_characters(
    npc_entity: Entity,
    player_tr: &mut Transform,
    player_global: &GlobalTransform,
    npcs: &mut Query<(&mut Transform, &GlobalTransform), Without<PlayerCharacter>>,
) {
    let Ok((mut npc_tr, npc_global)) = npcs.get_mut(npc_entity) else {
        warn!("Dialog npc({npc_entity}) not found, cannot face dialog characters");
        return;
    };
    face_towards(
        &mut npc_tr,
        npc_global.translation(),
        player_global.translation(),
    );
    face_towards(
        player_tr,
        player_global.translation(),
        npc_global.translation(),
    );
}

/// Horizontally rotates the transform so its facing axis (+Z) points at `target`
/// Positions are in the transform's own coordinate space, i.e. its translation
/// for a root entity or the global positions for world-space facing.
fn face_towards(tr: &mut Transform, position: Vec3, target: Vec3) {
    let Some(rotation) = horizontal_facing_rotation(position, target) else {
        return;
    };
    tr.rotation = rotation;
}

/// Yaw rotation (+Z facing) pointing from `position` horizontally at `target`,
/// `None` when the two positions coincide horizontally.
fn horizontal_facing_rotation(position: Vec3, target: Vec3) -> Option<Quat> {
    let delta = target - position;
    let dir = Vec3::new(delta.x, 0.0, delta.z);
    if dir.length_squared() < f32::EPSILON {
        return None;
    }
    let dir = dir.normalize();
    Some(Quat::from_rotation_y(dir.x.atan2(dir.z)))
}
