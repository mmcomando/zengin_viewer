//! Read models the sim publishes for the UI.
//!
//! UI systems consume these snapshots instead of querying script state.

use crate::{DialogRoot, FunctionId, InstanceId};

/// One selectable dialog option prepared for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogOption {
    /// Option text.
    pub description: String,
    /// Sequence function run when the option is picked.
    pub sequence_function_id: FunctionId,
    /// `C_INFO` instance the option came from, when it is a root.
    pub info_instance_id: Option<InstanceId>,
    /// Picking this option starts a trade after its lines play.
    pub trade: bool,
}

/// Snapshot of an open conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogModel {
    /// Npc the player talks to.
    pub npc_from: InstanceId,
    /// Player instance.
    pub npc_talk_to: InstanceId,
    /// Display name of the npc.
    pub npc_name: String,
    /// Current root options.
    pub options: Vec<DialogOption>,
}

impl DialogModel {
    /// Builds a model from the script root options.
    pub fn from_roots(
        npc_from: InstanceId,
        npc_talk_to: InstanceId,
        npc_name: impl Into<String>,
        roots: &[DialogRoot],
    ) -> Self {
        let options = roots
            .iter()
            .map(|root| DialogOption {
                description: root.description.clone(),
                sequence_function_id: root.sequence_function_id,
                info_instance_id: root.info_instance_id,
                trade: root.trade,
            })
            .collect();
        Self {
            npc_from,
            npc_talk_to,
            npc_name: npc_name.into(),
            options,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DialogRoot, FunctionId, InstanceId};

    #[test]
    fn dialog_model_projects_roots_into_options() {
        let npc = InstanceId::first();
        let player = npc.next().expect("next instance id");
        let roots = [DialogRoot {
            info_instance_id: None,
            sequence_function_id: FunctionId::new(1).expect("function id"),
            condition_function_id: None,
            order: 0,
            description: "Hello".to_string(),
            important: false,
            permanent: false,
            trade: false,
        }];

        let model = DialogModel::from_roots(npc, player, "Nameless", &roots);
        assert_eq!(model.options.len(), 1);
        assert_eq!(model.options[0].description, "Hello");
    }
}
