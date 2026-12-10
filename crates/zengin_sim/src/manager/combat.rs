//! Gothic II damage formula, detached from the script VM.

use daedalus_typed::{
    DAM_BLUNT, DAM_INVALID, DAMAGE_TYPES, HITCHANCE_MAX, ITEM_2HD_AXE, ITEM_2HD_SWD, TALENT_1H,
    TALENT_2H, TALENT_UNKNOWN,
};

use crate::state::WeaponMode;
use crate::{InstanceId, ItemObjectId};

use crate::host::ATT_HOSTILE;

use super::ScriptManager;

/// Gothic II floors every hit at this damage after protection.
const MIN_DAMAGE: i32 = 5;

/// `GIL_SEPERATOR_HUM`, guilds below it are humans.
const GIL_SEPARATOR_HUMAN: i32 = 16;
/// `GIL_SEPERATOR_ORC`, guilds up to it are monsters.
const GIL_SEPARATOR_ORC: i32 = 58;

/// Upper bound of the melee hit-chance roll.
const HIT_CHANCE_BOUND: i32 = 100;

/// Attacker stats of one damage calculation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DamageStats {
    /// `C_Npc.attribute[ATR_STRENGTH]`.
    pub strength: i32,
    /// `C_Npc.attribute[ATR_DEXTERITY]`.
    pub dexterity: i32,
    /// `C_Npc.hitchance` indexed by talent.
    pub hitchance: [i32; HITCHANCE_MAX],
    /// `C_Npc.damage` by damage type.
    pub damage: [i32; DAMAGE_TYPES],
    /// `C_Npc.damagetype` bitmask.
    pub damagetype: i32,
    /// Monster guild range (`Npc::isMonster`).
    pub is_monster: bool,
}

/// Drawn weapon stats of one damage calculation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeaponStats {
    /// `C_Item.damagetotal`.
    pub damage_total: i32,
    /// `C_Item.damage` by damage type.
    pub damage: [i32; DAMAGE_TYPES],
    /// `C_Item.damagetype` bitmask.
    pub damagetype: i32,
    /// `C_Item.flags` carries `ITEM_2HD_SWD` or `ITEM_2HD_AXE`.
    pub two_handed: bool,
}

pub use zengin_protocol::AttackKind;

/// Damage of one melee hit, `crit_roll` is the attacker's 0..100 roll before
/// the hit-chance check.
pub fn melee_damage(
    attacker: &DamageStats,
    weapon: Option<&WeaponStats>,
    protection: &[i32; DAMAGE_TYPES],
    crit_roll: i32,
) -> i32 {
    let dtype = damage_mask(weapon.map_or(attacker.damagetype, |weapon| weapon.damagetype));
    let talent = match weapon {
        Some(weapon) if weapon.two_handed => TALENT_2H,
        Some(_) => TALENT_1H,
        None => TALENT_UNKNOWN,
    };
    // Regular monsters without a weapon always land critical hits.
    let crit_roll = if attacker.is_monster && weapon.is_none() {
        -1
    } else {
        crit_roll
    };
    let crit = attacker.hitchance.get(talent).copied().unwrap_or(0) > crit_roll;
    let damage = combined_damage(attacker, weapon);

    let mut total = 0;
    for index in 0..DAMAGE_TYPES {
        if dtype & (1 << index) == 0 {
            continue;
        }
        let mut value = (attacker.strength + damage[index] - protection[index]).max(0);
        if !crit {
            value = (value - 1) / 10;
        }
        if protection[index] >= 0 {
            total += value;
        }
    }
    total.max(MIN_DAMAGE)
}

/// Damage of one ranged hit: dexterity plus weapon damage, no hit-chance roll.
pub fn ranged_damage(
    attacker: &DamageStats,
    weapon: &WeaponStats,
    protection: &[i32; DAMAGE_TYPES],
) -> i32 {
    let dtype = damage_mask(weapon.damagetype);
    let damage = combined_damage(attacker, Some(weapon));

    let mut total = 0;
    for index in 0..DAMAGE_TYPES {
        if dtype & (1 << index) == 0 {
            continue;
        }
        let value = (attacker.dexterity + damage[index] - protection[index]).max(0);
        if protection[index] >= 0 {
            total += value;
        }
    }
    total.max(MIN_DAMAGE)
}

