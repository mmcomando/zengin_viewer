use bevy::prelude::*;

use crate::MenuDefinition;

/// Loaded `menu_main` data, `None` when MENU.DAT could not be read.
#[derive(Resource, Default)]
pub struct MainMenuData(pub Option<MenuDefinition>);

/// Loaded `menu_savegame_load` data, `None` when it could not be projected.
#[derive(Resource, Default)]
pub struct LoadMenuData(pub Option<MenuDefinition>);
