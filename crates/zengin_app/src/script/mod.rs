//! Script host adapters: the vm, the worker thread, the sim runtime and the
//! bridge that mirrors script state into the ECS through `zengin_world`.

pub(crate) mod async_runtime;
pub(crate) mod bevy_messages;
pub(crate) mod bridge;
pub(crate) mod component;
pub(crate) mod control;
pub(crate) mod journal;
pub(crate) mod manager;
pub(crate) mod menu;
pub(crate) mod messages;
pub(crate) mod output;
pub(crate) mod runtime_systems;
pub(crate) mod state;
pub(crate) mod string_value;
pub(crate) mod symbol_id;
pub(crate) mod worker;
