/// One significance tier and how often its handles are evaluated.
#[derive(Debug, Clone, Copy)]
pub struct TierConfig {
    /// Handles with significance at or below this value belong to the tier.
    pub max_significance: f32,
    /// Ticks between evaluations; values below one are treated as one.
    pub period_frames: u32,
}

/// Thresholds and tier layout for [`ResidencyManager`](super::ResidencyManager).
#[derive(Debug, Clone)]
pub struct ResidencyConfig {
    /// A present handle despawns when significance exceeds this value.
    pub despawn_significance: f32,
    /// A stored handle spawns when significance falls below this value.
    pub spawn_significance: f32,
    /// Relative margin around tier edges, e.g. `0.05` for five percent.
    pub tier_hysteresis: f32,
    /// Tiers in ascending significance order; the first is evaluated most often.
    pub tiers: Vec<TierConfig>,
    /// Maximum handle evaluations per tick, zero for unlimited.
    pub frame_budget: usize,
}
