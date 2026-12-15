use bevy::prelude::*;

use zengin_protocol::{WeaponClass, WeaponKind, WeaponMode};

/// The animations the sequencer can desire, resolved to graph nodes.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesiredAnimation {
    /// Standing idle.
    Stand,
    /// Run loop.
    Run,
    /// Walk loop (`AI_SetWalkMode` with `NPC_WALK`).
    Walk,
    /// Sneak loop (`AI_SetWalkMode` with `NPC_SNEAK`).
    Sneak,
    /// One backwards jump-step (the engine's `Anim::MoveBack`).
    MoveBack,
    /// Bow fire: the reload loop, an arrow shot on every wrap.
    Fire,
    /// Melee attack: the scheme swing or combo animation; hits land on its
    /// optimal frames.
    MeleeAttack(MeleeAttackKind),
    /// Enemy wind-up parry: a short defensive pose with a block window.
    Parade,
    /// Turn in place towards the camera direction.
    Turn(TurnDirection),
    /// Death: the final lying pose, reached through the scheme's death
    /// transition when one exists.
    Dead,
    /// Knocked out: the wounded lying pose, reached through the scheme's
    /// wounded transition when one exists.
    Unconscious,
    /// Sideways run loop that keeps the facing.
    StrafeLeft,
    /// Sideways run loop that keeps the facing.
    StrafeRight,
}

/// Which way the model turns in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnDirection {
    Left,
    Right,
}

impl TurnDirection {
    /// Scheme relative turn animation names, best match first.
    fn candidates(self) -> &'static [&'static str] {
        match self {
            Self::Left => &["T_RUNTURNL", "T_FISTRUNTURNL"],
            Self::Right => &["T_RUNTURNR", "T_FISTRUNTURNR"],
        }
    }
}

/// Which melee attack animation to play; the animation scheme and weapon
/// class resolve the concrete animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeleeAttackKind {
    /// The weapon's default swing; for 1H weapons it is the right swing.
    Default,
    /// Skill dependent 1H combo animation, one hit per combo segment.
    Combo,
    /// Left swing.
    Left,
    /// Right swing, the same animation as [`Self::Default`] for 1H weapons.
    Right,
    /// Unarmed and claw attack, for schemes without weapon swings.
    Fist,
}

impl MeleeAttackKind {
    /// Scheme relative animation names this kind may resolve to, best match
    /// first; a scheme gets its first existing name. 1H schemes only have
    /// left/right swings, so the default one is the right swing.
    fn candidates(
        self,
        weapon_mode: WeaponMode,
        melee_class: Option<WeaponClass>,
    ) -> &'static [&'static str] {
        let two_handed =
            weapon_mode == WeaponMode::Melee && melee_class == Some(WeaponClass::TwoHanded);
        match self {
            Self::Default | Self::Right if two_handed => {
                &["T_2HATTACKR", "T_1HATTACKR", "S_FISTATTACK", "T_FISTATTACK"]
            }
            Self::Default | Self::Right => &["T_1HATTACKR", "S_FISTATTACK", "T_FISTATTACK"],
            Self::Combo if two_handed => {
                &["S_2HATTACK", "T_2HATTACKR", "S_FISTATTACK", "T_FISTATTACK"]
            }
            Self::Combo => &["S_1HATTACK", "T_1HATTACKR", "S_FISTATTACK", "T_FISTATTACK"],
            Self::Left if two_handed => {
                &["T_2HATTACKL", "T_1HATTACKL", "S_FISTATTACK", "T_FISTATTACK"]
            }
            Self::Left => &["T_1HATTACKL", "S_FISTATTACK", "T_FISTATTACK"],
            Self::Fist => &["S_FISTATTACK", "T_FISTATTACK"],
        }
    }
}

/// Parry pose candidates for the drawn weapon, then the unarmed fallback.
fn parade_candidates(
    weapon_mode: WeaponMode,
    melee_class: Option<WeaponClass>,
) -> &'static [&'static str] {
    let two_handed =
        weapon_mode == WeaponMode::Melee && melee_class == Some(WeaponClass::TwoHanded);
    match weapon_mode {
        WeaponMode::Melee if two_handed => &[
            "T_2HPARADE_0",
            "T_2HPARADE_0_A2",
            "T_2HPARADE_0_A3",
            "T_1HPARADE_0",
            "T_FISTPARADE_0",
        ],
        WeaponMode::Melee => &[
            "T_1HPARADE_0",
            "T_1HPARADE_0_A2",
            "T_1HPARADE_0_A3",
            "T_FISTPARADE_0",
        ],
        WeaponMode::Ranged => &["T_1HPARADE_0", "T_FISTPARADE_0"],
        WeaponMode::Fists => &["T_FISTPARADE_0"],
    }
}

