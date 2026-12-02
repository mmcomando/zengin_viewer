//! Dialog description types owned by the script data model.

use serde::{Deserialize, Serialize};

use crate::{FunctionId, InstanceId};

/// Root dialog option loaded from a `C_INFO` instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogRoot {
    /// Symbol of the `C_INFO` instance this root was loaded from.
    pub info_instance_id: Option<InstanceId>,
    /// Sequence function run when the option is picked.
    pub sequence_function_id: FunctionId,
    /// Visibility condition function, `None` when the root has none.
    pub condition_function_id: Option<FunctionId>,
    /// Script-defined ordering.
    pub order: i32,
    /// Option text.
    pub description: String,
    /// `C_INFO.important`.
    pub important: bool,
    /// `C_INFO.permanent`.
    pub permanent: bool,
    /// Selecting this root starts a trade with the npc after its lines play.
    pub trade: bool,
}

/// A sub dialog choice registered by `Info_AddChoice` for a `C_INFO` instance.
#[derive(Debug, Clone)]
pub struct DialogChoice {
    /// Choice text shown in the menu.
    pub description: String,
    /// Sequence function run when the choice is picked.
    pub sequence_function_id: FunctionId,
}
