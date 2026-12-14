//! `FIGHT.DAT` fighter tactic tables as plain data.

/// Number of move slots of `C_FIGHTAI.MOVE`.
pub const FIGHT_AI_MOVES: usize = 6;

/// One `C_FIGHTAI.MOVE` entry, numbered like the `MOVE_*` script constants.
#[expect(clippy::exhaustive_enums, reason = "MOVE_* constants are fixed")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FightAiMove {
    /// `MOVE_RUN`: run towards the opponent.
    Run,
    /// `MOVE_RUNBACK`: run backwards.
    RunBack,
    /// `MOVE_JUMPBACK`: jump backwards.
    JumpBack,
    /// `MOVE_TURN`: turn towards the opponent.
    Turn,
    /// `MOVE_STRAFE`: strafe to the side.
    Strafe,
    /// `MOVE_ATTACK`: the weapon's default attack.
    Attack,
    /// `MOVE_SIDEATTACK`: left, then right swing.
    SideAttack,
    /// `MOVE_FRONTATTACK`: a random side swing followed by the default one.
    FrontAttack,
    /// `MOVE_TRIPLEATTACK`: three swing combo.
    TripleAttack,
    /// `MOVE_WHIRLATTACK`: four swing combo.
    WhirlAttack,
    /// `MOVE_MASTERATTACK`: six swing combo.
    MasterAttack,
    /// `MOVE_TURNTOHIT`: turn into the hit.
    TurnToHit,
    /// `MOVE_PARADE`: block.
    Parade,
    /// `MOVE_STANDUP`: get up.
    StandUp,
    /// `MOVE_WAIT`: wait.
    Wait,
    /// `MOVE_WAIT_LONGER`: wait longer.
    WaitLonger,
    /// `MOVE_WAIT_EXT`: extended wait.
    WaitExt,
}

impl FightAiMove {
    /// Move for a raw `C_FIGHTAI.MOVE` value, `None` for the unset slot (`0`)
    /// and for values this build does not know.
    #[must_use]
    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            1 => Some(Self::Run),
            2 => Some(Self::RunBack),
            3 => Some(Self::JumpBack),
            4 => Some(Self::Turn),
            5 => Some(Self::Strafe),
            6 => Some(Self::Attack),
            7 => Some(Self::SideAttack),
            8 => Some(Self::FrontAttack),
            9 => Some(Self::TripleAttack),
            10 => Some(Self::WhirlAttack),
            11 => Some(Self::MasterAttack),
            15 => Some(Self::TurnToHit),
            17 => Some(Self::Parade),
            18 => Some(Self::StandUp),
            19 => Some(Self::Wait),
            23 => Some(Self::WaitLonger),
            24 => Some(Self::WaitExt),
            _ => None,
        }
    }

    /// Whether the move is a melee attack with a swing trace.
    #[must_use]
    pub fn is_attack(self) -> bool {
        matches!(
            self,
            Self::Attack
                | Self::SideAttack
                | Self::FrontAttack
                | Self::TripleAttack
                | Self::WhirlAttack
                | Self::MasterAttack
        )
    }
}

/// Move pools of `FIGHT.DAT` indexed by `C_Npc.fight_tactic`.
#[derive(Debug, Default, Clone)]
pub struct FightAiTables {
    focus: Vec<Vec<FightAiMove>>,
    enemy_prehit: Vec<Vec<FightAiMove>>,
}

impl FightAiTables {
    /// Builds the tables from one move pool per tactic index.
    #[must_use]
    pub fn new(focus: Vec<Vec<FightAiMove>>, enemy_prehit: Vec<Vec<FightAiMove>>) -> Self {
        Self {
            focus,
            enemy_prehit,
        }
    }

    /// Focused-enemy attack pool of a tactic, empty for unknown tactics and
    /// for tactics whose table has no entries.
    #[must_use]
    pub fn focus_moves(&self, tactic: i32) -> &[FightAiMove] {
        pool(&self.focus, tactic)
    }

    /// Reactions to an enemy winding up its attack (`FA_ENEMY_PREHIT_*`), empty
    /// for unknown tactics and for tactics whose table has no entries.
    #[must_use]
    pub fn enemy_prehit_moves(&self, tactic: i32) -> &[FightAiMove] {
        pool(&self.enemy_prehit, tactic)
    }
}

fn pool(pools: &[Vec<FightAiMove>], tactic: i32) -> &[FightAiMove] {
    usize::try_from(tactic)
        .ok()
        .and_then(|tactic| pools.get(tactic))
        .map_or(&[], Vec::as_slice)
}