/// Animation names of every melee swing, for recognizing attack animations.
pub(super) const MELEE_ATTACK_ANIMATIONS: &[&str] = &[
    "T_1HATTACKR",
    "T_1HATTACKL",
    "S_1HATTACK",
    "T_2HATTACKR",
    "T_2HATTACKL",
    "S_2HATTACK",
    "S_FISTATTACK",
    "T_FISTATTACK",
];

/// Animation names of every parry pose, for recognizing the defensive one-shots.
pub(super) const PARADE_ANIMATIONS: &[&str] = &[
    "T_1HPARADE_0",
    "T_1HPARADE_0_A2",
    "T_1HPARADE_0_A3",
    "T_2HPARADE_0",
    "T_2HPARADE_0_A2",
    "T_2HPARADE_0_A3",
    "T_FISTPARADE_0",
];

impl DesiredAnimation {
    /// Scheme relative animation names this state may resolve to, best match
    /// first. Humans use the `S_RUN`/`T_1HATTACKR` naming, creatures the
    /// `S_FISTRUN`/`S_FISTATTACK` one; a scheme gets its first existing name.
    pub(crate) fn candidates(
        self,
        weapon_mode: WeaponMode,
        melee_class: Option<WeaponClass>,
    ) -> &'static [&'static str] {
        match self {
            DesiredAnimation::Stand => stand_candidates(weapon_mode, melee_class),
            DesiredAnimation::Run => &["S_RUNL", "S_FISTRUNL", "S_FISTRUN", "S_FISTWALK"],
            DesiredAnimation::Walk => walk_candidates(weapon_mode),
            DesiredAnimation::Sneak => sneak_candidates(weapon_mode),
            DesiredAnimation::MoveBack => move_back_candidates(weapon_mode, melee_class, None),
            DesiredAnimation::Fire => &["T_BOWRELOAD"],
            DesiredAnimation::MeleeAttack(kind) => kind.candidates(weapon_mode, melee_class),
            DesiredAnimation::Parade => parade_candidates(weapon_mode, melee_class),
            DesiredAnimation::Turn(direction) => direction.candidates(),
            DesiredAnimation::Dead => &["S_DEAD", "S_DEADB"],
            DesiredAnimation::Unconscious => &["S_WOUNDED", "S_WOUNDEDB"],
            DesiredAnimation::StrafeLeft => strafe_candidates("L", weapon_mode),
            DesiredAnimation::StrafeRight => strafe_candidates("R", weapon_mode),
        }
    }
}

/// Standing idle candidates for the drawn weapon, then the unarmed and fist
/// fallbacks. The armed idle is the looping pose (`S_1HRUN`/`S_2HRUN`/
/// `S_BOWRUN`); reaching it from the unarmed idle walks the draw transition
/// (`T_RUN_2_1H` -> `S_1H` -> `T_1H_2_1HRUN`), so drawing a weapon plays the
/// draw animation.
fn stand_candidates(
    weapon_mode: WeaponMode,
    melee_class: Option<WeaponClass>,
) -> &'static [&'static str] {
    let two_handed =
        weapon_mode == WeaponMode::Melee && melee_class == Some(WeaponClass::TwoHanded);
    match weapon_mode {
        WeaponMode::Melee if two_handed => &[
            "S_2HRUN",
            "S_2H",
            "S_1HRUN",
            "S_RUN",
            "S_FISTRUN",
            "S_FISTRUNL",
            "S_FISTWALK",
        ],
        WeaponMode::Melee => &[
            "S_1HRUN",
            "S_1H",
            "S_RUN",
            "S_FISTRUN",
            "S_FISTRUNL",
            "S_FISTWALK",
        ],
        WeaponMode::Ranged => &[
            "S_BOWRUN",
            "S_BOW",
            "S_CBOWRUN",
            "S_CBOW",
            "S_RUN",
            "S_FISTRUN",
            "S_FISTRUNL",
            "S_FISTWALK",
        ],
        WeaponMode::Fists => &["S_RUN", "S_FISTRUN", "S_FISTRUNL", "S_FISTWALK"],
    }
}

/// Animation names of every sideways strafe loop, for recognizing them.
pub(super) const STRAFE_ANIMATIONS: &[&str] = &[
    "T_1HRUNSTRAFEL",
    "T_RUNSTRAFEL",
    "T_FISTRUNSTRAFEL",
    "T_BOWRUNSTRAFEL",
    "T_CBOWRUNSTRAFEL",
    "T_1HRUNSTRAFER",
    "T_RUNSTRAFER",
    "T_FISTRUNSTRAFER",
    "T_BOWRUNSTRAFER",
    "T_CBOWRUNSTRAFER",
];

