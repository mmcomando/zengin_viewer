//! Projection of the typed `C_MENU` / `C_MENU_ITEM` instance data.

use daedalus_typed::{Menu, MenuItem};

use super::ScriptManager;
use crate::InstanceId;

impl ScriptManager {
    /// Projects the `C_MENU` fields of a menu section object.
    pub fn get_menu_info(&mut self, instance: InstanceId) -> Option<Menu> {
        self.store.data().typed.menu(instance.value() as u32)
    }

    /// Projects the `C_MENU_ITEM` fields of a menu item object.
    pub fn get_menu_item_info(&mut self, instance: InstanceId) -> Option<MenuItem> {
        self.store.data().typed.menu_item(instance.value() as u32)
    }
}
