//! Worker thread that runs script function calls off the Bevy schedule.
//!
//! The main thread pushes a [`CallScriptFunctMessage`] into the channel, the
//! worker owns a clone of the script vm handle and executes the function under
//! the same script mutex as main-thread calls. Function names are resolved to
//! symbol ids lazily and cached for the lifetime of the worker.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use bevy::log::{error, warn};
use bevy::prelude::Resource;

use super::component::ScriptResource;
use super::manager::ScriptManager;
use super::symbol_id::{FunctionId, InstanceId};

/// A script function to run on the worker thread.
#[derive(Debug, Clone)]
pub struct CallScriptFunctMessage {
    /// Daedalus function name, resolved and cached by the worker.
    pub function_name: String,
    /// Function arguments; only 0 and 2 arguments are supported by the guest
    /// call exports.
    pub args: Vec<i32>,
    /// Bound as script `self` before the call.
    pub self_instance: Option<InstanceId>,
    /// Bound as the current script instance before the call.
    pub instance: Option<InstanceId>,
}

#[derive(Resource)]
pub struct ScriptCallWorker {
    sender: Option<Sender<CallScriptFunctMessage>>,
    handle: Option<JoinHandle<()>>,
}

impl ScriptCallWorker {
    /// Spawns the worker thread for a loaded script.
    pub fn spawn(script: &ScriptResource) -> Self {
        let shared = script.shared_manager();
        let (sender, receiver) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("script-call-worker".to_string())
            .spawn(move || run_worker(shared, receiver))
            .expect("spawn script call worker thread");
        Self {
            sender: Some(sender),
            handle: Some(handle),
        }
    }

    pub fn send(&self, message: CallScriptFunctMessage) {
        let Some(sender) = &self.sender else {
            warn!(
                "script call worker is stopped, dropping function({}) call",
                message.function_name
            );
            return;
        };
        if let Err(error) = sender.send(message) {
            warn!("script call worker is gone: {error}");
        }
    }

    /// Sends a two-argument call binding `instance` as both script `self` and the
    /// current instance.
    pub fn call_instance_arg2(&self, function: &str, instance: InstanceId, arg1: i32, arg2: i32) {
        self.send(CallScriptFunctMessage {
            function_name: function.to_string(),
            args: vec![arg1, arg2],
            self_instance: Some(instance),
            instance: Some(instance),
        });
    }

    /// Stops the worker and waits for the call in flight to finish.
    pub fn shutdown(&mut self) {
        self.sender.take();
        let Some(handle) = self.handle.take() else {
            return;
        };
        if let Err(error) = handle.join() {
            warn!("script call worker panicked: {error:?}");
        }
    }
}

impl Drop for ScriptCallWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker(script: Arc<Mutex<ScriptManager>>, receiver: Receiver<CallScriptFunctMessage>) {
    let mut function_cache: HashMap<String, Option<FunctionId>> = HashMap::new();
    while let Ok(message) = receiver.recv() {
        let mut script = script.lock().unwrap_or_else(PoisonError::into_inner);
        let function = if let Some(function) = function_cache.get(&message.function_name).copied() {
            function
        } else {
            let function = script.try_get_function_id(&message.function_name);
            function_cache.insert(message.function_name.clone(), function);
            function
        };
        let Some(function_symbol_id) = function else {
            warn!(
                "script function({}) is not declared, worker call skipped",
                message.function_name
            );
            continue;
        };
        if let Some(self_instance) = message.self_instance {
            script.set_self(self_instance);
        }
        if let Some(instance) = message.instance {
            script.set_instance(instance);
        }
        let result = match message.args.as_slice() {
            [] => script.try_call_function(function_symbol_id),
            [arg0, arg1] => script.try_call_function_args2(function_symbol_id, *arg0, *arg1),
            args => {
                error!(
                    "script function({}) worker call has {} args, only 0 and 2 are supported",
                    message.function_name,
                    args.len()
                );
                continue;
            }
        };
        if let Err(error) = result {
            warn!(
                "script function({}) worker call failed: {error:?}",
                message.function_name
            );
        }
    }
}
