//! MENU.DAT-driven menu screens as the GUI consumes them, and the seam that
//! projects them.
//!
//! Projection runs a Daedalus vm, so the provider is installed by
//! `zengin_app` as a [`MenuSource`]; the GUI only reads the resolved data.

use std::sync::Arc;

use bevy::prelude::{Resource, World};
use daedalus_typed::{
    MENU_ITEM_FLAG_ONLY_IN_GAME, MENU_ITEM_FLAG_ONLY_OUT_GAME, MENU_ITEM_FLAG_SELECTABLE,
};
use zengin_protocol::FunctionId;

/// A loaded menu screen with its item instances.
#[derive(Debug, Clone, Default)]
pub struct MenuDefinition {
    pub back_pic: Option<String>,
    /// `C_Menu.musicTheme` instance name, if the screen defines one.
    pub music_theme: Option<String>,
    pub pos: (i32, i32),
    pub dim: (i32, i32),
    pub alpha: u8,
    pub flags: i32,
    /// Index into the source `items[]` array, see [`MenuItemDefinition::slot`].
    pub default_out_game: usize,
    /// Index into the source `items[]` array, see [`MenuItemDefinition::slot`].
    pub default_in_game: usize,
    pub items: Vec<MenuItemDefinition>,
}

/// A loaded menu item instance referenced by a menu screen.
#[derive(Debug, Clone, Default)]
pub struct MenuItemDefinition {
    /// Index of the item in the menu screen's `items[]` array.
    pub slot: usize,
    pub name: String,
    pub kind: i32,
    /// Full `text[]` array; unset entries are empty strings.
    pub text: Vec<String>,
    pub back_pic: Option<String>,
    pub font_name: Option<String>,
    pub flags: i32,
    pub pos: (i32, i32),
    pub dim: (i32, i32),
    /// List box inner frame size in menu units.
    pub frame_size: (i32, i32),
    pub alpha: u8,
    /// Non-`SEL_ACTION_UNDEF` entries with their matching `onSelAction_S` text.
    pub on_sel_action: Vec<(i32, String)>,
    /// Full `onEventAction[]` array indexed by `MENU_EVENT_*`.
    pub on_event_action: Vec<Option<FunctionId>>,
}

impl MenuItemDefinition {
    pub fn is_selectable(&self) -> bool {
        self.flags & MENU_ITEM_FLAG_SELECTABLE != 0
    }

    pub fn is_only_in_game(&self) -> bool {
        self.flags & MENU_ITEM_FLAG_ONLY_IN_GAME != 0
    }

    pub fn is_only_out_game(&self) -> bool {
        self.flags & MENU_ITEM_FLAG_ONLY_OUT_GAME != 0
    }

    pub fn title(&self) -> &str {
        self.text.first().map_or_default(String::as_str)
    }

    /// Wrapped text of the original menu scripts (`text[0]` and continuation
    /// lines).
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.text
            .iter()
            .map(String::as_str)
            .skip(1)
            .take_while(|text| !text.is_empty())
    }
}

/// Projection of MENU.DAT sections into [`MenuDefinition`]s.
pub trait MenuSource: Send + Sync {
    /// `None` when the section is missing or is not a `c_menu` instance.
    fn load_section(&self, section_name: &str) -> Option<MenuDefinition>;

    /// `None` when the variable is unset or empty.
    fn string_variable(&self, symbol_name: &str) -> Option<String>;
}

/// The [`MenuSource`] installed by the application wiring.
#[derive(Resource, Clone)]
pub struct MenuSourceHandle(Arc<dyn MenuSource>);

impl MenuSourceHandle {
    pub fn new(source: impl MenuSource + 'static) -> Self {
        Self(Arc::new(source))
    }
}

impl MenuSource for MenuSourceHandle {
    fn load_section(&self, section_name: &str) -> Option<MenuDefinition> {
        self.0.load_section(section_name)
    }

    fn string_variable(&self, symbol_name: &str) -> Option<String> {
        self.0.string_variable(symbol_name)
    }
}

/// Returns the installed menu source. When MENU.DAT is unavailable the app
/// reports it once at startup, so callers only insert their empty data.
pub fn ensure_menu_source(world: &World) -> Option<MenuSourceHandle> {
    world.get_resource::<MenuSourceHandle>().cloned()
}