/// An npc without a damage type fights with blunt damage.
fn damage_mask(damagetype: i32) -> i32 {
    if damagetype == DAM_INVALID {
        DAM_BLUNT
    } else {
        damagetype
    }
}

/// `C_Npc.damage` plus the drawn weapon.
fn combined_damage(attacker: &DamageStats, weapon: Option<&WeaponStats>) -> [i32; DAMAGE_TYPES] {
    let mut damage = attacker.damage;
    let Some(weapon) = weapon else {
        return damage;
    };
    let mask = damage_mask(weapon.damagetype);
    for index in 0..DAMAGE_TYPES {
        damage[index] += weapon.damage[index];
        if mask & (1 << index) != 0 {
            damage[index] += weapon.damage_total;
        }
    }
    damage
}

impl ScriptManager {
    /// Final damage of one hit, `None` when the attacker or victim has no typed
    /// `C_Npc` record.
    pub fn combat_damage(
        &mut self,
        attacker: InstanceId,
        victim: InstanceId,
        kind: AttackKind,
    ) -> Option<i32> {
        let stats = self.damage_stats(attacker)?;
        let protection = self.npc_data(victim.value() as u32)?.protection;
        match kind {
            AttackKind::Melee => {
                let weapon = self
                    .drawn_melee_weapon(attacker)
                    .and_then(|weapon| self.weapon_stats(weapon.instance()));
                let crit_roll = self.store.data_mut().combat_rng.roll(HIT_CHANCE_BOUND);
                Some(melee_damage(
                    &stats,
                    weapon.as_ref(),
                    &protection,
                    crit_roll,
                ))
            }
            AttackKind::Ranged(weapon) => {
                let weapon = self.weapon_stats(weapon)?;
                Some(ranged_damage(&stats, &weapon, &protection))
            }
        }
    }

    /// Whether a hit knocks the victim out instead of killing it, following
    /// `Npc::checkHealth`: a human victim at or below one hitpoint survives a
    /// non-lethal (melee) hit when its permanent attitude to the attacker is
    /// not hostile. Ranged hits are lethal.
    pub fn is_knockout(
        &self,
        victim: InstanceId,
        attacker: InstanceId,
        kind: AttackKind,
        hitpoints: i32,
    ) -> bool {
        if hitpoints > 1 || !matches!(kind, AttackKind::Melee) {
            return false;
        }
        let Some(npc) = self.npc_data(victim.value() as u32) else {
            return false;
        };
        if npc.guild >= GIL_SEPARATOR_HUMAN {
            return false;
        }
        self.store.data().npc_attitude(victim, attacker, false) != ATT_HOSTILE
    }

    fn damage_stats(&self, npc: InstanceId) -> Option<DamageStats> {
        let data = self.npc_data(npc.value() as u32)?;
        Some(DamageStats {
            strength: data.strength,
            dexterity: data.dexterity,
            hitchance: data.hitchance,
            damage: data.damage,
            damagetype: data.damagetype,
            is_monster: is_monster_guild(data.guild),
        })
    }

    fn weapon_stats(&self, item: InstanceId) -> Option<WeaponStats> {
        let data = self.item_data(item.value() as u32)?;
        Some(WeaponStats {
            damage_total: data.damage_total,
            damage: data.damage,
            damagetype: data.damagetype,
            two_handed: data.flags & (ITEM_2HD_SWD | ITEM_2HD_AXE) != 0,
        })
    }

    fn drawn_melee_weapon(&self, npc: InstanceId) -> Option<ItemObjectId> {
        let state = self.npc_state(npc)?;
        (state.equipment.weapon_mode == Some(WeaponMode::Melee))
            .then_some(state.equipment.melee)
            .flatten()
    }
}

fn is_monster_guild(guild: i32) -> bool {
    GIL_SEPARATOR_HUMAN < guild && guild < GIL_SEPARATOR_ORC
}

#[cfg(test)]
mod tests {
    use daedalus_typed::{DAM_EDGE, DAM_INDEX_BARRIER, DAM_INDEX_BLUNT, PROT_EDGE};

    use super::*;

    fn attacker() -> DamageStats {
        DamageStats {
            strength: 10,
            dexterity: 10,
            damagetype: DAM_EDGE,
            ..Default::default()
        }
    }

