//! Script worker: runs script operations on a dedicated thread.
//!
//! The worker owns the script vm mutex and executes one operation at a time in
//! FIFO order. Flows submit a closure and await the typed result; fire-and-forget
//! callers queue a named function call. Host imports still push their messages
//! through [`ScriptMessages`](super::state::ScriptMessages) stored in the vm.

use std::collections::HashMap;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread::{self, JoinHandle};

use bevy::log::{error, warn};
use bevy::prelude::Resource;

use super::component::ScriptResource;
use super::manager::ScriptManager;
use super::symbol_id::{FunctionId, InstanceId};

/// Runs the `g_picklock` hook on the worker thread.
pub(crate) fn send_picklock(
    worker: &ScriptCallWorker,
    player: InstanceId,
    success: bool,
    broken: bool,
) {
    worker.call_instance_arg2("g_picklock", player, i32::from(success), i32::from(broken));
}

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

/// Failure of an awaited script operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptCallError {
    WorkerStopped,
    Panicked,
}

type WorkerOperation = Box<dyn FnOnce(&mut ScriptManager) + Send + 'static>;

enum WorkerCommand {
    Call(CallScriptFunctMessage),
    Submit(WorkerOperation),
    Run(WorkerOperation),
    Shutdown,
}

struct CallState<R> {
    result: Option<Result<R, ScriptCallError>>,
    waker: Option<Waker>,
}

struct CallSlot<R> {
    state: Mutex<CallState<R>>,
}

impl<R> Default for CallSlot<R> {
    fn default() -> Self {
        Self {
            state: Mutex::new(CallState {
                result: None,
                waker: None,
            }),
        }
    }
}

impl<R> CallSlot<R> {
    fn complete(&self, result: Result<R, ScriptCallError>) {
        let waker = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.result.is_some() {
                return;
            }
            state.result = Some(result);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// Future returned by [`ScriptWorkerHandle::submit`].
pub struct CallFuture<R> {
    slot: Arc<CallSlot<R>>,
}

impl<R> Future for CallFuture<R> {
    type Output = Result<R, ScriptCallError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self
            .slot
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(result) = state.result.take() {
            return Poll::Ready(result);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Cloneable handle used by flows to submit awaited operations.
#[derive(Clone)]
pub struct ScriptWorkerHandle {
    sender: Sender<WorkerCommand>,
}

impl ScriptWorkerHandle {
    /// Runs `operation` on the worker thread and resolves with its result.
    pub fn submit<R, F>(&self, operation: F) -> CallFuture<R>
    where
        F: FnOnce(&mut ScriptManager) -> R + Send + 'static,
        R: Send + 'static,
    {
        let slot = Arc::new(CallSlot::<R>::default());
        let completion = Arc::clone(&slot);
        let command = WorkerCommand::Submit(Box::new(move |script| {
            let result = catch_unwind(AssertUnwindSafe(|| operation(script)))
                .map_err(|_panic| ScriptCallError::Panicked);
            completion.complete(result);
        }));
        if self.sender.send(command).is_err() {
            slot.complete(Err(ScriptCallError::WorkerStopped));
        }
        CallFuture { slot }
    }

    pub fn call(&self, message: CallScriptFunctMessage) -> Result<(), ScriptCallError> {
        self.sender
            .send(WorkerCommand::Call(message))
            .map_err(|_send_error| ScriptCallError::WorkerStopped)
    }

    pub fn call_instance_arg2(
        &self,
        function: &str,
        instance: InstanceId,
        arg1: i32,
        arg2: i32,
    ) -> Result<(), ScriptCallError> {
        self.call(CallScriptFunctMessage {
            function_name: function.to_string(),
            args: vec![arg1, arg2],
            self_instance: Some(instance),
            instance: Some(instance),
        })
    }

    /// Runs `operation` on the worker thread without a completion.
    pub fn run<F>(&self, operation: F)
    where
        F: FnOnce(&mut ScriptManager) + Send + 'static,
    {
        if self
            .sender
            .send(WorkerCommand::Run(Box::new(operation)))
            .is_err()
        {
            warn!("script worker is stopped, dropping operation");
        }
    }
}

/// Resource handle to the script worker thread.
#[derive(Resource)]
pub struct ScriptCallWorker {
    handle: ScriptWorkerHandle,
    join: Option<JoinHandle<()>>,
}

impl ScriptCallWorker {
    /// Spawns the worker thread for a loaded script.
    pub fn spawn(script: &ScriptResource) -> Self {
        let script = script.shared_manager();
        let (sender, receiver) = mpsc::channel();
        let handle = ScriptWorkerHandle { sender };
        let join = thread::Builder::new()
            .name("script-worker".to_string())
            .spawn(move || run_worker(script, receiver))
            .expect("spawn script worker thread");
        Self {
            handle,
            join: Some(join),
        }
    }

    pub fn handle(&self) -> ScriptWorkerHandle {
        self.handle.clone()
    }

    pub fn send(&self, message: CallScriptFunctMessage) {
        if let Err(error) = self.handle.call(message) {
            warn!("script worker is stopped: {error:?}");
        }
    }

    /// Sends a two-argument call binding `instance` as both script `self` and the
    /// current instance.
    pub fn call_instance_arg2(&self, function: &str, instance: InstanceId, arg1: i32, arg2: i32) {
        if let Err(error) = self
            .handle
            .call_instance_arg2(function, instance, arg1, arg2)
        {
            warn!("script worker is stopped: {error:?}");
        }
    }

    /// Runs a script operation on the worker thread without waiting for it.
    pub fn run<F>(&self, operation: F)
    where
        F: FnOnce(&mut ScriptManager) + Send + 'static,
    {
        self.handle.run(operation);
    }

    /// Stops the worker and waits for the operation in flight to finish.
    pub fn shutdown(&mut self) {
        if self.join.is_none() {
            return;
        }
        drop(self.handle.sender.send(WorkerCommand::Shutdown));
        if let Some(join) = self.join.take()
            && let Err(error) = join.join()
        {
            warn!("script worker panicked: {error:?}");
        }
    }
}

impl Drop for ScriptCallWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker(script: Arc<Mutex<ScriptManager>>, receiver: Receiver<WorkerCommand>) {
    let mut function_cache: HashMap<String, Option<FunctionId>> = HashMap::new();
    while let Ok(command) = receiver.recv() {
        match command {
            WorkerCommand::Shutdown => break,
            WorkerCommand::Call(message) => execute_call(&script, &mut function_cache, message),
            WorkerCommand::Submit(operation) => {
                let mut script = script.lock().unwrap_or_else(PoisonError::into_inner);
                operation(&mut script);
            }
            WorkerCommand::Run(operation) => {
                let mut script = script.lock().unwrap_or_else(PoisonError::into_inner);
                if catch_unwind(AssertUnwindSafe(|| operation(&mut script))).is_err() {
                    error!("script worker operation panicked");
                }
            }
        }
    }
}

fn execute_call(
    script: &Arc<Mutex<ScriptManager>>,
    function_cache: &mut HashMap<String, Option<FunctionId>>,
    message: CallScriptFunctMessage,
) {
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
        return;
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
            return;
        }
    };
    if let Err(error) = result {
        warn!(
            "script function({}) worker call failed: {error:?}",
            message.function_name
        );
    }
}
