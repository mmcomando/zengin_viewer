//! `PERC_*` perception ids used by `Npc_PercEnable` and the engine dispatch.

/// `PERC_ASSESSPLAYER`, starts npc initiated dialogs (`b_assessplayer`).
pub const PERC_ASSESSPLAYER: i32 = 1;

/// `PERC_ASSESSENEMY`, the perception that starts a fight.
pub const PERC_ASSESSENEMY: i32 = 2;

/// `PERC_ASSESSMURDER`, delivered to nearby npcs when they witness a kill.
pub const PERC_ASSESSMURDER: i32 = 6;

/// `PERC_ASSESSDEFEAT`, delivered to nearby npcs when they witness a knockout.
pub const PERC_ASSESSDEFEAT: i32 = 7;

/// `PERC_ASSESSDAMAGE`, delivered to the victim of a damage event.
pub const PERC_ASSESSDAMAGE: i32 = 8;

/// `PERC_ASSESSOTHERSDAMAGE`, delivered to nearby npcs on a damage event.
pub const PERC_ASSESSOTHERSDAMAGE: i32 = 9;

/// `PERC_ASSESSFIGHTSOUND`, the "a fight is happening" cue (`b_assessfightsound`).
pub const PERC_ASSESSFIGHTSOUND: i32 = 13;

/// `PERC_ASSESSQUIETSOUND`, a footstep or other quiet noise. Sleeping npcs use
/// it to wake (`b_mm_assessquietsound_sleep`).
pub const PERC_ASSESSQUIETSOUND: i32 = 14;
