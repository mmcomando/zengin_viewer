//! Semantic model of the G2 `C_ITEMREACT` item trade reaction class.

use super::access::ScriptVmAccess;
use super::registry::FieldSlot;

/// `C_ITEMREACT` members modeled by the host. G2 scripts neither instantiate
/// nor access item reaction objects, so the class has no modeled fields.
#[derive(Debug, Default, Clone)]
pub struct ItemReact;

pub(crate) const FIELD_SLOTS: &[FieldSlot] = &[];

impl ScriptVmAccess for ItemReact {
    fn read(&self, _offset: u32, _element: u32) -> Option<i32> {
        None
    }

    fn write(&mut self, _offset: u32, _element: u32, _value: i32) -> bool {
        false
    }
}
