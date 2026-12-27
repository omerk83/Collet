//! Previews built off the calling thread (R5-3).
//!
//! A property panel shows the feature as its inputs stand. The kernel can take a while for
//! that, so the window hands the working copy to a [`Previewer`] and carries on drawing; the
//! answer is picked up in a later frame. The worker has a kernel and a cache of its own, so
//! the window's modeler is never waited for. A newer job supersedes an older one: the older
//! one is cancelled if it runs, and skipped if it still waits.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use collet_commands::Snapshot;
use serde_json::Value;

use crate::measure::Reading;
use crate::modeling::{DisplayBody, KernelChoice, Modeler, Picked};
use crate::session::Display;

/// What to build.
pub struct PreviewJob {
    /// The working copy to build.
    pub snapshot: Snapshot,
    /// The feature types to build with: the built-ins and the project's scripts.
    pub kinds: Arc<collet_rebuild::FeatureSet>,
    /// The part and feature whose "bodies after it" are wanted as well (the part as it is
    /// just after the feature, when features follow it).
    pub after: Option<(String, String)>,
    /// True to work out the material the feature adds and removes as well.
    pub material: bool,
    /// The part and feature whose "bodies in front of it" are wanted as well: what the
    /// feature works on.
    pub before: Option<(String, String)>,
    /// Two picks whose least distance is wanted as well.
    pub distance: Option<(Picked, Picked)>,
}

/// A finished build.
#[derive(Debug, Clone)]
pub struct Built {
    /// The number [`Previewer::submit`] gave the job.
    pub job: u64,
    /// The build.
    pub display: Display,
    /// The bodies just after the feature of [`PreviewJob::after`]; `None` if nothing
    /// follows it or none was asked for.
    pub through: Option<Vec<DisplayBody>>,
    /// The material the feature of [`PreviewJob::after`] adds and removes; `None` if none
    /// was asked for or the kernel cannot tell.
    pub delta: Option<crate::delta::Delta>,
    /// The bodies in front of the feature of [`PreviewJob::before`]; `None` if not asked.
    pub before: Option<Vec<DisplayBody>>,
    /// The least distance between [`PreviewJob::distance`]; `None` if not asked for or the
    /// kernel cannot tell.
    pub distance: Option<Reading>,
    /// How long the build took, in milliseconds.
    pub millis: u64,
}

struct Queued {
    number: u64,
    job: PreviewJob,
    cancel: Arc<AtomicBool>,
}

/// The worker thread and the way to it.
pub struct Previewer {
    jobs: Option<Sender<Queued>>,
    done: Receiver<Built>,
    next: u64,
    /// True while the worker is inside a build: it may hold the kernel.
    running: Arc<AtomicBool>,
    /// The cancel flag of the newest job.
    newest: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
}

