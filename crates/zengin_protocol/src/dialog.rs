//! Dialog description types owned by the script data model.

use serde::{Deserialize, Serialize};

use crate::{FunctionId, InstanceId, StringCanon, StringId};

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

/// One dialog line produced by `AI_Output`.
#[derive(Debug, Clone)]
pub struct DialogLine {
    /// Speaker instance.
    pub npc_a: InstanceId,
    /// Listener instance.
    pub npc_b: InstanceId,
    /// String id of the line block.
    pub line_id: StringId,
    /// Canonical (lowercased) name of the line block.
    pub line_str: StringCanon,
}

/// Outputs of one executed dialog option.
#[derive(Debug, Clone)]
pub struct DialogExecuted {
    /// Npc the dialog belongs to.
    pub npc_talk_to: InstanceId,
    /// Sequence function that ran.
    pub sequence_function_id: FunctionId,
    /// Source `C_INFO` instance, when the option is a root.
    pub info_instance_id: Option<InstanceId>,
    /// The option starts a trade after its lines play.
    pub trade: bool,
    /// Lines produced by the sequence.
    pub lines: Vec<DialogLine>,
    /// Sub choices registered by the sequence.
    pub sub_choices: Vec<DialogChoice>,
    /// The sequence requested the dialog to close.
    pub close: bool,
}