/// Animation names of every jump-back step, for recognizing move-back
/// animations.
pub(super) const MOVE_BACK_ANIMATIONS: &[&str] = &[
    "T_1HJUMPB",
    "T_2HJUMPB",
    "T_BOWJUMPB",
    "T_CBOWJUMPB",
    "T_JUMPB",
    "T_FISTJUMPB",
    "T_FISTPARADEJUMPB",
];

/// Backwards jump-step candidates, best match first, mirroring the engine's
/// `Anim::MoveBack` resolution: the drawn weapon variant, then the generic and
/// fist fallbacks. `ranged_kind` only orders the bow/crossbow pair.
pub(crate) fn move_back_candidates(
    weapon_mode: WeaponMode,
    melee_class: Option<WeaponClass>,
    ranged_kind: Option<WeaponKind>,
) -> &'static [&'static str] {
    let two_handed =
        weapon_mode == WeaponMode::Melee && melee_class == Some(WeaponClass::TwoHanded);
    match weapon_mode {
        WeaponMode::Melee if two_handed => &["T_2HJUMPB", "T_JUMPB", "T_FISTJUMPB"],
        WeaponMode::Melee => &["T_1HJUMPB", "T_JUMPB", "T_FISTJUMPB"],
        WeaponMode::Ranged if ranged_kind == Some(WeaponKind::Crossbow) => {
            &["T_CBOWJUMPB", "T_BOWJUMPB", "T_JUMPB", "T_FISTJUMPB"]
        }
        WeaponMode::Ranged => &["T_BOWJUMPB", "T_CBOWJUMPB", "T_JUMPB", "T_FISTJUMPB"],
        WeaponMode::Fists => &["T_FISTPARADEJUMPB", "T_FISTJUMPB", "T_JUMPB"],
    }
}

/// Walk loop candidates for the drawn weapon, then the unarmed and fist
/// fallbacks (humans use `S_WALKL`, creatures `S_FISTWALKL`).
fn walk_candidates(weapon_mode: WeaponMode) -> &'static [&'static str] {
    match weapon_mode {
        WeaponMode::Melee => &["S_1HWALKL", "S_2HWALKL", "S_WALKL", "S_FISTWALKL"],
        WeaponMode::Ranged => &["S_BOWWALKL", "S_CBOWWALKL", "S_WALKL", "S_FISTWALKL"],
        WeaponMode::Fists => &["S_WALKL", "S_FISTWALKL"],
    }
}

/// Sneak loop candidates for the drawn weapon, then the unarmed and fist
/// fallbacks (humans use `S_SNEAKL`, creatures `S_FISTSNEAKL`).
fn sneak_candidates(weapon_mode: WeaponMode) -> &'static [&'static str] {
    match weapon_mode {
        WeaponMode::Melee => &["S_1HSNEAKL", "S_2HSNEAKL", "S_SNEAKL", "S_FISTSNEAKL"],
        WeaponMode::Ranged => &["S_BOWSNEAKL", "S_CBOWSNEAKL", "S_SNEAKL", "S_FISTSNEAKL"],
        WeaponMode::Fists => &["S_SNEAKL", "S_FISTSNEAKL"],
    }
}

/// Strafe loop candidates for the drawn weapon, then the unarmed and fist
/// fallbacks. `side` is the animation name suffix (`L` or `R`).
fn strafe_candidates(side: &str, weapon_mode: WeaponMode) -> &'static [&'static str] {
    match (side, weapon_mode) {
        ("L", WeaponMode::Melee) => &["T_1HRUNSTRAFEL", "T_RUNSTRAFEL", "T_FISTRUNSTRAFEL"],
        ("L", WeaponMode::Ranged) => &[
            "T_BOWRUNSTRAFEL",
            "T_CBOWRUNSTRAFEL",
            "T_RUNSTRAFEL",
            "T_FISTRUNSTRAFEL",
        ],
        ("L", WeaponMode::Fists) => &["T_FISTRUNSTRAFEL", "T_RUNSTRAFEL"],
        (_, WeaponMode::Melee) => &["T_1HRUNSTRAFER", "T_RUNSTRAFER", "T_FISTRUNSTRAFER"],
        (_, WeaponMode::Ranged) => &[
            "T_BOWRUNSTRAFER",
            "T_CBOWRUNSTRAFER",
            "T_RUNSTRAFER",
            "T_FISTRUNSTRAFER",
        ],
        (_, WeaponMode::Fists) => &["T_FISTRUNSTRAFER", "T_RUNSTRAFER"],
    }
}