impl Previewer {
    /// Starts a worker with a kernel of `kernel`; `None` if this build lacks it.
    pub fn start(kernel: KernelChoice) -> Option<Previewer> {
        if !kernel.available() {
            return None;
        }
        let (jobs, queue) = channel::<Queued>();
        let (finished, done) = channel::<Built>();
        let running = Arc::new(AtomicBool::new(false));
        let busy = running.clone();
        let thread = std::thread::Builder::new()
            .name("collet-preview".into())
            .spawn(move || {
                let Some(mut modeler) = Modeler::new(kernel) else {
                    return;
                };
                loop {
                    let Ok(mut queued) = queue.recv() else {
                        return;
                    };
                    // Only the newest job is worth building.
                    while let Ok(newer) = queue.try_recv() {
                        queued = newer;
                    }
                    if queued.cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    busy.store(true, Ordering::Relaxed);
                    modeler.set_kinds(queued.job.kinds.clone());
                    let built = build(&mut modeler, &queued);
                    busy.store(false, Ordering::Relaxed);
                    if let Some(built) = built
                        && finished.send(built).is_err()
                    {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Previewer {
            jobs: Some(jobs),
            done,
            next: 0,
            running,
            newest: None,
            thread: Some(thread),
        })
    }

    /// Queues `job`, supersedes the one before it, and returns its number.
    pub fn submit(&mut self, job: PreviewJob) -> u64 {
        if let Some(old) = &self.newest {
            old.store(true, Ordering::Relaxed);
        }
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.newest = Some(cancel.clone());
        let queued = Queued {
            number: self.next,
            job,
            cancel,
        };
        if let Some(jobs) = &self.jobs {
            // A worker that ended has nothing to say; the job then never finishes.
            let _ = jobs.send(queued);
        }
        self.next
    }

    /// True while the worker is building something, wanted or not: a kernel call on another
    /// thread may then have to wait.
    pub fn busy(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Waits at most `limit` for the build of `job`. `None` if it is not done by then, or
    /// was superseded.
    pub fn wait_for(&mut self, job: u64, limit: Duration) -> Option<Built> {
        let until = Instant::now() + limit;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let built = self.done.recv_timeout(left).ok()?;
            if built.job >= job {
                return (built.job == job && job == self.next && self.newest.is_some())
                    .then_some(built);
            }
        }
    }

    /// Drops what is queued or running: its answer is never delivered.
    pub fn cancel(&mut self) {
        if let Some(old) = self.newest.take() {
            old.store(true, Ordering::Relaxed);
        }
    }

    /// The newest finished build, if there is one since the last call. Builds of
    /// superseded jobs that finished all the same are dropped.
    pub fn poll(&mut self) -> Option<Built> {
        let mut latest = None;
        while let Ok(built) = self.done.try_recv() {
            latest = Some(built);
        }
        let built = latest?;
        // A job that was cancelled after it finished is not wanted either.
        (built.job == self.next && self.newest.is_some()).then_some(built)
    }

    /// Waits for the build of `job`; for tests and for a caller that must have it. `None`
    /// if the job was superseded or the worker is gone.
    pub fn wait(&mut self, job: u64) -> Option<Built> {
        loop {
            let built = self.done.recv().ok()?;
            if built.job == job {
                return (job == self.next && self.newest.is_some()).then_some(built);
            }
            if built.job > job {
                return None;
            }
        }
    }
}

impl Drop for Previewer {
    fn drop(&mut self) {
        self.cancel();
        // Closing the queue ends the worker; it finishes or cancels what it is building.
        self.jobs = None;
        // A worker in a long kernel call is left to end by itself, not waited for.
        if let Some(thread) = self.thread.take()
            && !self.busy()
        {
            let _ = thread.join();
        }
    }
}

fn build(modeler: &mut Modeler, queued: &Queued) -> Option<Built> {
    let started = Instant::now();
    let snapshot = &queued.job.snapshot;
    let states = modeler.rebuild_unless(snapshot, Some(&queued.cancel))?;
    let project = snapshot.effective_project();
    let looks = |mut bodies: Vec<DisplayBody>| {
        Modeler::apply_looks(&mut bodies, &project);
        bodies
    };
    let display = Display {
        report: modeler.report(snapshot, &states),
        bodies: looks(modeler.display(&states)),
    };
    let through = queued.job.after.as_ref().and_then(|(part, id)| {
        let after = after_feature(&display.report, part, id)?;
        let (part, next) = (part.parse().ok()?, after.parse().ok()?);
        Some(looks(modeler.display_before(&states, Some((&part, &next)))))
    });
    let before = queued.job.before.as_ref().and_then(|(part, id)| {
        let (part, id) = (part.parse().ok()?, id.parse().ok()?);
        Some(looks(modeler.display_before(&states, Some((&part, &id)))))
    });
    let distance = queued
        .job
        .distance
        .as_ref()
        .and_then(|(a, b)| modeler.distance(&states, a, b));
    let delta = queued
        .job
        .after
        .as_ref()
        .filter(|_| queued.job.material)
        .and_then(|(part, id)| modeler.delta(&states, &part.parse().ok()?, &id.parse().ok()?));
    Some(Built {
        job: queued.number,
        display,
        through,
        delta,
        before,
        distance,
        millis: started.elapsed().as_millis() as u64,
    })
}

/// The id of the feature after `id` in `part`, in a report.
pub(crate) fn after_feature(report: &Value, part: &str, id: &str) -> Option<String> {
    let parts = report["parts"].as_array()?;
    let features = parts.iter().find(|p| p["id"] == part)?["features"].as_array()?;
    let at = features.iter().position(|f| f["id"] == id)?;
    Some(features.get(at + 1)?["id"].as_str()?.to_owned())
}
