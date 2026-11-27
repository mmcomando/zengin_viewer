use std::sync::{PoisonError, RwLockWriteGuard};

use bevy::log::warn;
use daedalus_typed::{Item, Npc};

use crate::{ItemHandle, NpcHandle};

use super::super::bindings::exports::mmcomando::zengine_scripts::manage::SymbolKind;
use super::super::bindings::mmcomando::zengine_scripts::npc_scripts::Host;
use super::super::state::{NpcRuntime, RoutineFunctions};
use super::super::string_value::ShowString;
use super::super::symbol_id::{FunctionId, InstanceId, StringId, SymbolId};
use super::{ItemDisplayData, attribute_display_name};

mod display;
mod handles;
mod loading;
mod routines;
mod well_known;
