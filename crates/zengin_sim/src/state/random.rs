use rand_mt::Mt;

/// Mersenne Twister generator backing `Hlp_Random`, fixed seed for
/// deterministic replays.
#[derive(Debug)]
pub struct ScriptRandom {
    rng: Mt,
}

impl Default for ScriptRandom {
    fn default() -> Self {
        Self {
            rng: Mt::new(0x9E37_79B9),
        }
    }
}

impl ScriptRandom {
    #[allow(clippy::should_implement_trait, reason = "internal rng helper")]
    pub fn next(&mut self) -> u32 {
        self.rng.next_u32()
    }
}

/// Mersenne Twister generator for combat rolls, with its own seed so damage
/// does not perturb [`ScriptRandom`].
#[derive(Debug)]
pub struct CombatRandom {
    rng: Mt,
}

impl Default for CombatRandom {
    fn default() -> Self {
        Self {
            rng: Mt::new(0xC0DE_5EED),
        }
    }
}

impl CombatRandom {
    /// Uniform integer in `0..bound`, `1` when `bound` is not positive.
    pub fn roll(&mut self, bound: i32) -> i32 {
        let bound = bound.max(1) as u32;
        (self.rng.next_u32() % bound) as i32
    }
}
