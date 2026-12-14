/// One animation event: `name` fires when the animation reaches `frame`.
#[derive(Debug, Clone)]
pub struct AnimationTriggerDef {
    pub frame: u32,
    pub name: String,
}

/// Combo timing of one attack animation: the end frame of every hit segment and
/// the frame ranges in which a press chains to the next segment.
#[derive(Debug, Clone, Default)]
pub struct AttackTimeline {
    pub hit_end: Vec<u32>,
    pub windows: Vec<(u32, u32)>,
}

impl AttackTimeline {
    /// Frame range in which a press chains the segment `combo_len`.
    pub fn window(&self, combo_len: usize) -> Option<(u32, u32)> {
        self.windows.get(combo_len).copied()
    }

    /// Whether `combo_len` has a following segment to chain into.
    pub fn can_chain(&self, combo_len: usize) -> bool {
        combo_len + 1 < self.hit_end.len()
    }

    /// Whether `frame` lies in any of the windows.
    pub fn contains_frame(&self, frame: f32) -> bool {
        self.windows
            .iter()
            .any(|(start, end)| (*start as f32) <= frame && frame < (*end as f32))
    }
}

/// One item slot event: the event `kind` runs at `frame`, placing `item` into
/// the skeleton `slot`. `kind` is the event type name (e.g. `ITEM_INSERT`).
#[derive(Debug, Clone)]
pub struct AnimationItemEventDef {
    pub frame: u32,
    pub kind: String,
    pub item: String,
    pub slot: String,
}

/// One sound effect of an animation: the sound definition `name` plays when the
/// animation reaches `frame`; `range` is the audible distance in world units.
#[derive(Debug, Clone)]
pub struct AnimationSoundDef {
    pub frame: u32,
    pub name: String,
    pub range: f32,
}
