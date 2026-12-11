//! Debug and replay-only sim operations.
//!
//! Grouped separately from `SimControl` so gameplay code does not grow a
//! dependency on them. They mutate sim state the same way the debug UI and the
//! scenario replay need, without exposing the script manager.

use crate::InstanceId;

/// Debug/replay-only mutation of sim state.
#[derive(Debug, Clone)]
pub enum DebugCommand {
    /// Run the world entry points without spawning the world entities.
    RunWorldScripts {
        /// World name.
        world: String,
        /// Run the one-time startup entry points.
        clean_world: bool,
    },
    /// Equip an item on `npc` and draw it as a weapon when it is ranged.
    EquipWeapon {
        /// Npc instance.
        npc: InstanceId,
        /// Item symbol name, matched case-insensitively.
        item: String,
    },
    /// Equip the item, or remove it when it is already the equipped armor.
    ToggleArmor {
        /// Npc instance.
        npc: InstanceId,
        /// Item symbol name, matched case-insensitively.
        item: String,
    },
    /// Set `strength` or `dexterity` of `npc`.
    SetAttribute {
        /// Npc instance.
        npc: InstanceId,
        /// Attribute name, case-insensitive.
        attribute: String,
        /// New value.
        value: i32,
    },
    /// Set one hitchance slot of `npc`.
    SetFightSkill {
        /// Npc instance.
        npc: InstanceId,
        /// Talent slot.
        talent: i32,
        /// New value.
        value: i32,
    },
    /// Set one talent skill of `npc`.
    SetTalentSkill {
        /// Npc instance.
        npc: InstanceId,
        /// Talent slot.
        talent: i32,
        /// New value.
        skill: i32,
    },
    /// Grant the hardcoded test items to `player`.
    GrantTestItems {
        /// Player instance.
        player: InstanceId,
    },
    /// Use an item from `npc`'s inventory.
    UseItem {
        /// Npc instance.
        npc: InstanceId,
        /// Item symbol name, matched case-insensitively.
        item: String,
    },
    /// Log the player's hitpoints, mana, strength and dexterity.
    LogPlayerStats,
    /// Grant the test items and equip the first melee and ranged weapon.
    GiveDebugEquipment {
        /// Player instance.
        player: InstanceId,
    },
    /// Seed the hardcoded test journal topics.
    SeedTestJournal,
    /// Deal a melee hit to the npc instance `name` through the combat damage
    /// flow, exercising the hit reaction and the damage handling of any npc.
    DamageNpc {
        /// Npc script name, matched case-insensitively.
        name: String,
    },
    /// Send a `Goto` command to the npc flow named `name`.
    NpcGotoWaypoint {
        /// Npc script name.
        name: String,
        /// Target waypoint script name.
        waypoint: String,
    },
    /// Send a `UseMob` command to the npc flow named `name`.
    NpcUseMob {
        /// Npc script name.
        name: String,
        /// Mob scheme.
        scheme: String,
        /// Mob state.
        state: i32,
    },
}
