#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Shared contract between the simulation layer and the ECS world.
//!
//! This crate is data only: IDs, time, world facts, events, effects, read
//! models and typed channel endpoints. It must not depend on Bevy, wasmtime or
//! either side of the boundary.
//!
//! Modules are private; every public item is re-exported at the crate root, so
//! each symbol has exactly one public path (`zengin_protocol::SimEffect`, not
//! also `zengin_protocol::effects::SimEffect`).

mod actions;
mod body;
mod combat;
mod debug;
mod dialog;
mod effects;
mod events;
mod facts;
mod input;
mod items;
mod journal;
mod models;
mod ports;
mod routine;
mod text;
mod time;
mod weapons;

pub use actions::{ActionCommand, NpcFlowCommand, OverlayRequest};
pub use body::{
    BS_FLAG_FREEHANDS, BS_FLAG_INTERRUPTABLE, BS_ITEMINTERACT, BS_LIE, BS_SIT, BS_STAND,
};
pub use combat::AttackKind;
pub use daedalus_typed::ids::{
    FunctionId, InstanceId, ItemObjectId, ItemSymbolId, NpcObjectId, NpcSymbolId, StringId,
    SymbolId,
};
pub use debug::DebugCommand;
pub use dialog::{DialogChoice, DialogExecuted, DialogLine, DialogRoot};
pub use effects::{
    DamageOutcome, ItemSpawnFacts, ItemVisual, MobBodyState, MobRoutine, MobSnapshot,
    MobUseOutcome, NpcSpawnFacts, NpcSpawnRoutine, PlayerSpawnFacts, SimControl, SimEffect,
};
pub use events::{ActionResult, DialogEvent, HitEvent, SimEvent};
pub use facts::{
    GameTimeFacts, InteractionFacts, NpcFacts, PerceptionFacts, PlayerFacts, WorldFacts,
};
pub use input::ScriptInputAction;
pub use items::ItemDisplayData;
pub use journal::{JournalAction, JournalSection, JournalStatus, JournalTopic};
pub use models::{DialogModel, DialogOption};
pub use ports::{
    ControlReceiver, ControlSender, EffectReceiver, EffectSender, EventReceiver, EventSender,
    control_channel, effect_channel, event_channel,
};
pub use routine::{RoutineEntry, TALENTS_MAX};
pub use text::{ShowString, StringCanon};
pub use time::{ActionSeq, Epoch, Tick};
pub use weapons::{WeaponClass, WeaponKind, WeaponMode};
