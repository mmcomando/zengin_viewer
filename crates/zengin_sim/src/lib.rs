#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Simulation layer: Daedalus VM, script state and decisions.
//!
//! This crate must stay Bevy-free so the simulation can run without the ECS.
//! It depends on `zengin_protocol` for the shared vocabulary, `daedalus_typed`
//! for the script model and `wasmtime` for the guest component.
//!
//! Modules are private; every public item is re-exported at the crate root, so
//! each symbol has exactly one public path.

mod inventory;
mod journal;
mod output;
mod signals;
mod string_value;
mod symbol_id;

pub use inventory::Inventory;
pub use journal::{JournalAction, JournalManager, JournalSection, JournalStatus, JournalTopic};
pub use output::{
    NpcFlowCommand, NullScriptOutput, OverlayRequest, ScriptOutput, ScriptOutputPort, SpawnRequest,
};
pub use signals::ScriptSignals;
pub use string_value::{ShowString, StringCanon};
pub use symbol_id::{
    FunctionId, InstanceId, ItemObjectId, ItemSymbolId, NpcObjectId, NpcSymbolId, StringId,
    SymbolId,
};
