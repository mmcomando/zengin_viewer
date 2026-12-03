//! NPC fighter tactic tables (`FIGHT.DAT`) shared by npc combat.

use bevy::prelude::*;
use daedalus_typed::FightAiTables;

/// Fighter tactic tables, empty when the file could not be read.
#[derive(Resource, Debug, Default)]
pub struct FightAiResource(pub FightAiTables);
