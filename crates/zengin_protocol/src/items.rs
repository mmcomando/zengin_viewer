//! Item display data shared by the sim and the inventory UI.

/// Stats and info lines shown for one item in the inventory info panel.
#[derive(Debug, Clone, Default)]
pub struct ItemDisplayData {
    /// Summed damage of the item.
    pub damage_total: i32,
    /// Base value (`C_Item.value`).
    pub value: i32,
    /// `C_Item.description` flavor text, `None` when unset.
    pub description: Option<String>,
    /// Equip requirements as (attribute display name, value) pairs.
    pub requirements: Vec<(&'static str, i32)>,
    /// Generic info-box lines as (text, value) pairs, unset lines skipped.
    pub info_lines: Vec<(String, i32)>,
}
