use std::any::Any;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::Error;

/// A terminal handover is queued or active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlreadySuspended;

impl std::fmt::Display for AlreadySuspended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the terminal is already suspended")
    }
}

impl std::error::Error for AlreadySuspended {}

/// Reaches a running app from any thread, to change its state, to hand over
/// the terminal, or to end it.
///
/// An app whose input has ended goes on as long as there are handles.
/// The first exit request wins; requests after the app has ended are ignored.
pub struct AppHandle {
    queue: Arc<UpdateQueue>,
}

impl AppHandle {
    /// Hands the terminal to `f` after the next step: the frame is gone, the
    /// cursor shows, and input is read by lines, as if there were no app.
    ///
    /// `f` runs on the thread that called [`crate::next::run`], which waits
    /// for it, so it should return when its child process ends. The app then
    /// takes the terminal back and draws again.
    ///
    /// Fails while another handover is on or about to start. Once the app has
    /// ended, `f` is dropped without being called.
    pub fn suspend_terminal(
        &self,
        f: impl FnOnce() + Send + 'static,
    ) -> Result<(), AlreadySuspended> {
        self.queue.request_suspension(Box::new(f))
    }

    /// Ends the app; [`crate::next::run`] returns `Ok(None)`.
    pub fn exit(&self) {
        self.queue.request_exit(Ok(None));
    }

    /// Ends the app with a value, which [`crate::next::run`] returns in a box.
    pub fn exit_with(&self, value: impl Any + Send) {
        self.queue.request_exit(Ok(Some(Box::new(value))));
    }

    /// Ends the app; [`crate::next::run`] returns [`Error::App`] with `error`,
    /// which may also be a string.
    pub fn exit_with_error(&self, error: impl Into<Box<dyn std::error::Error + Send + Sync>>) {
        self.queue.request_exit(Err(Error::App(error.into())));
    }

    /// Runs `callback` on the thread of the app, after those given before it.
    /// This is where state may be changed from other threads and from async
    /// tasks. Once the app has ended, `callback` is dropped without being
    /// called.
    pub fn update(&self, callback: impl FnOnce() + Send + 'static) {
        let mut state = self.queue.state.lock().unwrap();
        if state.closed {
            return;
        }
        state.callbacks.push_back(Box::new(callback));
        self.queue.wake(&state);
    }
}

impl Clone for AppHandle {
    fn clone(&self) -> Self {
        self.queue.handle()
    }
}

impl Drop for AppHandle {
    fn drop(&mut self) {
        let mut state = self.queue.state.lock().unwrap();
        state.handles -= 1;
        if state.handles == 0 {
            self.queue.wake(&state);
        }
    }
}

pub(crate) trait Wake: Send + Sync {
    // Called under the queue lock: notify the driver without entering user code.
    fn wake(&self);
}

type Callback = Box<dyn FnOnce() + Send>;
pub(crate) type ExitResult = Result<Option<Box<dyn Any + Send>>, Error>;

#[derive(Default)]
struct QueueState {
    callbacks: VecDeque<Callback>,
    suspension: Option<Callback>,
    suspended: bool,
    exit: Option<ExitResult>,
    handles: usize,
    closed: bool,
    wake: Option<Arc<dyn Wake>>,
}

#[derive(Default)]
pub(crate) struct UpdateQueue {
    state: Mutex<QueueState>,
}

impl UpdateQueue {
    pub(crate) fn request_suspension(&self, callback: Callback) -> Result<(), AlreadySuspended> {
        let mut state = self.state.lock().unwrap();
        let result = if state.closed {
            Ok(())
        } else if state.suspended || state.suspension.is_some() {
            Err(AlreadySuspended)
        } else {
            state.suspension = Some(callback);
            self.wake(&state);
            return Ok(());
        };
        // Captured values can submit work from Drop.
        drop(state);
        drop(callback);
        result
    }

    pub(crate) fn take_suspension(&self) -> Option<Callback> {
        let mut state = self.state.lock().unwrap();
        let callback = state.suspension.take()?;
        state.suspended = true;
        Some(callback)
    }

    pub(crate) fn resume(&self) {
        self.state.lock().unwrap().suspended = false;
    }

    pub(crate) fn request_exit(&self, request: ExitResult) {
        let mut state = self.state.lock().unwrap();
        if !state.closed && state.exit.is_none() {
            state.exit = Some(request);
            self.wake(&state);
        }
        // An ignored request may own a value whose Drop submits more work.
        // Release the lock before dropping that value.
        drop(state);
    }

    pub(crate) fn has_exit(&self) -> bool {
        self.state.lock().unwrap().exit.is_some()
    }

    pub(crate) fn take_exit(&self) -> Option<ExitResult> {
        self.state.lock().unwrap().exit.take()
    }

    pub(crate) fn handle(self: &Arc<Self>) -> AppHandle {
        self.state.lock().unwrap().handles += 1;
        AppHandle {
            queue: self.clone(),
        }
    }

    pub(crate) fn set_wake(&self, wake: Arc<dyn Wake>) {
        self.state.lock().unwrap().wake = Some(wake);
    }

    fn wake(&self, state: &QueueState) {
        if let Some(wake) = &state.wake {
            wake.wake();
        }
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.state.lock().unwrap().callbacks.is_empty()
    }

    pub(crate) fn is_idle(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.handles == 0 && state.callbacks.is_empty() && state.suspension.is_none()
    }

    pub(crate) fn drain(&self) {
        // Do not hold the queue lock across user code or captured-value drops.
        let callbacks = std::mem::take(&mut self.state.lock().unwrap().callbacks);
        for callback in callbacks {
            callback();
        }
    }

    pub(crate) fn close(&self) {
        let callbacks = {
            let mut state = self.state.lock().unwrap();
            state.closed = true;
            state.wake = None;
            (
                std::mem::take(&mut state.callbacks),
                state.suspension.take(),
            )
        };
        drop(callbacks);
    }
}
