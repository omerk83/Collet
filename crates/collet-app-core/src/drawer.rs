//! Drawing views made off the calling thread.
//!
//! Exact hidden-line removal cannot be stopped and every kernel call waits for it, so a window
//! hands its views to a [`Drawer`], which has a kernel and a cache of its own, and picks each
//! one up as it is done. A newer job supersedes an older one.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::drawing::{DrawingJob, ProjectedView};
use crate::modeling::{KernelChoice, Modeler};
use crate::view_spec::ViewSpec;

/// One view of a job, done.
#[derive(Debug)]
pub struct DrawnView {
    /// The number [`Drawer::submit`] gave the job.
    pub job: u64,
    /// Which of the job's views.
    pub index: usize,
    /// The view, or why it could not be made.
    pub view: Result<ProjectedView, String>,
}

/// The views of one model.
pub(crate) struct Group {
    /// The model, or why it could not be read.
    pub model: Result<DrawingJob, String>,
    /// Each view with its place in the job.
    pub views: Vec<(usize, ViewSpec)>,
}

struct Queued {
    number: u64,
    groups: Vec<Group>,
    cancel: Arc<AtomicBool>,
}

/// The worker thread and the way to it.
pub struct Drawer {
    jobs: Option<Sender<Queued>>,
    done: Receiver<DrawnView>,
    next: u64,
    /// True while the worker is inside a job: it may hold the kernel.
    running: Arc<AtomicBool>,
    newest: Option<Arc<AtomicBool>>,
    /// Views of the newest job not yet picked up.
    waiting: usize,
    thread: Option<JoinHandle<()>>,
}

struct Lower<'a>(&'a AtomicBool);

impl Drop for Lower<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

fn work(modeler: &mut Modeler, queued: &Queued, send: &Sender<DrawnView>) -> bool {
    let wanted = || !queued.cancel.load(Ordering::Relaxed);
    for group in &queued.groups {
        if !wanted() {
            break;
        }
        let model = group.model.clone().and_then(|job| {
            let model = job.build(modeler, Some(&queued.cancel))?;
            Ok((job, Arc::new(model)))
        });
        for (index, spec) in &group.views {
            if !wanted() {
                break;
            }
            let view = match &model {
                Ok((job, model)) => spec.draw(job, model, modeler, Some(&queued.cancel)),
                Err(message) => Err(message.clone()),
            };
            let sent = send.send(DrawnView {
                job: queued.number,
                index: *index,
                view,
            });
            if sent.is_err() {
                return false;
            }
        }
    }
    true
}

impl Drawer {
    /// Starts a worker with a kernel of `kernel`; `None` if this build lacks it.
    pub fn start(kernel: KernelChoice) -> Option<Drawer> {
        if !kernel.available() {
            return None;
        }
        let (jobs, queue) = channel::<Queued>();
        let (finished, done) = channel();
        let running = Arc::new(AtomicBool::new(false));
        let busy = running.clone();
        let thread = std::thread::Builder::new()
            .name("collet-drawing".into())
            .spawn(move || {
                let Some(mut modeler) = Modeler::new(kernel) else {
                    return;
                };
                while let Ok(mut queued) = queue.recv() {
                    while let Ok(newer) = queue.try_recv() {
                        queued = newer;
                    }
                    if queued.cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    busy.store(true, Ordering::Relaxed);
                    // Lowered even if a job panics, or the window would wait for ever.
                    let _lowered = Lower(&busy);
                    let open = work(&mut modeler, &queued, &finished);
                    if !open {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Drawer {
            jobs: Some(jobs),
            done,
            next: 0,
            running,
            newest: None,
            waiting: 0,
            thread: Some(thread),
        })
    }

    /// Queues `groups`, supersedes the job before it and returns the number.
    pub(crate) fn submit(&mut self, groups: Vec<Group>) -> u64 {
        if let Some(old) = &self.newest {
            old.store(true, Ordering::Relaxed);
        }
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.newest = Some(cancel.clone());
        self.waiting = groups.iter().map(|g| g.views.len()).sum();
        if let Some(jobs) = &self.jobs {
            // A worker that ended has nothing to say; the job then never finishes.
            let _ = jobs.send(Queued {
                number: self.next,
                groups,
                cancel,
            });
        }
        self.next
    }

    /// True while the worker is at work, wanted or not: a kernel call on another thread may
    /// then have to wait.
    pub fn busy(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Drops what is queued or running: nothing more of it is delivered.
    pub fn cancel(&mut self) {
        if let Some(old) = self.newest.take() {
            old.store(true, Ordering::Relaxed);
        }
        self.next += 1;
        self.waiting = 0;
    }

    /// True if the worker thread has ended; it takes no more jobs.
    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// The views of the newest job finished since the last call.
    pub fn poll(&mut self) -> Vec<DrawnView> {
        let newest = self.next;
        let done: Vec<DrawnView> = self.done.try_iter().filter(|d| d.job == newest).collect();
        self.waiting = self.waiting.saturating_sub(done.len());
        done
    }

    /// Waits for the next view of the newest job; for tests and for a caller that must have
    /// it. `None` if all have been picked up or the worker is gone.
    pub fn wait(&mut self) -> Option<DrawnView> {
        while self.waiting > 0 {
            let drawn = match self.done.recv_timeout(Duration::from_millis(100)) {
                Ok(drawn) => drawn,
                Err(RecvTimeoutError::Timeout) if !self.ended() => continue,
                Err(_) => return None,
            };
            if drawn.job == self.next {
                self.waiting -= 1;
                return Some(drawn);
            }
        }
        None
    }
}

impl Drop for Drawer {
    fn drop(&mut self) {
        if let Some(old) = self.newest.take() {
            old.store(true, Ordering::Relaxed);
        }
        self.jobs = None;
        // A worker in a long kernel call is left to end by itself, not waited for.
        if let Some(thread) = self.thread.take()
            && !self.busy()
        {
            let _ = thread.join();
        }
    }
}
