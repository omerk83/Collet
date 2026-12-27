//! A call on a worker thread, so the window never waits for a plugin.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use serde_json::Value;

use crate::manifest::Plugin;
use crate::runner::{Failure, Limits, Outcome, run};

/// A running call. Dropping it cancels the call and stops the process.
pub struct Job {
    /// The plugin's id.
    pub plugin: String,
    /// The command.
    pub command: String,
    cancel: Arc<AtomicBool>,
    done: Receiver<Result<Outcome, Failure>>,
}

impl Job {
    /// Starts the call; `model` is read by the plugin if it asks.
    pub fn start(
        plugin: Plugin,
        command: &str,
        params: Value,
        model: Value,
        limits: Limits,
    ) -> Job {
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, done) = mpsc::channel();
        let flag = Arc::clone(&cancel);
        let name = command.to_owned();
        let id = plugin.manifest.id.clone();
        std::thread::spawn(move || {
            let _ = send.send(run(&plugin, &name, params, &model, limits, &flag));
        });
        Job {
            plugin: id,
            command: command.to_owned(),
            cancel,
            done,
        }
    }

    /// The outcome if the call has ended, once; `None` while it runs.
    pub fn poll(&self) -> Option<Result<Outcome, Failure>> {
        match self.done.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Failure::Crashed(
                "the host's worker ended unexpectedly".into(),
            ))),
        }
    }

    /// Asks the call to stop; the outcome then comes as [`Failure::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}
