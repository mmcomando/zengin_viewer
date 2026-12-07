#![forbid(unsafe_code)]
//! Simulation layer: Daedalus VM, script state and decisions.
//!
//! This crate must stay Bevy-free so the simulation can run without the ECS.
//! It depends on `zengin_protocol` for the shared vocabulary, `daedalus_typed`
//! for the script model and `wasmtime` for the guest component.
//!
//! Modules are private; every public item is re-exported at the crate root, so
//! each symbol has exactly one public path.

pub mod async_runtime;
mod bindings;
mod handles;
mod hash;
mod host;
mod inventory;
mod journal;
mod macros;
mod output;
mod signals;
mod snapshot;
mod stats;
mod tuning;
mod units;
mod worker;

pub mod flows;
pub mod manager;
pub mod state;

pub use daedalus_typed::ids::{
    FunctionId, InstanceId, ItemObjectId, ItemSymbolId, NpcObjectId, NpcSymbolId, StringId,
    SymbolId,
};
pub use handles::{ItemHandle, NpcHandle};
pub use inventory::Inventory;
pub use journal::{JournalAction, JournalManager, JournalSection, JournalStatus, JournalTopic};
pub use output::{
    NpcFlowCommand, NullScriptOutput, OverlayRequest, ScriptOutput, ScriptOutputHandle,
    ScriptOutputPort, SpawnRequest,
};
pub use signals::ScriptSignals;
pub use snapshot::{SavedBinding, SavedGuildAttitude, SavedValues, ScriptSnapshot};
pub use stats::ScriptCallStats;
pub use tuning::{
    DEFAULT_SIGHT_RANGE_METERS, FREEPOINT_SEARCH_RADIUS, MAX_AI_USE_DISTANCE, MOB_SEARCH_RADIUS,
};
pub use units::{horizontal_offset, to_world_units, to_zengin_units};
pub use worker::{
    CallFuture, CallScriptFunctMessage, ScriptCallError, ScriptWorker, ScriptWorkerHandle,
};
pub use zengin_protocol::{ShowString, StringCanon};

#[cfg(test)]
mod debug_zengin_scripts;
