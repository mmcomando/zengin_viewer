use std::collections::HashMap;

use crate::InstanceId;

use super::ImportCallState;

/// `GIL_NONE`, the guild of a room no script assigned a guild to.
const GIL_NONE: i32 = 0;
/// `guildOfRoom` answer when the actor is not in a named room.
const NO_ROOM_GUILD: i32 = -1;

impl ImportCallState {
    pub fn assign_room_guild(&mut self, room: &str, guild: i32) {
        self.room_guilds.insert(room.to_ascii_uppercase(), guild);
    }

    /// Guild of the room `npc` stands in. Unknown npcs answer `GIL_NONE`, npcs
    /// outside a named room answer `-1`.
    pub fn portal_guild(&self, npc: InstanceId) -> i32 {
        let Some(state) = self.npc_state(npc) else {
            return GIL_NONE;
        };
        room_guild(&self.room_guilds, state.live.room.as_deref())
    }

    pub fn player_portal_guild(&self) -> i32 {
        let Some(player) = self.player_instance else {
            return GIL_NONE;
        };
        self.portal_guild(player)
    }

    /// `Npc_IsInPlayersRoom`. Both actors have to be spawned, then their rooms
    /// have to match; two actors outside a named room share the same state.
    pub fn is_in_players_room(&self, npc: InstanceId) -> bool {
        let Some(player) = self.player_instance else {
            return false;
        };
        let (Some(npc), Some(player)) = (self.npc_state(npc), self.npc_state(player)) else {
            return false;
        };
        if npc.live.position.is_none() || player.live.position.is_none() {
            return false;
        }
        npc.live.room == player.live.room
    }
}

fn room_guild(room_guilds: &HashMap<String, i32>, room: Option<&str>) -> i32 {
    let Some(room) = room else {
        return NO_ROOM_GUILD;
    };
    room_guilds.get(room).copied().unwrap_or(GIL_NONE)
}
