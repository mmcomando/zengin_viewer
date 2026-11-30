//! Flow runtime: executes async gameplay flows on a dedicated thread.
//!
//! Flows never touch the script vm directly. They submit operations through
//! `ScriptWorkerHandle` and await the typed result, so a long script call
//! suspends only that flow while the runtime keeps serving timers, input and
//! other flows. Flow futures return `ScriptCallError` so `?` composes.

mod context;
mod executor;
mod futures;
mod runtime;
mod shared;
mod types;

pub use context::{ScriptRuntimeContext, send_log_line};
pub use futures::NpcWake;
pub use runtime::ScriptFlowRuntime;
pub use types::{
    ActionCommand, NpcEvent, ScriptDamageEvent, ScriptDialogEvent, ScriptInputAction, ScriptTaskId,
};
