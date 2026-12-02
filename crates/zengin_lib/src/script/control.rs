//! App -> sim control port.
//!
//! Gameplay crosses the boundary as events and effects. Load, save, restart and
//! debug commands use the privileged [`SimControl`] stream instead. The
//! receiving half lives on the sim side, so the ECS never reaches the script
//! mutex for these operations; the handler here runs in `First`, before the
//! world systems that would observe the result.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use bevy::prelude::*;
use dev_util::warn_unimplemented;
use zengin_protocol::{ControlReceiver, SimControl, SimEffect};

use crate::save::format::ScriptSnapshot;
use crate::script::component::ScriptResource;
use crate::script::manager::ScriptManager;
use crate::script::protocol_bridge::SimConnection;
use crate::script::state::SetGameTime;
use crate::script::symbol_id::InstanceId;

/// Receiving half of the app -> sim control stream.
///
/// `std::sync::mpsc::Receiver` is not `Sync`, so it is wrapped for the resource.
#[derive(Resource)]
pub(crate) struct ScriptControlInbox(Mutex<ControlReceiver>);

impl ScriptControlInbox {
    /// Creates the sim-side inbox.
    pub(crate) fn new(receiver: ControlReceiver) -> Self {
        Self(Mutex::new(receiver))
    }

    fn drain(&self) -> Vec<SimControl> {
        let Ok(receiver) = self.0.lock() else {
            return Vec::new();
        };
        let mut commands = Vec::new();
        while let Ok(control) = receiver.try_recv() {
            commands.push(control);
        }
        commands
    }
}

/// Applies every queued control command once per frame.
pub(crate) fn handle_sim_control(
    inbox: Res<ScriptControlInbox>,
    connection: Res<SimConnection>,
    scripts: Option<Res<ScriptResource>>,
    mut game_time: MessageWriter<SetGameTime>,
) {
    for control in inbox.drain() {
        match control {
            SimControl::SetGameTime { hour, minute } => {
                game_time.write(SetGameTime { hour, minute });
            }
            SimControl::RestartWorld => {
                if let Some(scripts) = scripts.as_deref() {
                    scripts.lock_script().restart_world_state();
                }
            }
            SimControl::LoadWorld {
                request,
                name,
                clean_spawn,
                restore,
                way_points,
            } => {
                let Some(scripts) = scripts.as_deref() else {
                    warn!("world load requested before the game script is loaded");
                    continue;
                };
                let mut script = scripts.lock_script();
                script.set_way_points(way_points.into_iter().collect());
                match restore {
                    Some(snapshot) => match ron::from_str::<ScriptSnapshot>(&snapshot) {
                        Ok(snapshot) => {
                            script.restore_world_from_save(&name, &snapshot);
                        }
                        Err(error) => {
                            warn!("failed to parse the script snapshot of world({name}): {error}");
                            continue;
                        }
                    },
                    None => script.load_world(&name, clean_spawn),
                }
                let has_player_instance = script.has_player_instance();
                let item_arrow_visual = arrow_visual(&mut script);
                drop(script);
                if connection
                    .effect_sender()
                    .send(SimEffect::WorldLoaded {
                        request,
                        has_player_instance,
                        item_arrow_visual,
                    })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping world load reply({request})");
                }
            }
            SimControl::Save { request, live_npcs } => {
                let Some(scripts) = scripts.as_deref() else {
                    warn!("save requested before the game script is loaded");
                    continue;
                };
                let (script_fingerprint, snapshot) = {
                    let script = scripts.lock_script();
                    let live: HashSet<i32> = live_npcs.iter().map(|npc| npc.value()).collect();
                    let mut snapshot = script.snapshot_save();
                    // A saved runtime without a live entity is a dead npc, mark
                    // it so `Npc_IsDead` stays true after loading.
                    for (instance, runtime) in &mut snapshot.npc_runtimes {
                        if live.contains(&instance.value()) {
                            continue;
                        }
                        runtime.live.dead = true;
                        runtime.live.position = None;
                        runtime.live.look_at = None;
                        runtime.live.target = None;
                    }
                    let snapshot = match ron::ser::to_string(&snapshot) {
                        Ok(snapshot) => snapshot,
                        Err(error) => {
                            warn!("failed to serialize the script snapshot: {error}");
                            continue;
                        }
                    };
                    (script.script_fingerprint(), snapshot)
                };
                if connection
                    .effect_sender()
                    .send(SimEffect::SaveData {
                        request,
                        script_fingerprint,
                        snapshot,
                    })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping save reply({request})");
                }
            }
            SimControl::DebugSnapshot { request, instance } => {
                let text = scripts.as_deref().map_or_else(
                    || "script is not loaded".to_string(),
                    |scripts| {
                        let mut script = scripts.lock_script();
                        debug_snapshot(&mut script, instance)
                    },
                );
                if connection
                    .effect_sender()
                    .send(SimEffect::DebugSnapshot { request, text })
                    .is_err()
                {
                    warn!("effect stream is closed, dropping debug snapshot({request})");
                }
            }
            SimControl::LoadSave { .. }
            | SimControl::SpawnNpc { .. }
            | SimControl::KillNpc { .. } => warn_unimplemented!("sim control {control:?}"),
        }
    }
}

