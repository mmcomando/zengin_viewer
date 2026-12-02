//! Script-side tuning constants shared with the world layer.

/// Default npc sight range in world units (meters).
pub const DEFAULT_SIGHT_RANGE_METERS: f32 = 20.0;

/// Radius within which an npc may pick or use a mob of a scheme, in world units
/// (meters). `OpenGothic` `availableMob` uses 1000 engine units.
pub const MOB_SEARCH_RADIUS: f32 = 10.0;

/// Distance within which an npc counts as using a mob or standing on a
/// freepoint, in world units (meters).
pub const MAX_AI_USE_DISTANCE: f32 = 1.5;

/// Radius within which an npc may pick a freepoint.
pub const FREEPOINT_SEARCH_RADIUS: f32 = 8.2;