    fn weapon() -> WeaponStats {
        WeaponStats {
            damage_total: 20,
            damagetype: DAM_EDGE,
            ..Default::default()
        }
    }

    fn protection() -> [i32; DAMAGE_TYPES] {
        [0; DAMAGE_TYPES]
    }

    #[test]
    fn melee_adds_strength_and_weapon_damage() {
        let attacker = DamageStats {
            hitchance: [0, 100, 0, 0, 0],
            ..attacker()
        };
        assert_eq!(
            melee_damage(&attacker, Some(&weapon()), &protection(), 50),
            30
        );
    }

    #[test]
    fn melee_subtracts_protection() {
        let attacker = DamageStats {
            hitchance: [0, 100, 0, 0, 0],
            ..attacker()
        };
        let mut protection = protection();
        protection[PROT_EDGE] = 15;
        assert_eq!(
            melee_damage(&attacker, Some(&weapon()), &protection, 50),
            15
        );
    }

    #[test]
    fn melee_non_crit_reduces_to_a_tenth() {
        let attacker = DamageStats {
            strength: 100,
            hitchance: [0, 0, 0, 0, 0],
            ..attacker()
        };
        assert_eq!(
            melee_damage(&attacker, Some(&weapon()), &protection(), 0),
            11
        );
    }

    #[test]
    fn melee_floors_at_minimum_damage() {
        let attacker = DamageStats {
            hitchance: [0, 100, 0, 0, 0],
            ..attacker()
        };
        let mut protection = protection();
        protection[PROT_EDGE] = 100;
        assert_eq!(melee_damage(&attacker, Some(&weapon()), &protection, 50), 5);
    }

    #[test]
    fn unarmed_monster_always_crits_with_natural_damage() {
        let attacker = DamageStats {
            strength: 30,
            damagetype: DAM_EDGE,
            is_monster: true,
            ..Default::default()
        };
        assert_eq!(melee_damage(&attacker, None, &protection(), 99), 30);
    }

    #[test]
    fn unarmed_human_falls_back_to_blunt_and_uses_talent_zero() {
        let mut damage = [0; DAMAGE_TYPES];
        damage[DAM_INDEX_BLUNT] = 2;
        let attacker = DamageStats {
            strength: 10,
            hitchance: [100, 0, 0, 0, 0],
            damagetype: DAM_INVALID,
            damage,
            ..Default::default()
        };
        let mut protection = protection();
        protection[PROT_EDGE] = 100;
        assert_eq!(melee_damage(&attacker, None, &protection, 50), 12);
    }

    #[test]
    fn two_handed_weapon_uses_the_two_handed_talent() {
        let attacker = DamageStats {
            hitchance: [0, 0, 100, 0, 0],
            ..attacker()
        };
        let weapon = WeaponStats {
            two_handed: true,
            ..weapon()
        };
        assert_eq!(
            melee_damage(&attacker, Some(&weapon), &protection(), 50),
            30
        );
    }

    #[test]
    fn weapon_damage_in_other_damage_types_is_ignored() {
        let attacker = DamageStats {
            hitchance: [0, 100, 0, 0, 0],
            ..attacker()
        };
        let mut damage = [0; DAMAGE_TYPES];
        damage[DAM_INDEX_BARRIER] = 100;
        let weapon = WeaponStats { damage, ..weapon() };
        assert_eq!(
            melee_damage(&attacker, Some(&weapon), &protection(), 50),
            30
        );
    }

    #[test]
    fn ranged_uses_dexterity_instead_of_strength() {
        let attacker = DamageStats {
            strength: 100,
            dexterity: 10,
            ..attacker()
        };
        assert_eq!(ranged_damage(&attacker, &weapon(), &protection()), 30);
    }

    #[test]
    fn ranged_subtracts_protection_and_floors_at_minimum_damage() {
        let mut protection = protection();
        protection[PROT_EDGE] = 100;
        assert_eq!(ranged_damage(&attacker(), &weapon(), &protection), 5);
    }

    #[test]
    fn monster_guild_range_matches_the_engine() {
        assert!(!is_monster_guild(16));
        assert!(is_monster_guild(17));
        assert!(is_monster_guild(57));
        assert!(!is_monster_guild(58));
    }
}
