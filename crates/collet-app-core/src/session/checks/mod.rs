//! Checks and reports on an assembly (tasks 18-1 and 18-4): interference and clearance, mass
//! properties and the bill of materials.
//!
//! A check has two steps. [`Session::prepare_check`] reads the linked files on the calling
//! thread and uses no kernel. The job it gives is then run on a [`Modeler`]: the session's own
//! for a command (command line, agent), or one on a thread of its own for the window
//! ([`Session::start_check`]), which must not wait in the kernel.

pub(super) mod bom;
pub(super) mod gather;
mod interference;
pub(super) mod mass;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use collet_commands::builtin::assembly_report::{BOM, INTERFERENCE, MASS};
use collet_commands::{BusError, CommandError};
use serde_json::Value;

use super::Session;
use super::drawing::TitleJob;
use super::drawing_export::ExportJob;
use crate::modeling::Modeler;

pub use collet_commands::builtin::assembly_report::{
    BomParams, BomResult, BomRow, BomType, Copy as CheckedCopy, InterferenceParams,
    InterferenceResult, MassParams, MassResult, Near, Overlap,
};

pub(super) fn is_check(command: &str) -> bool {
    [INTERFERENCE, MASS, BOM].contains(&command)
}

fn rejected(message: impl Into<String>) -> BusError {
    BusError::Command(CommandError::Rejected(message.into()))
}

/// A check with everything it needs read, ready to run on a kernel.
pub struct CheckJob(Job);

enum Job {
    Interference(interference::Job),
    Mass(mass::Job),
    Bom(bom::Job),
    Titles(Box<TitleJob>),
    Export(Box<ExportJob>),
}

impl CheckJob {
    pub(super) fn titles(job: TitleJob) -> Self {
        CheckJob(Job::Titles(Box::new(job)))
    }

    pub(super) fn export(job: ExportJob) -> Self {
        CheckJob(Job::Export(Box::new(job)))
    }

    /// Runs the check. Stops early with an error once `cancel` is set.
    pub fn run(self, modeler: &mut Modeler, cancel: &AtomicBool) -> Result<Value, String> {
        let value = match self.0 {
            Job::Interference(job) => serde_json::to_value(job.run(modeler, cancel)?),
            Job::Mass(job) => serde_json::to_value(job.run(modeler, cancel)?),
            Job::Bom(job) => serde_json::to_value(job.run(modeler, cancel)?),
            Job::Titles(job) => serde_json::to_value(job.run(modeler, cancel)?),
            Job::Export(job) => serde_json::to_value(job.run(modeler, cancel)?),
        };
        value.map_err(|e| e.to_string())
    }
}

/// The modeler of the last check thread, with what it built, for the next one.
pub(super) type Checker = Arc<Mutex<Option<Modeler>>>;

/// A check running on its own thread. Dropping it stops the check at its next step.
pub struct PendingCheck<T = Value> {
    answer: Receiver<Result<T, String>>,
    cancel: Arc<AtomicBool>,
}

impl<T> PendingCheck<T> {
    /// The result, once there.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        match self.answer.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the check stopped".to_owned())),
        }
    }
}

impl<T> Drop for PendingCheck<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Counts the check out however its thread ends.
struct Busy(Arc<AtomicUsize>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Session {
    /// Reads what the check `command` needs.
    pub fn prepare_check(&mut self, command: &str, params: Value) -> Result<CheckJob, BusError> {
        let params = if params.is_null() {
            Value::Object(Default::default())
        } else {
            params
        };
        fn parsed<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, BusError> {
            serde_json::from_value(params)
                .map_err(|e| BusError::Command(CommandError::InvalidParams(e.to_string())))
        }
        Ok(CheckJob(match command {
            INTERFERENCE => Job::Interference(self.interference_job(parsed(params)?)?),
            MASS => Job::Mass(self.mass_job(parsed(params)?)?),
            BOM => Job::Bom(self.bom_job(parsed(params)?)?),
            other => return Err(rejected(format!("`{other}` is not a check"))),
        }))
    }

    /// Runs a check on this thread.
    pub(super) fn run_check(&mut self, command: &str, params: Value) -> Result<Value, BusError> {
        let job = self.prepare_check(command, params)?;
        job.run(&mut self.modeler, &AtomicBool::new(false))
            .map_err(rejected)
    }

    /// Starts a check on a thread with a kernel of its own; [`Session::kernel_busy`] is true
    /// until it ends. `Ok(None)` if this session's kernel was made elsewhere, in which case
    /// run the command instead.
    pub fn start_check(
        &mut self,
        command: &str,
        params: Value,
    ) -> Result<Option<PendingCheck>, BusError> {
        if self.kernel.is_none() {
            return Ok(None);
        }
        let job = self.prepare_check(command, params)?;
        self.start_job(job)
    }

    /// Runs `job` on a thread with a kernel of its own, as [`Session::start_check`] does.
    pub(super) fn start_job(&mut self, job: CheckJob) -> Result<Option<PendingCheck>, BusError> {
        self.start_work(move |modeler, cancel| job.run(modeler, cancel))
    }

    /// Runs `work` on a thread with a modeler of its own, as a check is run. `None` if the
    /// session's kernel was made elsewhere, so that no other can be started.
    pub(super) fn start_work<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Modeler, &AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Option<PendingCheck<T>>, BusError> {
        let Some(kernel) = self.kernel else {
            return Ok(None);
        };
        let kinds = self.scripts.kinds();
        let (send, answer) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        self.checking.fetch_add(1, Ordering::Relaxed);
        let busy = Busy(self.checking.clone());
        let checker = self.checker.clone();
        std::thread::Builder::new()
            .name("collet-check".into())
            .spawn(move || {
                // Taken out while in use: a check started meanwhile makes its own.
                let last = checker.lock().ok().and_then(|mut c| c.take());
                let result = match last.or_else(|| Modeler::new(kernel)) {
                    Some(mut modeler) => {
                        modeler.set_kinds(kinds);
                        let result = work(&mut modeler, &stop);
                        if let Ok(mut slot) = checker.lock() {
                            *slot = Some(modeler);
                        }
                        result
                    }
                    None => Err("the kernel could not be started".to_owned()),
                };
                drop(busy);
                let _ = send.send(result);
            })
            .map_err(|e| rejected(format!("cannot start the check: {e}")))?;
        Ok(Some(PendingCheck { answer, cancel }))
    }
}