/// Visual name of the named arrow item, resolved the same way the world loader
/// resolves it. `ensure_object_raw` runs the item init so its visual is set.
fn arrow_visual(script: &mut ScriptManager) -> Option<String> {
    let item = script.symbol_instance("itrw_arrow")?;
    let object = script.ensure_object_raw(item.value())?;
    let state = script.get_loaded_state();
    let instance = state.items_instances.get(&object)?;
    let instance = instance.read().unwrap_or_else(PoisonError::into_inner);
    Some(instance.chosen_visual().to_string())
}

/// Preformatted dump of every sim-owned mirror of `instance`: the symbol name
/// and the npc or item runtime state, whichever the instance has.
fn debug_snapshot(script: &mut ScriptManager, instance: InstanceId) -> String {
    let symbol = script.instance_symbol_name(instance);
    let npc_name = script.npc_display_name(instance);
    let item_name = script.item_display_name(instance);
    let runtime = script
        .npc_state(instance)
        .map(|state| format!("{state:#?}"))
        .or_else(|| {
            script
                .item_state(instance)
                .map(|state| format!("{state:#?}"))
        });
    format!(
        "instance({instance})\nsymbol: {symbol:?}\nnpc name: {npc_name:?}\nitem name: \
         {item_name:?}\n{}",
        runtime.as_deref().unwrap_or("no runtime state")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use zengin_protocol::{control_channel, effect_channel, event_channel};

    #[derive(Resource, Default)]
    struct SeenTimes(Vec<SetGameTime>);

    fn capture_times(mut seen: ResMut<SeenTimes>, mut times: MessageReader<SetGameTime>) {
        seen.0.extend(times.read().copied());
    }

    fn control_app(receiver: ControlReceiver) -> App {
        let mut app = App::new();
        app.add_message::<SetGameTime>();
        app.init_resource::<SeenTimes>();
        app.insert_resource(ScriptControlInbox::new(receiver));
        let (effects_out, effects_in) = effect_channel();
        let (events, _events_in) = event_channel();
        let (control, _control_in) = control_channel();
        app.insert_resource(SimConnection::new(effects_out, effects_in, events, control));
        app
    }

    #[test]
    fn set_game_time_control_reaches_the_world_clock() {
        let (sender, receiver) = control_channel();
        let mut app = control_app(receiver);
        app.add_systems(Update, (handle_sim_control, capture_times).chain());

        sender
            .send(SimControl::SetGameTime {
                hour: 21,
                minute: 15,
            })
            .expect("send control");
        app.update();

        let seen = app.world().resource::<SeenTimes>();
        assert_eq!(seen.0.len(), 1);
        assert_eq!((seen.0[0].hour, seen.0[0].minute), (21, 15));
    }

    #[test]
    fn debug_snapshot_without_a_script_answers_with_text() {
        let (sender, receiver) = control_channel();
        let mut app = control_app(receiver);
        app.add_systems(Update, handle_sim_control);

        sender
            .send(SimControl::DebugSnapshot {
                request: 7,
                instance: InstanceId::first(),
            })
            .expect("send control");
        app.update();

        let effects = app.world().resource::<SimConnection>().drain_effects();
        assert!(matches!(
            effects.as_slice(),
            [SimEffect::DebugSnapshot { request: 7, text }] if text == "script is not loaded"
        ));
    }
}
