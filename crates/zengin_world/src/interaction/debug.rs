//! Debug equipment and journal seeding requested by the debug input actions.

use bevy::log::{info, warn};
use bevy::prelude::*;
use zengin_protocol::{DebugCommand, SimControl};

use crate::GameNpc;
use crate::PlayerCharacter;
use crate::sim_bridge::SimConnection;
use dev_util::perf_debug;

/// Asks the sim to seed the journal with test topics at game start.
pub fn seed_test_journal_on_start(connection: Res<SimConnection>) {
    let _perf = perf_debug!();
    if connection
        .send_control(SimControl::Debug(DebugCommand::SeedTestJournal))
        .is_err()
    {
        warn!("sim control stream is closed, test journal not seeded");
        return;
    }
    info!("Requested the test journal seed");
}

/// Grants the debug equipment once the player entity appears.
pub fn debug_equipment_on_start(
    connection: Res<SimConnection>,
    player_npc: Query<&GameNpc, (With<PlayerCharacter>, Added<GameNpc>)>,
) {
    let _perf = perf_debug!();
    let Ok(player_npc) = player_npc.single() else {
        return;
    };
    let player_id = player_npc.instance_id();
    if connection
        .send_control(SimControl::Debug(DebugCommand::GiveDebugEquipment {
            player: player_id,
        }))
        .is_err()
    {
        warn!("sim control stream is closed, debug equipment not granted");
        return;
    }
    info!("Requested debug equipment for player({player_id})");
}
